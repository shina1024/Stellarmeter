mod audio;
mod files;
pub use files::FileCommand;
mod ping;
mod run;
mod scripts;
mod web;
use super::Source;
use super::{Frame, Measure, Reading, Readings, script};
use crate::{
    ini::Ini,
    metrics::Sample,
    section::{Section, Target},
};
use anyhow::{Context, Result};
use chrono::{DateTime, Local, Locale};

#[derive(Clone, Copy)]
pub struct Clock {
    pub now: DateTime<Local>,
    pub locale: Locale,
}

pub struct MeasureUpdate {
    pub name: String,
    pub actions: Vec<String>,
}
pub struct Measures {
    entries: Vec<(Section, Measure)>,
    scripts: bool,
    pub background_files: bool,
    pub allow_writes: bool,
    pub allow_launch: bool,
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
            background_files: false,
            allow_writes: false,
            allow_launch: false,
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
            allow_launch: self.allow_launch,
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
                    (Source::Input(next), Source::Input(previous)) => {
                        *next = std::mem::take(previous)
                    }
                    (Source::AdvancedCPU(next), Source::AdvancedCPU(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::Audio(next), Source::Audio(previous)) => next.inherit(previous),
                    (Source::Cpu(next), Source::Cpu(previous)) => next.inherit(previous),
                    (Source::Calc(next), Source::Calc(previous)) => next.inherit(previous),
                    (Source::Loop(next), Source::Loop(previous))
                        if new.invert == measure.invert =>
                    {
                        next.inherit(previous)
                    }
                    (Source::Script(next), Source::Script(previous)) => next.inherit(previous),
                    (Source::Web(next), Source::Web(previous)) => next.inherit(previous),
                    (Source::Ping(next), Source::Ping(previous)) => next.inherit(previous),
                    (Source::PerfMon(next), Source::PerfMon(previous)) => next.inherit(previous),
                    (Source::NowPlaying(next), Source::NowPlaying(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::WifiStatus(next), Source::WifiStatus(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::RunCommand(next), Source::RunCommand(previous)) => {
                        next.inherit(previous)
                    }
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
            if let Source::File(file) = &mut measure.source {
                if self.allow_writes {
                    file.enable_icon_export(ini, &section.options)
                        .with_context(|| format!("[{}] IconPath", section.name))?;
                }
                file.update(ini, self.background_files)
                    .with_context(|| format!("[{}]", section.name))?;
                if file.pending()
                    || file.parent().is_some_and(|name| {
                        self.values.get(name).is_some_and(|r| r.files.is_none())
                    })
                {
                    if file.textual()
                        && let Some(value) = self.values.get_mut(&section.name)
                    {
                        value.text.get_or_insert_default();
                    }
                    continue;
                }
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
            let mut actions = measure
                .events
                .evaluate(section, &self.values, changed)
                .with_context(|| format!("[{}]", section.name))?;
            if let Source::NowPlaying(nowplaying) = &mut measure.source
                && nowplaying.take_track_changed()
                && let Some(action) = section
                    .options
                    .get("trackchangeaction")
                    .filter(|action| !action.is_empty())
            {
                actions.push(action.clone());
            }
            files::finish(measure, section, &mut actions);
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

    pub fn media_key_command(
        &self,
        name: &str,
        action: &str,
    ) -> Result<Option<crate::desktop::keys::Key>> {
        let Some((_, measure)) = self
            .entries
            .iter()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(None);
        };
        if !matches!(measure.source, Source::MediaKey) {
            return Ok(None);
        }
        Ok(Some(crate::desktop::keys::Key::command(action)?))
    }

    pub fn window_message_command(
        &self,
        name: &str,
        action: &str,
    ) -> Result<Option<crate::measure::window::SendRequest>> {
        let Some((_, measure)) = self
            .entries
            .iter()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(None);
        };
        let Source::WindowMessage(window) = &measure.source else {
            return Ok(None);
        };
        let action = action.trim_start();
        let Some((verb, rest)) = action.split_once(char::is_whitespace) else {
            anyhow::bail!("unknown bang");
        };
        let verb = verb.to_ascii_lowercase();
        if verb.is_empty() || !"sendmessage".starts_with(&verb) {
            anyhow::bail!("unknown bang");
        }
        let Some((message, wparam, lparam)) = crate::measure::window::parse_triple(rest) else {
            anyhow::bail!("incorrect number of arguments for bang");
        };
        Ok(Some(window.send_request(message, wparam, lparam)))
    }

    pub fn nowplaying_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        let Source::NowPlaying(nowplaying) = &mut measure.source else {
            return Ok(false);
        };
        nowplaying.command(action)?;
        Ok(true)
    }
}
