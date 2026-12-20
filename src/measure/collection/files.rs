use super::{MeasureUpdate, Measures, Source};
use crate::measure::files::{Scan, Snapshot};
use anyhow::Result;
use std::sync::Arc;

impl Measures {
    pub fn scans(&mut self) -> Vec<(String, Arc<Scan>)> {
        self.entries
            .iter_mut()
            .filter_map(|(section, measure)| {
                let Source::File(file) = &mut measure.source else {
                    return None;
                };
                file.take_scan().map(|job| (section.name.clone(), job))
            })
            .collect()
    }

    pub fn scanned(
        &mut self,
        name: &str,
        job: &Arc<Scan>,
        result: Snapshot,
    ) -> Result<Vec<MeasureUpdate>> {
        let Some((section, owner)) = self.entries.iter_mut().find(|(s, _)| s.name == name) else {
            return Ok(Vec::new());
        };
        let Source::File(file) = &mut owner.source else {
            return Ok(Vec::new());
        };
        if !file.complete(job, result) || section.enabled("disabled") || section.enabled("paused") {
            return Ok(Vec::new());
        }
        let mut changes = Vec::new();
        for child in [false, true] {
            for (section, measure) in &mut self.entries {
                let Source::File(file) = &measure.source else {
                    continue;
                };
                let selected = if child {
                    file.parent() == Some(name)
                } else {
                    section.name == name
                };
                if !selected || section.enabled("disabled") || section.enabled("paused") {
                    continue;
                }
                let next = measure.file_reading(&self.values)?;
                let previous = &self.values[&section.name];
                let changed = previous.value != next.value || previous.text != next.text;
                self.values.insert(section.name.clone(), next);
                let actions = measure.events.evaluate(section, &self.values, changed)?;
                changes.push(MeasureUpdate {
                    name: section.name.clone(),
                    actions,
                });
            }
        }
        Ok(changes)
    }
}
