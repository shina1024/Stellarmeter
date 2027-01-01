use super::pdh::{self, Query};
use crate::ini::Options;
use anyhow::Result;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::Win32::System::Performance::{PDH_HCOUNTER, PdhCollectQueryData};

const MAX_VALUE: f64 = 10_000_000.0;
const UPDATE_RATE: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct ProcessSample {
    name: String,
    delta: u64,
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct ProcessId {
    pid: u32,
    started: i64,
}

struct ProcessValue {
    id: ProcessId,
    name: String,
    ticks: u64,
}

struct Counters {
    query: Query,
    cpu: PDH_HCOUNTER,
    pid: PDH_HCOUNTER,
    elapsed: PDH_HCOUNTER,
}

impl Counters {
    fn open() -> Option<Self> {
        let query = pdh::open()?;
        let add = |name| pdh::add_english_counter(query.0, "Process", name, Some("*"));
        Some(Self {
            cpu: add("% Processor Time")?,
            pid: add("ID Process")?,
            elapsed: add("Elapsed Time")?,
            query,
        })
    }

    fn collect(&mut self) -> Option<Vec<ProcessValue>> {
        let query = &self.query;
        // SAFETY: query is an open PDH query owned by this collector.
        if unsafe { PdhCollectQueryData(query.0) } != 0 {
            return None;
        }
        let cpu = pdh::raw_array_items(self.cpu)?;
        let ids = pdh::raw_array_items(self.pid)?;
        let starts = pdh::raw_array_items(self.elapsed)?;
        Some(
            cpu.into_iter()
                .zip(ids)
                .zip(starts)
                .filter_map(|((cpu, pid), start)| {
                    if cpu.name.eq_ignore_ascii_case("_Total")
                        || cpu.name != pid.name
                        || cpu.name != start.name
                        || !pdh::valid_status(cpu.status)
                        || !pdh::valid_status(pid.status)
                        || !pdh::valid_status(start.status)
                    {
                        return None;
                    }
                    Some(ProcessValue {
                        id: ProcessId {
                            pid: pid.raw_value.try_into().ok()?,
                            started: start.raw_value,
                        },
                        name: cpu.name,
                        ticks: cpu.raw_value.try_into().ok()?,
                    })
                })
                .collect(),
        )
    }
}

#[derive(Default)]
struct History {
    previous: HashMap<ProcessId, u64>,
    samples: Arc<Vec<ProcessSample>>,
    last_collect: Option<Instant>,
}

impl History {
    fn sample(
        &mut self,
        now: Instant,
        collect: impl FnOnce() -> Option<Vec<ProcessValue>>,
    ) -> Arc<Vec<ProcessSample>> {
        if self
            .last_collect
            .is_some_and(|last| now.duration_since(last) < UPDATE_RATE)
        {
            return self.samples.clone();
        }
        let items = collect().unwrap_or_default();
        let mut current = HashMap::with_capacity(items.len());
        let mut samples = Vec::with_capacity(items.len());
        for item in items {
            let delta = self
                .previous
                .get(&item.id)
                .map_or(0, |old| item.ticks.saturating_sub(*old));
            current.insert(item.id, item.ticks);
            samples.push(ProcessSample {
                name: item.name,
                delta,
            });
        }
        self.previous = current;
        self.samples = Arc::new(samples);
        self.last_collect = Some(now);
        self.samples.clone()
    }
}

struct ProcessCollector {
    counters: Option<Counters>,
    history: History,
}

// SAFETY: the PDH handles are only accessed while the collector's Mutex is held.
unsafe impl Send for ProcessCollector {}

impl ProcessCollector {
    fn new() -> Self {
        Self {
            counters: Counters::open(),
            history: History::default(),
        }
    }

    fn sample(&mut self) -> Arc<Vec<ProcessSample>> {
        self.history
            .sample(Instant::now(), || self.counters.as_mut()?.collect())
    }
}

fn collector() -> &'static Mutex<ProcessCollector> {
    static COLLECTOR: OnceLock<Mutex<ProcessCollector>> = OnceLock::new();
    COLLECTOR.get_or_init(|| Mutex::new(ProcessCollector::new()))
}

pub struct AdvancedCPU {
    includes: Vec<String>,
    excludes: Vec<String>,
    top_process: i32,
    top_name: String,
}

impl AdvancedCPU {
    pub fn parse(opts: &Options) -> Result<Self> {
        Ok(Self {
            includes: process_list(opts.get("cpuinclude")),
            excludes: process_list(opts.get("cpuexclude")),
            top_process: opts
                .get("topprocess")
                .map_or(0, |value| crate::measure::string::read_int(value, 0)),
            top_name: String::new(),
        })
    }

    pub fn read(&mut self) -> (f64, f64, Option<String>) {
        self.read_from(collector())
    }

    fn read_from(&mut self, source: &Mutex<ProcessCollector>) -> (f64, f64, Option<String>) {
        let samples = source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sample();
        let (value, text) = self.select(&samples);
        (value as f64, MAX_VALUE, text)
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.includes == previous.includes
            && self.excludes == previous.excludes
            && self.top_process == previous.top_process
        {
            self.top_name = std::mem::take(&mut previous.top_name);
        }
    }

    fn select(&mut self, samples: &[ProcessSample]) -> (u64, Option<String>) {
        let mut value = 0u64;
        for sample in samples {
            if !self.allowed(&sample.name) || sample.delta == 0 {
                continue;
            }
            if self.top_process == 0 {
                value = value.saturating_add(sample.delta);
            } else if value < sample.delta {
                value = sample.delta;
                self.top_name.clone_from(&sample.name);
            }
        }
        let text = (self.top_process == 2).then(|| self.top_name.clone());
        (value, text)
    }

    fn allowed(&self, name: &str) -> bool {
        if self.includes.is_empty() {
            !self
                .excludes
                .iter()
                .any(|exclude| exclude.eq_ignore_ascii_case(name))
        } else {
            self.includes
                .iter()
                .any(|include| include.eq_ignore_ascii_case(name))
        }
    }
}

fn process_list(value: Option<&String>) -> Vec<String> {
    value.map_or_else(Vec::new, |value| {
        value
            .split(';')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<ProcessSample> {
        vec![
            ProcessSample {
                name: "Idle".into(),
                delta: 500,
            },
            ProcessSample {
                name: "chrome".into(),
                delta: 200,
            },
            ProcessSample {
                name: "chrome#1".into(),
                delta: 100,
            },
            ProcessSample {
                name: "svchost".into(),
                delta: 50,
            },
        ]
    }

    #[test]
    fn advanced_cpu_filters_processes_and_selects_the_top_process() {
        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "0".into()),
        ]);
        let mut sum = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(sum.select(&samples()), (350, None));

        let opts = Options::from([
            ("cpuinclude".into(), "chrome;chrome#1".into()),
            ("cpuexclude".into(), "Idle".into()),
        ]);
        let mut included = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(included.select(&samples()), (300, None));

        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "1".into()),
        ]);
        let mut top_value = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(top_value.select(&samples()), (200, None));

        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "2".into()),
        ]);
        let mut top_name = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(top_name.select(&samples()), (200, Some("chrome".into())));
    }

    #[test]
    fn advanced_cpu_keeps_the_last_top_name_when_no_process_is_higher() {
        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "2".into()),
        ]);
        let mut cpu = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(cpu.select(&samples()), (200, Some("chrome".into())));
        let idle = vec![ProcessSample {
            name: "svchost".into(),
            delta: 0,
        }];
        assert_eq!(cpu.select(&idle), (0, Some("chrome".into())));
    }

    fn value(pid: u32, started: i64, ticks: u64) -> ProcessValue {
        ProcessValue {
            id: ProcessId { pid, started },
            name: "worker".into(),
            ticks,
        }
    }

    #[test]
    fn advanced_cpu_tracks_reordered_processes_and_resets_reused_pids() {
        let mut history = History::default();
        let start = Instant::now();
        let first = history.sample(start, || Some(vec![value(1, 10, 900), value(2, 20, 0)]));
        assert!(first.iter().all(|s| s.delta == 0));
        let cached = history.sample(start + UPDATE_RATE - Duration::from_nanos(1), || {
            panic!("early collection")
        });
        assert!(Arc::ptr_eq(&first, &cached));
        let second = history.sample(start + UPDATE_RATE, || {
            Some(vec![value(2, 20, 5), value(1, 10, 910)])
        });
        assert_eq!(second[0].delta, 5);
        assert_eq!(second[1].delta, 10);
        let reset = history.sample(start + UPDATE_RATE * 2, || {
            Some(vec![value(2, 30, 100), value(1, 10, 3)])
        });
        assert!(reset.iter().all(|s| s.delta == 0));
        let next = history.sample(start + UPDATE_RATE * 3, || Some(vec![value(1, 10, 7)]));
        assert_eq!(next[0].delta, 4);
        assert_eq!(history.previous.len(), 1);
        assert!(history.sample(start + UPDATE_RATE * 4, || None).is_empty());
        let recovered = history.sample(start + UPDATE_RATE * 5, || Some(vec![value(1, 10, 1000)]));
        assert_eq!(recovered[0].delta, 0);
    }

    #[test]
    fn advanced_cpu_reads_real_process_time_after_the_sampling_interval() {
        let mut cpu = AdvancedCPU::parse(&Options::new()).unwrap();
        let local = Mutex::new(ProcessCollector::new());
        let (first, max, _) = cpu.read_from(&local);
        assert_eq!(first, 0.);
        assert_eq!(max, MAX_VALUE);
        let current = || {
            local
                .lock()
                .unwrap()
                .history
                .previous
                .keys()
                .find(|id| id.pid == std::process::id())
                .copied()
                .expect("current process in PDH snapshot")
        };
        let id = current();
        assert!(id.started > 0);
        std::thread::sleep(UPDATE_RATE);
        let (second, _, _) = cpu.read_from(&local);
        assert!(
            id == current(),
            "start counter changed for a running process"
        );
        assert!(second > 0., "process CPU delta was {second}");
    }
}
