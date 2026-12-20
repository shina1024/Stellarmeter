mod scripts;
use super::{Frame, Measure, Reading, Readings, script};
use super::{Request, Source};
use crate::{
    ini::Ini,
    metrics::Sample,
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

pub struct WebUpdate {
    pub name: String,
    pub actions: Vec<String>,
}
pub struct Measures {
    entries: Vec<(Section, Measure)>,
    scripts: bool,
    pub values: Readings,
    pub counter: u64,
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
            scripts: false,
            values,
            counter: 0,
        })
    }

    pub fn sections(&mut self) -> impl Iterator<Item = &mut Section> {
        self.entries.iter_mut().map(|(section, _)| section)
    }
}
pub struct Pass {
    index: usize,
    sample: Sample,
    clock: Clock,
    target: Option<Target>,
}
pub struct Interrupted {
    pub pass: Pass,
    pub name: String,
    pub actions: Vec<String>,
    pub commands: Vec<script::Command>,
}

impl Measures {
    pub fn update(
        &mut self,
        ini: &Ini,
        clock: Clock,
        target: Option<Target>,
    ) -> Result<Option<Interrupted>> {
        if target.is_none() {
            self.counter += 1;
        }
        self.resume(
            ini,
            Pass {
                index: 0,
                sample: Sample::default(),
                clock,
                target,
            },
        )
    }

    pub fn resume(&mut self, ini: &Ini, mut pass: Pass) -> Result<Option<Interrupted>> {
        let mut frame = Frame {
            displays: &ini.displays,
            now: pass.clock.now,
            locale: pass.clock.locale,
            counter: self.counter,
            sample: pass.sample,
        };
        for (section, measure) in self.entries.iter_mut().skip(pass.index) {
            pass.index += 1;
            if !section.due(pass.target.as_ref()) {
                continue;
            }
            if let Some(mut new) = section.update(ini, &self.values, Measure::parse)? {
                new.events.inherit(&measure.events);
                new.average.inherit(&mut measure.average);
                match (&mut new.source, &mut measure.source) {
                    (Source::Cpu(next), Source::Cpu(previous)) => next.inherit(previous),
                    (Source::Calc(next), Source::Calc(previous)) => next.inherit(previous),
                    (Source::Loop(next), Source::Loop(previous))
                        if new.invert == measure.invert =>
                    {
                        next.inherit(previous)
                    }
                    (Source::Script(next), Source::Script(previous)) => next.inherit(previous),
                    _ => {}
                }
                *measure = new;
            }
            let mut commands = Vec::new();
            let paused = section.enabled("paused");
            let disabled = section.enabled("disabled");
            if self.scripts
                && let Source::Script(script) = &mut measure.source
            {
                let view = script::View {
                    ini,
                    section,
                    values: &self.values,
                };
                script.initialize(view, &mut commands)?;
                if !paused && !disabled {
                    script.update(view, &mut commands)?;
                }
            }
            if paused || disabled {
                if !paused && let Some(reading) = self.values.get_mut(&section.name) {
                    *reading = Reading::default();
                }
                if !commands.is_empty() {
                    pass.sample = frame.sample;
                    return Ok(Some(Interrupted {
                        pass,
                        name: section.name.clone(),
                        actions: Vec::new(),
                        commands,
                    }));
                }
                continue;
            }
            let next = measure
                .read(&mut frame, &self.values)
                .with_context(|| format!("[{}]", section.name))?;
            let current = self
                .values
                .get_mut(&section.name)
                .context("missing measure state")?;
            let changed = current.value != next.value || current.text != next.text;
            *current = next;
            let actions = measure
                .events
                .evaluate(section, &self.values, changed)
                .with_context(|| format!("[{}]", section.name))?;
            if !actions.is_empty() || !commands.is_empty() {
                pass.sample = frame.sample;
                return Ok(Some(Interrupted {
                    pass,
                    name: section.name.clone(),
                    actions,
                    commands,
                }));
            }
        }
        Ok(None)
    }
}
impl Measures {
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
        response: Option<&super::Response>,
    ) -> Result<Vec<WebUpdate>> {
        use super::Response;
        let Some(root) = self.entries.iter().position(|(s, m)| {
            s.name == name
                && !s.enabled("disabled")
                && !s.enabled("paused")
                && matches!(&m.source, Source::Web(web) if web.owns(job))
        }) else {
            return Ok(Vec::new());
        };

        let mut changed_sections = Vec::new();
        if job.json {
            let data = match response {
                Some(Response::Json(data)) => Some(data),
                _ => None,
            };
            let mut children = std::collections::HashMap::<String, Vec<usize>>::new();
            for (i, (section, measure)) in self.entries.iter().enumerate() {
                if let Source::Web(web) = &measure.source
                    && let Some(parent) = web.parent()
                    && !section.enabled("disabled")
                    && !section.enabled("paused")
                {
                    children.entry(parent.into()).or_default().push(i);
                }
            }
            let mut pending = vec![(root, data)];
            while let Some((index, parent)) = pending.pop() {
                let (section, measure) = &mut self.entries[index];
                let Source::Web(web) = &mut measure.source else {
                    continue;
                };
                changed_sections.push(index);
                if let Some(node) = web.apply_json(parent)
                    && let Some(list) = children.remove(&section.name)
                {
                    pending.extend(list.into_iter().rev().map(|child| (child, Some(node))));
                }
            }
        } else {
            let data = match response {
                Some(Response::Captures(data)) => Some(data.as_slice()),
                _ => None,
            };
            for (index, (section, measure)) in self.entries.iter_mut().enumerate() {
                if let Source::Web(web) = &mut measure.source
                    && !section.enabled("disabled")
                    && !section.enabled("paused")
                    && web.accepts(name, job)
                    && web.apply(name, data)
                {
                    changed_sections.push(index);
                }
            }
        }
        let mut updated = Vec::new();
        for index in changed_sections {
            let (section, measure) = &mut self.entries[index];
            let next = measure.web_reading()?;
            let prev = &self.values[&section.name];
            let changed = prev.value != next.value || prev.text != next.text;
            self.values.insert(section.name.clone(), next);
            let mut actions = measure.events.received(section, &self.values, changed)?;
            if root == index
                && response.is_some()
                && let Some(finish) = section.options.get("finishaction")
            {
                actions.push(finish.clone());
            }
            updated.push(WebUpdate {
                name: section.name.clone(),
                actions,
            });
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

    pub fn reset_loop(&mut self, name: &str) -> Result<bool> {
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        let Source::Loop(counter) = &mut measure.source else {
            return Ok(false);
        };
        let value = counter.reset();
        self.values
            .insert(name.into(), measure.reading(value, 1., None)?);
        Ok(true)
    }

    pub fn action_timer(&self, name: &str) -> Option<&Section> {
        self.entries.iter().find_map(|(section, measure)| {
            (section.name == name && matches!(measure.source, Source::ActionTimer))
                .then_some(section)
        })
    }
}
