use super::{MeasureUpdate, Measures, Source};
use crate::{
    ini::Ini,
    measure::{PingJob, PingResult},
    section::Section,
};
use anyhow::Result;
use std::sync::Arc;

fn enabled(section: &Section) -> bool {
    !section.enabled("disabled") && !section.enabled("paused")
}

impl Measures {
    pub fn pings(&self, allow_web: bool) -> Vec<(String, Arc<PingJob>)> {
        if !allow_web {
            return Vec::new();
        }
        self.entries
            .iter()
            .filter(|(section, _)| enabled(section))
            .filter_map(|(section, measure)| {
                let Source::Ping(ping) = &measure.source else {
                    return None;
                };
                ping.job().map(|job| (section.name.clone(), job))
            })
            .collect()
    }

    pub fn ping_owner(&self, name: &str, job: &Arc<PingJob>) -> Option<usize> {
        self.entries.iter().position(|(section, measure)| {
            section.name == name
                && enabled(section)
                && matches!(&measure.source, Source::Ping(ping) if ping.owns(job))
        })
    }

    pub fn receive_ping(
        &mut self,
        ini: &Ini,
        name: &str,
        job: &Arc<PingJob>,
        result: PingResult,
    ) -> Result<Vec<MeasureUpdate>> {
        let Some((section, measure)) = self.entries.iter_mut().find(|(s, _)| s.name == name) else {
            return Ok(Vec::new());
        };
        let Source::Ping(ping) = &mut measure.source else {
            return Ok(Vec::new());
        };
        let Some(finish) = ping.receive(job, result) else {
            return Ok(Vec::new());
        };
        let raw = ping.value;
        let next = measure.reading(raw, 1., None)?;
        let changed = self
            .values
            .get(name)
            .is_some_and(|previous| previous.value != next.value || previous.text != next.text);
        self.values.insert(name.into(), next);
        let mut actions = measure
            .events
            .received(section, &self.values, changed, ini)?;
        if finish
            && let Some(action) = section
                .options
                .get("finishaction")
                .filter(|action| !action.is_empty())
        {
            actions.push(action.clone());
        }
        Ok(vec![MeasureUpdate {
            name: name.into(),
            actions,
        }])
    }
}
