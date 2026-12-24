mod audio;
mod dragdrop;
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
use std::time::Instant;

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
                    (Source::AudioLevel(next), Source::AudioLevel(previous)) => {
                        next.inherit(previous)
                    }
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
                    (Source::Mouse(next), Source::Mouse(previous)) => next.inherit(previous),
                    (Source::DragDrop(next), Source::DragDrop(previous)) => next.inherit(previous),
                    _ => {}
                }
                *measure = new;
            }
            let mut commands = Vec::new();
            let paused = section.enabled("paused");
            let disabled = section.enabled("disabled");
            if disabled && let Source::AudioLevel(level) = &mut measure.source {
                level.disable();
            }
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
            let pending_change = match &mut measure.source {
                Source::DragDrop(dragdrop) => dragdrop.take_pending_change(),
                _ => false,
            };
            let next = measure
                .read(&mut frame, &self.values)
                .with_context(|| format!("[{}]", section.name))?;
            let current = self
                .values
                .get_mut(&section.name)
                .context("missing measure state")?;
            let changed =
                current.value != next.value || current.text != next.text || pending_change;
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
            if let Source::AudioLevel(level) = &mut measure.source {
                let (started, ended) = level.take_audio_events();
                if started
                    && let Some(action) = section
                        .options
                        .get("onaudiostartaction")
                        .filter(|action| !action.is_empty())
                {
                    actions.push(action.clone());
                }
                if ended
                    && let Some(action) = section
                        .options
                        .get("onaudioendaction")
                        .filter(|action| !action.is_empty())
                {
                    actions.push(action.clone());
                }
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

    pub fn has_mouse_measure(&self) -> bool {
        self.entries
            .iter()
            .any(|(_, measure)| matches!(measure.source, Source::Mouse(_)))
    }

    pub fn has_mouse_drag_action(&self) -> bool {
        self.entries.iter().any(|(section, measure)| {
            matches!(measure.source, Source::Mouse(_))
                && !section.enabled("paused")
                && !section.enabled("disabled")
                && ["left", "right", "middle", "x1", "x2"]
                    .iter()
                    .any(|button| {
                        section
                            .options
                            .get(&format!("{button}mousedragaction"))
                            .is_some_and(|value| !value.is_empty())
                    })
        })
    }

    pub fn mouse_measure_active(&self, name: &str) -> bool {
        self.entries.iter().any(|(section, measure)| {
            section.name.eq_ignore_ascii_case(name)
                && matches!(measure.source, Source::Mouse(_))
                && !section.enabled("paused")
                && !section.enabled("disabled")
        })
    }

    pub fn mouse_command(
        &mut self,
        name: &str,
        action: &str,
    ) -> Result<Option<crate::measure::MouseCommandResult>> {
        let Some((section, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(None);
        };
        let Source::Mouse(mouse) = &mut measure.source else {
            return Ok(None);
        };
        let command = mouse.command(&section.name, action)?;
        if matches!(
            command,
            crate::measure::MouseCommandResult::Capture(
                crate::measure::MouseCaptureCommand::Start { .. }
            )
        ) && (section.enabled("paused") || section.enabled("disabled"))
        {
            anyhow::bail!("Mouse measure [{}] is paused or disabled", section.name);
        }
        Ok(Some(command))
    }

    pub fn mouse_capture_event(
        &self,
        name: &str,
        button: &str,
    ) -> Option<crate::measure::MouseEvent> {
        let (section, measure) = self
            .entries
            .iter()
            .find(|(section, _)| section.name.eq_ignore_ascii_case(name))?;
        if section.enabled("paused") || section.enabled("disabled") {
            return None;
        }
        let Source::Mouse(mouse) = &measure.source else {
            return None;
        };
        let action = section
            .options
            .get(&format!("{button}mouseupaction"))
            .filter(|value| !value.is_empty())?;
        Some(crate::measure::MouseEvent {
            name: section.name.clone(),
            action: action.clone(),
            relative_to_skin: mouse.relative_to_skin,
        })
    }

    pub fn mouse_events(&mut self, event: &str) -> Vec<crate::measure::MouseEvent> {
        let fallback = event
            .strip_suffix("mousedoubleclickaction")
            .map(|button| format!("{button}mousedownaction"));
        let mut events = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("paused") || section.enabled("disabled") {
                continue;
            }
            let Source::Mouse(mouse) = &measure.source else {
                continue;
            };
            if !mouse.ready() {
                continue;
            }
            let action = section
                .options
                .get(event)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    fallback
                        .as_ref()
                        .and_then(|key| section.options.get(key))
                        .filter(|value| !value.is_empty())
                });
            if let Some(action) = action {
                events.push(crate::measure::MouseEvent {
                    name: section.name.clone(),
                    action: action.clone(),
                    relative_to_skin: mouse.relative_to_skin,
                });
            }
        }
        events
    }

    pub fn mouse_move_events(
        &mut self,
        pressed: Option<&str>,
        now: Instant,
    ) -> Vec<crate::measure::MouseEvent> {
        let drag = pressed.map(|button| format!("{button}mousedragaction"));
        let mut events = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("paused") || section.enabled("disabled") {
                continue;
            }
            let Source::Mouse(mouse) = &mut measure.source else {
                continue;
            };
            if !mouse.movement_ready(now) {
                continue;
            }
            for key in [
                "mousemoveaction".to_owned(),
                drag.clone().unwrap_or_default(),
            ] {
                if let Some(action) = section.options.get(&key).filter(|value| !value.is_empty()) {
                    events.push(crate::measure::MouseEvent {
                        name: section.name.clone(),
                        action: action.clone(),
                        relative_to_skin: mouse.relative_to_skin,
                    });
                }
            }
        }
        events
    }

    pub fn has_mouse_action(&self, actions: &[&str]) -> bool {
        self.entries.iter().any(|(section, measure)| {
            let Source::Mouse(mouse) = &measure.source else {
                return false;
            };
            mouse.ready()
                && !section.enabled("paused")
                && !section.enabled("disabled")
                && actions.iter().any(|key| {
                    section
                        .options
                        .get(*key)
                        .is_some_and(|value| !value.is_empty())
                })
        })
    }
}
