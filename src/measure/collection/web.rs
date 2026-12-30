use super::super::web::ApplyStatus;
use super::{MeasureUpdate, Measures, Source};
use crate::{
    ini::Ini,
    measure::{Request, Response},
    section::Section,
};
use anyhow::{Result, bail};
use std::{collections::HashMap, sync::Arc};

fn enabled(section: &Section) -> bool {
    !section.enabled("disabled") && !section.enabled("paused")
}

fn action<'a>(section: &'a Section, key: &str) -> Option<&'a String> {
    section.options.get(key).filter(|s| !s.is_empty())
}

impl Measures {
    pub fn requests(&mut self, allow_web: bool) -> Vec<(String, Arc<Request>)> {
        self.entries
            .iter_mut()
            .filter(|(section, _)| enabled(section))
            .filter_map(|(section, measure)| {
                let Source::Web(web) = &mut measure.source else {
                    return None;
                };
                web.take_request(allow_web)
                    .map(|job| (section.name.clone(), job))
            })
            .collect()
    }

    pub fn request_owner(&self, name: &str, job: &Arc<Request>) -> Option<usize> {
        self.entries.iter().position(|(section, measure)| {
            section.name == name
                && enabled(section)
                && matches!(&measure.source, Source::Web(web) if web.owns(job))
        })
    }

    pub fn web_command(&mut self, name: &str, command: &str) -> Result<bool> {
        let Some((_, measure)) = self.entries.iter_mut().find(|(s, _)| s.name == name) else {
            return Ok(false);
        };
        let Source::Web(web) = &mut measure.source else {
            return Ok(false);
        };
        if command.eq_ignore_ascii_case("Update") {
            web.refetch()?;
        } else if command.eq_ignore_ascii_case("Reset") {
            for (section, measure) in &mut self.entries {
                let Source::Web(web) = &mut measure.source else {
                    continue;
                };
                if section.name == name
                    || web
                        .parent()
                        .is_some_and(|parent| parent.eq_ignore_ascii_case(name))
                {
                    web.reset();
                    self.values
                        .insert(section.name.clone(), measure.web_reading()?);
                }
            }
        } else {
            bail!("unsupported WebParser command {command}")
        }
        Ok(true)
    }

    pub fn receive(
        &mut self,
        ini: &Ini,
        name: &str,
        job: &Arc<Request>,
        response: Option<&Response>,
    ) -> Result<Vec<MeasureUpdate>> {
        let Some(root) = self.request_owner(name, job) else {
            return Ok(Vec::new());
        };
        let Some(response) = response else {
            if job.is_download() {
                return self.download_failure(ini, root, job);
            }
            return Ok(action(&self.entries[root].0, "onconnecterroraction")
                .map(|command| MeasureUpdate {
                    name: name.into(),
                    actions: vec![command.clone()],
                })
                .into_iter()
                .collect());
        };
        if job.is_download() {
            return match response {
                Response::Downloaded(path) => self.download_success(ini, root, job, path),
                Response::DownloadError(_)
                | Response::Captures(_)
                | Response::Json(_)
                | Response::ParseError(_) => self.download_failure(ini, root, job),
            };
        }
        let results = if job.json {
            let data = match response {
                Response::Json(data) => Some(data),
                _ => None,
            };
            self.json_results(root, data, job)
        } else {
            let captures = match response {
                Response::Captures(data) => Some(data.as_slice()),
                _ => None,
            };
            self.capture_results(root, name, captures, job)
        };
        let mut updated = Vec::with_capacity(results.len());
        for (index, status) in results {
            let (section, measure) = &mut self.entries[index];
            let (downloads, download_error, parses_self) = match &mut measure.source {
                Source::Web(web) => (
                    web.download_enabled(),
                    web.take_download_error(),
                    web.parses_self(),
                ),
                _ => (false, false, false),
            };
            let next = measure.web_reading()?;
            let prev = &self.values[&section.name];
            let changed = prev.value != next.value || prev.text != next.text;
            self.values.insert(section.name.clone(), next);
            let mut actions = measure
                .events
                .received(section, &self.values, changed, ini)?;
            if download_error {
                if let Some(error) = action(section, "ondownloaderroraction") {
                    actions.push(error.clone());
                }
            } else if status == ApplyStatus::Error {
                if let Some(error) = action(section, "onregexperroraction") {
                    actions.push(error.clone());
                } else if !downloads
                    && parses_self
                    && let Some(finish) = action(section, "finishaction")
                {
                    actions.push(finish.clone());
                }
            } else if status != ApplyStatus::Unresolved
                && !downloads
                && parses_self
                && let Some(finish) = action(section, "finishaction")
            {
                actions.push(finish.clone());
            }
            updated.push(MeasureUpdate {
                name: section.name.clone(),
                actions,
            });
        }
        Ok(updated)
    }

    fn download_success(
        &mut self,
        ini: &Ini,
        index: usize,
        job: &Arc<Request>,
        path: &str,
    ) -> Result<Vec<MeasureUpdate>> {
        let (section, measure) = &mut self.entries[index];
        let Source::Web(web) = &mut measure.source else {
            return Ok(Vec::new());
        };
        web.finish_download(job, path.to_owned());
        let next = measure.web_reading()?;
        let prev = &self.values[&section.name];
        let changed = prev.value != next.value || prev.text != next.text;
        self.values.insert(section.name.clone(), next);
        let mut actions = measure
            .events
            .received(section, &self.values, changed, ini)?;
        if let Some(finish) = action(section, "finishaction") {
            actions.push(finish.clone());
        }
        Ok(vec![MeasureUpdate {
            name: section.name.clone(),
            actions,
        }])
    }

    fn download_failure(
        &mut self,
        ini: &Ini,
        index: usize,
        job: &Arc<Request>,
    ) -> Result<Vec<MeasureUpdate>> {
        let (section, measure) = &mut self.entries[index];
        if let Source::Web(web) = &mut measure.source {
            web.fail_download(job);
        }
        let next = measure.web_reading()?;
        let prev = &self.values[&section.name];
        let changed = prev.value != next.value || prev.text != next.text;
        self.values.insert(section.name.clone(), next);
        let mut actions = measure
            .events
            .received(section, &self.values, changed, ini)?;
        if let Some(error) = action(section, "ondownloaderroraction") {
            actions.push(error.clone());
        }
        Ok(vec![MeasureUpdate {
            name: section.name.clone(),
            actions,
        }])
    }

    fn capture_results(
        &mut self,
        root: usize,
        name: &str,
        data: Option<&[String]>,
        job: &Arc<Request>,
    ) -> Vec<(usize, ApplyStatus)> {
        let log_substring_errors = match &self.entries[root].1.source {
            Source::Web(web) => web.logs_substring_errors(),
            _ => true,
        };
        self.entries
            .iter_mut()
            .enumerate()
            .filter_map(|(index, (section, measure))| {
                let Source::Web(web) = &mut measure.source else {
                    return None;
                };
                (enabled(section) && (index == root || web.parent() == Some(name))).then(|| {
                    (
                        index,
                        web.apply_capture(data, Some(job.as_ref()), log_substring_errors),
                    )
                })
            })
            .collect()
    }

    fn json_results(
        &mut self,
        root: usize,
        data: Option<&serde_json::Value>,
        job: &Arc<Request>,
    ) -> Vec<(usize, ApplyStatus)> {
        let mut children = HashMap::<String, Vec<usize>>::new();
        for (i, (section, measure)) in self.entries.iter().enumerate() {
            if let Source::Web(web) = &measure.source
                && let Some(parent) = web.parent()
                && enabled(section)
            {
                children.entry(parent.into()).or_default().push(i);
            }
        }
        let mut pending = vec![(root, data)];
        let mut results = Vec::new();
        while let Some((index, parent)) = pending.pop() {
            let (section, measure) = &mut self.entries[index];
            let Source::Web(web) = &mut measure.source else {
                continue;
            };
            let (node, status) = web.apply_json_capture(parent, Some(job.as_ref()));
            results.push((index, status));
            if let Some(node) = node
                && let Some(list) = children.remove(&section.name)
            {
                pending.extend(list.into_iter().rev().map(|child| (child, Some(node))));
            }
        }
        results
    }
}
