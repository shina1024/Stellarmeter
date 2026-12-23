use super::pdh::{self, Query};
use crate::ini::Options;
use anyhow::Result;
use windows::Win32::System::Performance::{PDH_HCOUNTER, PdhCollectQueryData};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Config {
    object: String,
    counter: String,
    instance: String,
    difference: bool,
}

pub struct PerfMon {
    config: Config,
    query: Option<Query>,
    counter: PDH_HCOUNTER,
    first_instance: bool,
    old_value: u64,
    first_time: bool,
}

impl PerfMon {
    pub fn parse(opts: &Options) -> Result<Self> {
        let config = Config {
            object: opts
                .get("perfmonobject")
                .map_or("", String::as_str)
                .to_owned(),
            counter: opts
                .get("perfmoncounter")
                .map_or("", String::as_str)
                .to_owned(),
            instance: opts
                .get("perfmoninstance")
                .map_or("", String::as_str)
                .to_owned(),
            difference: bool_option(opts, "perfmondifference", true),
        };
        let (query, counter, first_instance) =
            match open(&config.object, &config.counter, &config.instance) {
                Some((query, counter, first_instance)) => (Some(query), counter, first_instance),
                None => (None, PDH_HCOUNTER::default(), false),
            };
        Ok(Self {
            config,
            query,
            counter,
            first_instance,
            old_value: 0,
            first_time: true,
        })
    }

    pub fn read(&mut self) -> Result<(f64, f64)> {
        let value = if let Some(query) = &self.query {
            // SAFETY: query is an open PDH query owned by this measure.
            let collected = unsafe { PdhCollectQueryData(query.0) } == 0;
            if collected {
                pdh::raw_value(self.counter, self.first_instance).unwrap_or(0)
            } else {
                0
            }
        } else {
            0
        };
        Ok((self.apply(value), 1.))
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.config == previous.config && previous.query.is_some() {
            std::mem::swap(&mut self.query, &mut previous.query);
            self.counter = previous.counter;
            self.first_instance = previous.first_instance;
            self.old_value = previous.old_value;
            self.first_time = previous.first_time;
        }
    }

    fn apply(&mut self, value: u64) -> f64 {
        let result = if self.config.difference {
            if self.first_time {
                0.
            } else {
                value.wrapping_sub(self.old_value) as f64
            }
        } else {
            value as f64
        };
        self.old_value = value;
        self.first_time = false;
        result
    }
}

fn bool_option(opts: &Options, key: &str, default: bool) -> bool {
    opts.get(key).map_or(default, |value| {
        value
            .trim()
            .parse::<i32>()
            .map_or(default, |number| number != 0)
    })
}

fn open(object: &str, counter: &str, instance: &str) -> Option<(Query, PDH_HCOUNTER, bool)> {
    if object.is_empty() || counter.is_empty() {
        return None;
    }
    let query = pdh::open()?;
    if instance.is_empty() {
        if let Some(counter) = pdh::add_english_counter(query.0, object, counter, None) {
            return Some((query, counter, false));
        }
        if let Some(counter) = pdh::add_english_counter(query.0, object, counter, Some("*")) {
            return Some((query, counter, true));
        }
    } else if let Some(counter) = pdh::add_english_counter(query.0, object, counter, Some(instance))
    {
        return Some((query, counter, false));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perfmon_defaults_to_difference_and_handles_empty_options() -> Result<()> {
        let mut perfmon = PerfMon::parse(&Options::new())?;
        assert!(perfmon.config.difference);
        assert!(perfmon.query.is_none());
        assert_eq!(perfmon.read()?, (0., 1.));
        assert_eq!(perfmon.read()?, (0., 1.));

        let opts = Options::from([
            ("perfmonobject".into(), "System".into()),
            ("perfmoncounter".into(), "Processes".into()),
            ("perfmondifference".into(), "0".into()),
        ]);
        let perfmon = PerfMon::parse(&opts)?;
        assert!(!perfmon.config.difference);
        assert!(perfmon.query.is_some());
        Ok(())
    }

    #[test]
    fn perfmon_difference_returns_deltas_after_the_first_sample() {
        let mut perfmon = PerfMon {
            config: Config {
                object: String::new(),
                counter: String::new(),
                instance: String::new(),
                difference: true,
            },
            query: None,
            counter: PDH_HCOUNTER::default(),
            first_instance: false,
            old_value: 0,
            first_time: true,
        };
        assert_eq!(perfmon.apply(100), 0.);
        assert_eq!(perfmon.apply(125), 25.);
        assert_eq!(perfmon.apply(110), 110u64.wrapping_sub(125) as f64);
        perfmon.config.difference = false;
        assert_eq!(perfmon.apply(110), 110.);
    }

    #[test]
    fn perfmon_reads_a_system_counter_and_falls_back_to_the_first_instance() -> Result<()> {
        let opts = Options::from([
            ("perfmonobject".into(), "System".into()),
            ("perfmoncounter".into(), "Processes".into()),
            ("perfmondifference".into(), "0".into()),
        ]);
        let mut processes = PerfMon::parse(&opts)?;
        let (count, _) = processes.read()?;
        assert!(count > 0., "process count was {count}");

        let opts = Options::from([
            ("perfmonobject".into(), "Processor".into()),
            ("perfmoncounter".into(), "% Processor Time".into()),
        ]);
        let mut processor = PerfMon::parse(&opts)?;
        assert!(processor.first_instance);
        assert_eq!(processor.read()?, (0., 1.));
        let (delta, _) = processor.read()?;
        assert!(delta >= 0.);
        Ok(())
    }

    #[test]
    fn perfmon_difference_reads_incrementing_counter_and_missing_counter_is_zero() -> Result<()> {
        let opts = Options::from([
            ("perfmonobject".into(), "System".into()),
            ("perfmoncounter".into(), "Context Switches/sec".into()),
        ]);
        let mut uptime = PerfMon::parse(&opts)?;
        assert_eq!(uptime.read()?, (0., 1.));
        std::thread::sleep(std::time::Duration::from_millis(20));
        let (delta, _) = uptime.read()?;
        assert!(delta > 0., "context switch delta was {delta}");

        let opts = Options::from([
            ("perfmonobject".into(), "StellarmeterMissingObject".into()),
            ("perfmoncounter".into(), "Missing Counter".into()),
        ]);
        let mut missing = PerfMon::parse(&opts)?;
        assert_eq!(missing.read()?, (0., 1.));
        Ok(())
    }
}
