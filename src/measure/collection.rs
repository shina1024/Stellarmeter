use super::{Frame, Measure, Reading, Readings};
use crate::{
    ini::Ini,
    metrics::{Cpu, Sample},
    section::{Section, Target},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Local, Locale};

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
}
