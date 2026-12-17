mod network;
mod substitute;
mod web;
pub use network::Traffic;
use network::{Direction, Network};
use substitute::Substitutions;
pub use web::Request;
use web::Web;
mod storage;
use crate::{
    formula::{Formula, number},
    ini::Options,
    metrics::{Cpu, Sample},
};
use anyhow::{Context, Result, bail, ensure};
use chrono::{
    DateTime, Local, Locale,
    format::{Item, StrftimeItems},
};
use std::collections::HashMap;
use storage::Storage;

enum Source {
    Cpu,
    Input(String),
    Ram,
    Swap,
    Network(Network),
    Web(Box<Web>),
    Storage(Storage),
    Calc(Formula),
    Time(Option<String>),
}

#[derive(Default, PartialEq)]
pub struct Reading {
    pub value: f64,
    pub fraction: f64,
    pub text: Option<String>,
    pub substitutions: Substitutions,
}

pub type Readings = HashMap<String, Reading>;

mod collection;
pub use collection::{Clock, Measures};

struct Frame<'a> {
    now: DateTime<Local>,
    locale: Locale,
    counter: u64,
    sample: Sample,
    cpu: &'a mut Cpu,
}

struct Measure {
    source: Source,
    min: f64,
    max: Option<f64>,
    invert: bool,
    substitutions: Substitutions,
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
            "inputtext" => Source::Input(String::new()),
            "plugin"
                if opts.get("plugin").is_some_and(|v| {
                    v.rsplit(['\\', '/']).next().is_some_and(|n| {
                        n.eq_ignore_ascii_case("inputtext")
                            || n.eq_ignore_ascii_case("inputtext.dll")
                    })
                }) =>
            {
                Source::Input(String::new())
            }
            "physicalmemory" => Source::Ram,
            "swapmemory" => Source::Swap,
            "netin" => Source::Network(Network::parse(opts, Direction::In)?),
            "netout" => Source::Network(Network::parse(opts, Direction::Out)?),
            "nettotal" => Source::Network(Network::parse(opts, Direction::Total)?),
            "webparser" => Source::Web(Box::new(Web::parse(opts)?)),
            "freediskspace" => Source::Storage(Storage::disk(opts)?),
            "recyclemanager" => Source::Storage(Storage::recycle(opts)?),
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
        let divisor = match &source {
            Source::Network(net) => net.divisor(),
            _ => 1.,
        };
        Ok(Self {
            source,
            substitutions: Substitutions::parse(opts.get("substitute").map_or("", String::as_str))?,
            min: opts.get("minvalue").map_or(Ok(0.), |v| number(v))? / divisor,
            max: opts
                .get("maxvalue")
                .map(|v| number(v))
                .transpose()?
                .map(|v| v / divisor),
            invert: opts.get("invertmeasure").is_some_and(|v| v == "1"),
        })
    }

    fn read(&mut self, frame: &mut Frame<'_>, values: &Readings) -> Result<Reading> {
        let mut text = None;
        let (raw, total) = match &mut self.source {
            Source::Network(net) => net.read(&mut frame.sample.traffic)?,
            Source::Web(web) => {
                web.tick();
                return self.web_reading();
            }
            Source::Storage(storage) => storage.read(&mut frame.sample.bin, &mut text)?,
            Source::Input(value) => {
                text = Some(value.clone());
                (
                    value
                        .parse::<f64>()
                        .ok()
                        .filter(|n| n.is_finite())
                        .unwrap_or(0.),
                    1.,
                )
            }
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
        self.reading(raw, total, text)
    }

    fn web_reading(&self) -> Result<Reading> {
        let Source::Web(web) = &self.source else {
            bail!("not WebParser")
        };
        let value = web
            .value
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite())
            .unwrap_or(0.);
        self.reading(value, 1., Some(web.value.clone()))
    }

    fn reading(&self, raw: f64, total: f64, text: Option<String>) -> Result<Reading> {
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
            text: text.map(|s| self.substitutions.apply(s)).transpose()?,
            substitutions: self.substitutions.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
