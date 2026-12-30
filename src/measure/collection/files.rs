use super::{MeasureUpdate, Measures, Source};
use crate::{
    ini::Ini,
    measure::files::{Navigation, Scan, Snapshot},
};
use anyhow::Result;
use std::sync::Arc;

pub(super) fn finish(
    measure: &mut super::Measure,
    section: &super::Section,
    actions: &mut Vec<String>,
) {
    if let Source::File(file) = &mut measure.source
        && file.finished()
        && let Some(action) = section
            .options
            .get("finishaction")
            .filter(|s| !s.is_empty())
    {
        actions.push(action.clone());
    }
}

pub enum FileCommand {
    Open(String),
    Properties(String),
    ContextMenu(String),
    Changed(Vec<MeasureUpdate>),
}

impl Measures {
    pub fn file_command(
        &mut self,
        ini: &Ini,
        name: &str,
        command: &str,
    ) -> Result<Option<FileCommand>> {
        let Some((_, measure)) = self.entries.iter().find(|(s, _)| s.name == name) else {
            return Ok(None);
        };
        let Source::File(file) = &measure.source else {
            return Ok(None);
        };
        let Some(action) = file.navigation(command, &self.values, name)? else {
            return Ok(None);
        };
        let root = file.parent().unwrap_or(name).to_owned();
        let Some((section, measure)) = self.entries.iter_mut().find(|(s, _)| s.name == root) else {
            return Ok(None);
        };
        let Source::File(owner) = &mut measure.source else {
            return Ok(None);
        };
        let empty = || Some(FileCommand::Changed(Vec::new()));
        if section.enabled("disabled") || section.enabled("paused") || owner.pending() {
            return Ok(empty());
        }
        match action {
            Navigation::Ignore => return Ok(empty()),
            Navigation::Open(path) => {
                return Ok(Some(FileCommand::Open(path.to_string_lossy().into_owned())));
            }
            Navigation::Properties(path) => {
                return Ok(Some(FileCommand::Properties(
                    path.to_string_lossy().into_owned(),
                )));
            }
            Navigation::ContextMenu(path) => {
                return Ok(Some(FileCommand::ContextMenu(
                    path.to_string_lossy().into_owned(),
                )));
            }
            Navigation::Page(page) => owner.page(page),
            Navigation::Read(path) => {
                owner.rescan(path, ini, self.background_files)?;
                if owner.pending() {
                    return Ok(empty());
                }
            }
        }
        Ok(Some(FileCommand::Changed(self.publish_files(&root, ini)?)))
    }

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
        ini: &Ini,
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
        self.publish_files(name, ini)
    }

    fn publish_files(&mut self, name: &str, ini: &Ini) -> Result<Vec<MeasureUpdate>> {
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
                let mut actions = measure
                    .events
                    .evaluate(section, &self.values, changed, ini)?;
                finish(measure, section, &mut actions);
                changes.push(MeasureUpdate {
                    name: section.name.clone(),
                    actions,
                });
            }
        }
        Ok(changes)
    }
}
