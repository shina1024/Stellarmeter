use super::{Clock, FileCommand, MeasureUpdate, Measures, MediaCommand, Source};
use super::{MeasureResolver, ScriptAccess, Section};
use crate::measure::script;
use crate::{
    effect::Effect,
    ini::Ini,
    measure::{MouseCommandResult, ScriptCommand, TextMeasure, storage::Storage},
};
use anyhow::{Context, Result};

pub(crate) enum Outcome {
    Handled,
    Unsupported,
    Publish(Vec<MeasureUpdate>),
    Script(Vec<ScriptCommand>),
    Prompt,
}

pub(crate) struct CommandContext<'a> {
    pub ini: &'a Ini,
    pub clock: Clock,
    pub text: Option<&'a TextMeasure<'a>>,
    pub effects: &'a mut Vec<Effect>,
}

impl Measures {
    pub(crate) fn command(
        &mut self,
        name: &str,
        action: &str,
        context: CommandContext<'_>,
    ) -> Result<Outcome> {
        let CommandContext {
            ini,
            clock,
            text,
            effects,
        } = context;
        let Some((section, measure)) = self
            .entries
            .iter()
            .find(|(s, _)| s.name.eq_ignore_ascii_case(name))
        else {
            return Ok(Outcome::Unsupported);
        };
        match &measure.source {
            Source::Clipboard(_) => {
                let mut output = None;
                self.clipboard_command(name, action, &mut output);
                effects.extend(output.map(Effect::Clipboard));
            }
            Source::File(_) => match self.file_command(ini, name, action)? {
                Some(FileCommand::Open(path)) => effects.push(Effect::Open(vec![path])),
                Some(FileCommand::Properties(path)) => effects.push(Effect::Properties(path)),
                Some(FileCommand::ContextMenu(path)) => effects.push(Effect::ContextMenu(path)),
                Some(FileCommand::Changed(updates)) => return Ok(Outcome::Publish(updates)),
                None => return Ok(Outcome::Unsupported),
            },
            Source::Mouse(_) => match self.mouse_command(name, action)? {
                Some(MouseCommandResult::Capture(command)) => {
                    effects.push(Effect::MouseCapture(command))
                }
                None => return Ok(Outcome::Unsupported),
                Some(_) => {}
            },
            Source::Web(_) => {
                self.web_command(name, action)?;
            }
            Source::Loop(_) => {
                self.loop_command(name, action)?;
            }
            Source::UDisk(_) => effects.extend(
                self.udisk_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::UDisk),
            ),
            Source::MediaKey => effects.extend(
                self.media_key_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::Key),
            ),
            Source::WindowMessage(_) => effects.extend(
                self.window_message_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::WindowMessage),
            ),
            Source::Audio(_)
            | Source::NowPlaying(_)
            | Source::WebNowPlaying(_)
            | Source::Gpmdp(_)
            | Source::Itunes(_) => effects.push(Effect::Media(MediaCommand::Measure(
                section.name.clone(),
                action.into(),
            ))),
            Source::Plugin(_)
            | Source::HotKey(_)
            | Source::CursorColor(_)
            | Source::FrostedGlass(_) => {
                return Ok(self
                    .plugin_command(ini, name, action)?
                    .map_or(Outcome::Unsupported, Outcome::Script));
            }
            Source::RunCommand(_) => {
                return Ok(self
                    .run_command(ini, name, action)?
                    .map_or(Outcome::Unsupported, Outcome::Publish));
            }
            Source::Input(_) => return Ok(Outcome::Prompt),
            Source::ActionTimer => {
                effects.extend(crate::timer::command(section, action).map(Effect::Timer))
            }
            Source::Script(_) => {
                return Ok(self
                    .script_command(ini, name, action, clock, text)?
                    .map_or(Outcome::Unsupported, Outcome::Script));
            }
            Source::Storage(Storage::Count | Storage::Size) => {
                effects.extend(crate::recycle::RecycleCommand::parse(action).map(Effect::Recycle))
            }
            _ => return Ok(Outcome::Unsupported),
        }
        Ok(Outcome::Handled)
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
    pub fn contains(&self, name: &str) -> bool {
        self.entries
            .iter()
            .any(|(section, _)| section.name.eq_ignore_ascii_case(name))
    }

    pub fn loop_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let Some((section, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name.eq_ignore_ascii_case(name))
        else {
            return Ok(false);
        };
        let Source::Loop(counter) = &mut measure.source else {
            return Ok(false);
        };
        if !action.eq_ignore_ascii_case("reset") {
            crate::debug::push_log("Warning", name.to_owned(), "!CommandMeasure: Not supported");
            return Ok(true);
        }
        let value = counter.reset();
        let key = section.name.clone();
        self.values
            .insert(key, measure.reading_immediate(value, 1., None)?);
        Ok(true)
    }

    pub fn action_timer(&self, name: &str) -> Option<&Section> {
        self.entries.iter().find_map(|(section, measure)| {
            (section.name == name && matches!(measure.source, Source::ActionTimer))
                .then_some(section)
        })
    }

    pub(crate) fn udisk_command(
        &self,
        name: &str,
        action: &str,
    ) -> Result<Option<Vec<crate::measure::udisk::Command>>> {
        let Some((_, measure)) = self
            .entries
            .iter()
            .find(|(section, _)| section.name.eq_ignore_ascii_case(name))
        else {
            return Ok(None);
        };
        let Source::UDisk(disks) = &measure.source else {
            return Ok(None);
        };
        let parent_background = disks
            .parent_name()
            .and_then(|parent| {
                self.entries.iter().find_map(|(section, measure)| {
                    if section.name.eq_ignore_ascii_case(parent)
                        && let Source::UDisk(parent) = &measure.source
                        && parent.is_parent()
                    {
                        Some(parent.background())
                    } else {
                        None
                    }
                })
            })
            .unwrap_or(false);
        Ok(Some(disks.command(action, &self.values, parent_background)))
    }

    pub fn media_key_command(
        &self,
        name: &str,
        action: &str,
    ) -> Result<Option<Vec<crate::effect::Key>>> {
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
        let keys: Vec<_> = crate::effect::Key::command(action).into_iter().collect();
        if keys.is_empty() {
            crate::debug::push_log(
                "Error",
                name.to_owned(),
                format!("Unknown command: {action}"),
            );
        }
        Ok(Some(keys))
    }

    pub fn window_message_command(
        &self,
        name: &str,
        action: &str,
    ) -> Result<Option<Vec<crate::effect::SendRequest>>> {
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
        let Some((verb, rest)) = action.split_once(' ') else {
            crate::debug::push_log("Warning", name.to_owned(), "Unknown bang");
            return Ok(Some(Vec::new()));
        };
        let send_message = "SendMessage";
        if verb.len() > send_message.len()
            || !send_message.as_bytes()[..verb.len()].eq_ignore_ascii_case(verb.as_bytes())
        {
            crate::debug::push_log("Warning", name.to_owned(), "Unknown bang");
            return Ok(Some(Vec::new()));
        }
        let Some((message, wparam, lparam)) = crate::measure::window::parse_triple(rest) else {
            crate::debug::push_log(
                "Warning",
                name.to_owned(),
                "Incorrect number of arguments for bang",
            );
            return Ok(Some(Vec::new()));
        };
        Ok(Some(vec![window.send_request(message, wparam, lparam)]))
    }

    pub fn measure_bang_group_names(
        &self,
        group: &str,
        kind: crate::measure::MeasureBangKind,
    ) -> Vec<String> {
        let target = crate::section::Target::Group(group.to_owned());
        self.entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target)
                    && match kind {
                        crate::measure::MeasureBangKind::ActionTimer => {
                            matches!(measure.source, Source::ActionTimer)
                        }
                        crate::measure::MeasureBangKind::Loop => {
                            matches!(measure.source, Source::Loop(_))
                        }
                        crate::measure::MeasureBangKind::WebParser => {
                            matches!(measure.source, Source::Web(_))
                        }
                        crate::measure::MeasureBangKind::RunCommand => {
                            matches!(measure.source, Source::RunCommand(_))
                        }
                        crate::measure::MeasureBangKind::RecycleManager => matches!(
                            measure.source,
                            Source::Storage(
                                crate::measure::storage::Storage::Count
                                    | crate::measure::storage::Storage::Size
                            )
                        ),
                        crate::measure::MeasureBangKind::WindowMessage => {
                            matches!(measure.source, Source::WindowMessage(_))
                        }
                    }
            })
            .map(|(section, _)| section.name.clone())
            .collect()
    }

    pub(crate) fn window_blur(&self) -> crate::measure::Blur {
        self.entries
            .iter()
            .rev()
            .find_map(|(section, measure)| {
                if let Source::FrostedGlass(blur) = measure.source
                    && !section.enabled("disabled")
                {
                    return Some(blur);
                }
                None
            })
            .unwrap_or_default()
    }

    pub fn plugin_command(
        &mut self,
        ini: &Ini,
        name: &str,
        action: &str,
    ) -> Result<Option<Vec<script::Command>>> {
        let Some(index) = self
            .entries
            .iter()
            .position(|(section, _)| section.name.eq_ignore_ascii_case(name))
        else {
            return Ok(None);
        };
        let (before, rest) = self.entries.split_at_mut(index);
        let (entry, after) = rest.split_first_mut().unwrap();
        let measure = &mut entry.1;
        if let Source::HotKey(hotkey) = &mut measure.source {
            hotkey.command(action);
            return Ok(Some(Vec::new()));
        }
        if let Source::CursorColor(color) = &mut measure.source {
            if action.trim().eq_ignore_ascii_case("GetColor") {
                color.sample(ini, self.permissions.allow_write, true);
            }
            return Ok(Some(Vec::new()));
        }
        if let Source::FrostedGlass(blur) = &mut measure.source {
            blur.command(action);
            return Ok(Some(Vec::new()));
        }
        if matches!(measure.source, Source::MissingPlugin(_)) {
            return Ok(None);
        }
        let Source::Plugin(plugin) = &mut measure.source else {
            return Ok(None);
        };
        let (plugin_commands, resolver_commands) = {
            let resolver = MeasureResolver::split(
                &self.plugins,
                ini,
                &self.values,
                ScriptAccess::new(self.permissions, None),
                &*before,
                None,
                &*after,
            );
            plugin.execute(action, ini, &self.values, Some(&resolver))?;
            (plugin.take_commands(), resolver.take_commands())
        };
        let mut commands = plugin_commands
            .into_iter()
            .map(script::Command::Raw)
            .collect::<Vec<_>>();
        commands.extend(resolver_commands);
        Ok(Some(commands))
    }
}
