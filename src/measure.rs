use crate::{
    formula::{Formula, number},
    ini::{Ini, Options},
    metrics::{Cpu, Sample},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{
    DateTime, Local, Locale,
    format::{Item, StrftimeItems},
};
use std::collections::HashMap;

enum Source {
    Cpu,
    Ram,
    Swap,
    Calc(Formula),
    Time(Option<String>),
}

#[derive(Default, PartialEq)]
pub struct Reading {
    pub value: f64,
    pub fraction: f64,
    pub text: Option<String>,
}

pub type Readings = HashMap<String, Reading>;

pub struct Measures {
    entries: Vec<(String, Measure)>,
    pub values: Readings,
    counter: u64,
    cpu: Cpu,
}

impl Measures {
    pub fn parse(ini: &Ini) -> Result<Self> {
        let mut entries = Vec::new();
        let mut values = Readings::new();
        for (name, section) in &ini.sections {
            if !section.contains_key("measure") {
                continue;
            }
            let opts = ini.resolve(section).with_context(|| format!("[{name}]"))?;
            let measure = Measure::parse(&opts).with_context(|| format!("[{name}]"))?;
            entries.push((name.clone(), measure));
            values.insert(name.clone(), Reading::default());
        }
        Ok(Self {
            entries,
            values,
            counter: 0,
            cpu: Cpu::default(),
        })
    }

    pub fn update(&mut self, now: DateTime<Local>, locale: Locale) -> Result<bool> {
        self.counter += 1;
        let mut frame = Frame {
            now,
            locale,
            counter: self.counter,
            sample: Sample::default(),
            cpu: &mut self.cpu,
        };
        let mut changed = false;
        for (name, measure) in &mut self.entries {
            if !measure.schedule.due() {
                continue;
            }
            let next = measure
                .read(&mut frame, &self.values)
                .with_context(|| format!("[{name}]"))?;
            if let Some(value) = self.values.get_mut(name)
                && next != *value
            {
                *value = next;
                changed = true;
            }
        }
        Ok(changed)
    }
}

struct Frame<'a> {
    now: DateTime<Local>,
    locale: Locale,
    counter: u64,
    sample: Sample,
    cpu: &'a mut Cpu,
}

pub struct Schedule {
    divider: i32,
    remaining: Option<u32>,
}

impl Schedule {
    pub fn parse(opts: &Options) -> Result<Self> {
        let divider = opts.get("updatedivider").map_or(Ok(1), |v| v.parse())?;
        ensure!(divider != 0, "UpdateDivider must be nonzero");
        Ok(Self {
            divider,
            remaining: Some(0),
        })
    }

    pub fn due(&mut self) -> bool {
        match self.remaining {
            None => false,
            Some(0) => {
                self.remaining = u32::try_from(self.divider).ok().map(|n| n - 1);
                true
            }
            Some(n) => {
                self.remaining = Some(n - 1);
                false
            }
        }
    }
}

struct Measure {
    source: Source,
    schedule: Schedule,
    min: f64,
    max: Option<f64>,
    invert: bool,
}

impl Measure {
    fn parse(opts: &Options) -> Result<Self> {
        let source = match opts
            .get("measure")
            .context("missing Measure")?
            .to_ascii_lowercase()
            .as_str()
        {
            "cpu" => {
                ensure!(
                    opts.get("processor").is_none_or(|p| p == "0"),
                    "only Processor=0 is supported"
                );
                Source::Cpu
            }
            "physicalmemory" => Source::Ram,
            "swapmemory" => Source::Swap,
            "calc" => Source::Calc(Formula::parse(
                opts.get("formula").map_or("0", String::as_str),
            )?),
            "time" => {
                let format = opts.get("format").map(|s| s.replace("%#", "%-"));
                if let Some(fmt) = &format {
                    ensure!(
                        !StrftimeItems::new(fmt).any(|i| matches!(i, Item::Error)),
                        "invalid time format {fmt}"
                    );
                }
                Source::Time(format)
            }
            kind => bail!("unsupported measure {kind}"),
        };
        Ok(Self {
            source,
            schedule: Schedule::parse(opts)?,
            min: opts.get("minvalue").map_or(Ok(0.), |v| number(v))?,
            max: opts.get("maxvalue").map(|v| number(v)).transpose()?,
            invert: opts.get("invertmeasure").is_some_and(|v| v == "1"),
        })
    }

    fn read(&self, frame: &mut Frame<'_>, values: &Readings) -> Result<Reading> {
        let mut text = None;
        let (raw, total) = match &self.source {
            Source::Cpu => (frame.sample.cpu(frame.cpu)?, 100.),
            Source::Ram | Source::Swap => {
                let status = frame.sample.memory()?;
                let (total, available) = if matches!(self.source, Source::Ram) {
                    (status.ullTotalPhys, status.ullAvailPhys)
                } else {
                    (status.ullTotalPageFile, status.ullAvailPageFile)
                };
                (total.saturating_sub(available) as f64, total as f64)
            }
            Source::Calc(formula) => {
                let value = formula.eval(&mut |name| {
                    if let Some(reading) = values.get(name) {
                        Ok(reading.value)
                    } else if name == "counter" {
                        Ok(frame.counter as f64)
                    } else {
                        bail!("unknown measure {name}")
                    }
                })?;
                (value, 1.)
            }
            Source::Time(format) => {
                let formatted = frame
                    .now
                    .format_localized(format.as_deref().unwrap_or("%H:%M:%S"), frame.locale)
                    .to_string();
                let value = if format.is_some() {
                    formatted.trim().parse::<f64>().unwrap_or(0.)
                } else {
                    (frame.now.naive_local().and_utc().timestamp() + 11_644_473_600) as f64
                };
                text = Some(formatted);
                (value, 1.)
            }
        };
        let max = self.max.unwrap_or(total);
        let value = if self.invert {
            max + self.min - raw
        } else {
            raw
        };
        let fraction = if max > self.min {
            ((value - self.min) / (max - self.min)).clamp(0., 1.)
        } else {
            0.
        };
        Ok(Reading {
            value,
            fraction,
            text,
        })
    }
}

#[cfg(test)]
mod tests;
