use super::{MeasureUpdate, Measures, Source};
use crate::{
    ini::Ini,
    measure::{RunJob, RunResult},
};
use anyhow::Result;
use std::{path::PathBuf, sync::Arc};

impl Measures {
    pub fn run_command(
        &mut self,
        ini: &Ini,
        name: &str,
        action: &str,
    ) -> Result<Option<Vec<MeasureUpdate>>> {
        let allow_launch = self.permissions.allow_launch;
        let Some((_, measure)) = self.entries.iter_mut().find(|(s, _)| s.name == name) else {
            return Ok(None);
        };
        let (value, output) = {
            let Source::RunCommand(run) = &mut measure.source else {
                return Ok(None);
            };
            let value = match action.to_ascii_lowercase().as_str() {
                "run" => {
                    if run.job().is_some() {
                        let message =
                            format!("Error 101: Program still running: {}", run.program());
                        crate::debug::push_log("Notice", name.to_owned(), message.clone());
                        eprintln!("[{name}] {message}");
                        101.
                    } else if !allow_launch {
                        eprintln!("RunCommand blocked. Enable --allow-launch for trusted skins.");
                        103.
                    } else {
                        let root = ini
                            .variable("currentpath")
                            .map(PathBuf::from)
                            .unwrap_or_else(|| PathBuf::from("."));
                        run.start(&root, name);
                        0.
                    }
                }
                "close" | "kill" => {
                    if let Some(job) = run.job() {
                        if action.eq_ignore_ascii_case("kill") {
                            job.kill();
                        } else {
                            job.close();
                        }
                        return Ok(Some(Vec::new()));
                    }
                    let message = format!("Error 102: Program not running: {}", run.program());
                    crate::debug::push_log("Error", name.to_owned(), message.clone());
                    eprintln!("[{name}] {message}");
                    102.
                }
                _ => {
                    let message = format!("Error 100: Unknown command: {action}");
                    crate::debug::push_log("Notice", name.to_owned(), message.clone());
                    eprintln!("[{name}] {message}");
                    100.
                }
            };
            run.value = value;
            (value, run.result.clone())
        };
        let next = measure.reading(value, 1., Some(output))?;
        self.values.insert(name.into(), next);
        Ok(Some(vec![MeasureUpdate {
            name: name.into(),
            actions: Vec::new(),
        }]))
    }

    pub fn runs(&self) -> Vec<(String, Arc<RunJob>)> {
        if !self.permissions.allow_launch {
            return Vec::new();
        }
        self.entries
            .iter()
            .filter_map(|(section, measure)| {
                let Source::RunCommand(run) = &measure.source else {
                    return None;
                };
                run.job().map(|job| (section.name.clone(), job))
            })
            .collect()
    }

    pub fn run_owner(&self, name: &str, job: &Arc<RunJob>) -> Option<usize> {
        self.entries.iter().position(|(section, measure)| {
            section.name == name
                && matches!(&measure.source, Source::RunCommand(run) if run.owns(job))
        })
    }

    pub fn receive_run(
        &mut self,
        ini: &Ini,
        name: &str,
        job: &Arc<RunJob>,
        result: RunResult,
    ) -> Result<Vec<MeasureUpdate>> {
        let Some((section, measure)) = self.entries.iter_mut().find(|(s, _)| s.name == name) else {
            return Ok(Vec::new());
        };
        let (finish, value, output) = {
            let Source::RunCommand(run) = &mut measure.source else {
                return Ok(Vec::new());
            };
            let Some(finish) = run.receive(job, result) else {
                return Ok(Vec::new());
            };
            (finish, run.value, run.result.clone())
        };
        let next = measure.reading(value, 1., Some(output))?;
        let changed = self
            .values
            .get(name)
            .is_some_and(|previous| previous.value != next.value || previous.text != next.text);
        self.values.insert(name.into(), next);
        let mut actions = measure
            .events
            .received(section, &self.values, changed, ini)?;
        if finish && !job.finish_action().is_empty() {
            actions.push(job.finish_action().to_owned());
        }
        Ok(vec![MeasureUpdate {
            name: name.into(),
            actions,
        }])
    }

    pub fn stop_runs(&mut self) {
        for (_, measure) in &mut self.entries {
            if let Source::RunCommand(run) = &mut measure.source {
                run.stop();
            }
        }
    }
}
