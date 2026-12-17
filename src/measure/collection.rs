use super::{Frame, Measure, Reading, Readings};
use super::{Request, Source};
use crate::{
    ini::Ini,
    metrics::{Cpu, Sample},
    section::{Section, Target},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Local, Locale};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Clock {
    pub now: DateTime<Local>,
    pub locale: Locale,
}

pub struct Measures {
    entries: Vec<(Section, Measure)>,
    pub values: Readings,
    pub counter: u64,
    cpu: Cpu,
}

impl Measures {
    pub fn parse(ini: &Ini) -> Result<Self> {
        let mut entries = Vec::new();
        let values = ini
            .sections
            .iter()
            .filter(|(_, opts)| opts.contains_key("measure"))
            .map(|(name, _)| (name.clone(), Reading::default()))
            .collect();
        for (name, opts) in &ini.sections {
            if !opts.contains_key("measure") {
                continue;
            }
            let section = Section::new(ini, name, &values).with_context(|| format!("[{name}]"))?;
            let measure = Measure::parse(&section.options).with_context(|| format!("[{name}]"))?;
            entries.push((section, measure));
        }
        Ok(Self {
            entries,
            values,
            counter: 0,
            cpu: Cpu::default(),
        })
    }

    pub fn sections(&mut self) -> impl Iterator<Item = &mut Section> {
        self.entries.iter_mut().map(|(section, _)| section)
    }

    pub fn update(&mut self, ini: &Ini, clock: Clock, target: Option<&Target>) -> Result<()> {
        if target.is_none() {
            self.counter += 1;
        }
        let mut frame = Frame {
            now: clock.now,
            locale: clock.locale,
            counter: self.counter,
            sample: Sample::default(),
            cpu: &mut self.cpu,
        };
        for (section, measure) in &mut self.entries {
            if !section.due(target) {
                continue;
            }
            if let Some(new) = section.update(ini, &self.values, Measure::parse)? {
                *measure = new;
            }
            if section.enabled("paused") {
                continue;
            }
            let next = if section.enabled("disabled") {
                Reading::default()
            } else {
                measure
                    .read(&mut frame, &self.values)
                    .with_context(|| format!("[{}]", section.name))?
            };
            if let Some(value) = self.values.get_mut(&section.name) {
                *value = next;
            }
        }
        Ok(())
    }
    pub fn requests(&mut self, allow_web: bool) -> Vec<(String, Arc<Request>)> {
        self.entries
            .iter_mut()
            .filter_map(|(section, measure)| {
                let Source::Web(web) = &mut measure.source else {
                    return None;
                };
                web.take_request(allow_web)
                    .map(|job| (section.name.clone(), job))
            })
            .collect()
    }

    pub fn receive(
        &mut self,
        name: &str,
        job: &Arc<Request>,
        response: Option<&[String]>,
    ) -> Result<Vec<String>> {
        let mut updated = Vec::new();
        if !self
            .entries
            .iter()
            .any(|(s, m)| s.name == name && matches!(&m.source,Source::Web(web) if web.owns(job)))
        {
            return Ok(updated);
        }
        for (section, measure) in &mut self.entries {
            let Source::Web(web) = &mut measure.source else {
                continue;
            };
            if section.enabled("disabled") || section.enabled("paused") {
                continue;
            }
            if web.accepts(name, job) && web.apply(name, response) {
                let next = measure.web_reading()?;
                self.values.insert(section.name.clone(), next);
                updated.push(section.name.clone());
            }
        }
        Ok(updated)
    }

    pub fn set_input(&mut self, name: &str, value: String) -> Result<()> {
        let (_, measure) = self
            .entries
            .iter_mut()
            .find(|(s, _)| s.name == name)
            .context("unknown input measure")?;
        let Source::Input(text) = &mut measure.source else {
            anyhow::bail!("not an input measure")
        };
        let number = value
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.);
        *text = value.clone();
        self.values
            .insert(name.into(), measure.reading(number, 1., Some(value))?);
        Ok(())
    }
    pub fn is_input(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|(s, m)| s.name == name && matches!(m.source, Source::Input(_)))
    }
}
