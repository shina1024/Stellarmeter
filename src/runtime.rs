mod driver;
mod textedit;
use crate::{bang::Bang, formula::number, skin::Skin};
use anyhow::{Result, ensure};
pub use driver::WindowEvent;
use driver::Work;

#[derive(Default)]
pub struct Effects {
    pub redraw: bool,
    pub refresh: bool,
    pub close: bool,
    pub host: Vec<crate::bang::HostAction>,
    pub window: Vec<crate::bang::WindowAction>,
    pub timers: Vec<crate::timer::Request>,
    pub open: Vec<Vec<String>>,
    pub properties: Vec<String>,
    pub writes: Vec<crate::persist::Change>,
    pub keys: Vec<crate::desktop::keys::Key>,
    pub window_messages: Vec<crate::measure::window::SendRequest>,
    pub recycle: Vec<crate::recycle::RecycleCommand>,
    pub mouse_capture: Vec<crate::measure::MouseCaptureCommand>,
    pub editor: Option<Box<crate::editor::Prompt>>,
    pub context_menu: Option<crate::desktop::menu::Kind>,
    pub restart_timer: bool,
    pub force_visible: Option<crate::skin::VisibilityChange>,
    pub clipboard: Option<String>,
}

impl Skin {
    fn apply(&mut self, bang: Bang, work: &mut Work) -> Result<()> {
        match bang {
            Bang::Audio(name, action) => {
                if let Some(updates) = self.measures.audio_action(&name, action)? {
                    work.publish(self, &updates)?;
                } else {
                    anyhow::bail!("audio bang requires an Audio measure [{name}]");
                }
            }
            Bang::TextEdit(name, command) => self.edit_command(&name, command, work)?,
            Bang::Host(command) => work.effects.host.push(command),
            Bang::Window(action) => work.effects.window.push(action),
            Bang::Write(change) => work.effects.writes.push(change),
            Bang::Variable(key, value) => {
                let value = if value.starts_with('(') && value.ends_with(')') {
                    number(&value)?.to_string()
                } else {
                    value
                };
                self.ini.section_mut("variables").insert(key, value);
            }
            Bang::Option(target, key, value) => {
                ensure!(
                    !matches!(key.as_str(), "measure" | "meter"),
                    "cannot change section type"
                );
                if matches!(&target, crate::section::Target::Name(name) if name.eq_ignore_ascii_case("rainmeter"))
                {
                    self.set_rainmeter_option(&key, &value)?;
                }
                let sections = self
                    .layers
                    .iter_mut()
                    .map(|l| &mut l.section)
                    .chain(self.measures.sections());
                for section in sections.filter(|s| s.matches(&target)) {
                    let options = self.ini.section_mut(&section.name);
                    if value.is_empty() {
                        options.remove(&key);
                    } else {
                        options.insert(key.clone(), value.clone());
                    }
                    section.dirty = true;
                }
            }
            Bang::Visibility(target, switch) => {
                for layer in self
                    .layers
                    .iter_mut()
                    .filter(|l| l.section.matches(&target))
                {
                    layer.hidden = switch.apply(layer.hidden);
                    self.ini
                        .meters
                        .insert(layer.section.name.clone(), layer.bounds());
                    self.ini
                        .section_mut(&layer.section.name)
                        .insert("hidden".into(), u8::from(layer.hidden).to_string());
                }
            }
            Bang::MeasureState(target, key, switch) => {
                for section in self.measures.sections().filter(|s| s.matches(&target)) {
                    let state = switch.apply(section.enabled(key));
                    let value = u8::from(state).to_string();
                    self.ini
                        .section_mut(&section.name)
                        .insert(key.into(), value.clone());
                    section.options.insert(key.into(), value);
                    if state && matches!(key, "paused" | "disabled") {
                        work.effects.mouse_capture.push(
                            crate::measure::MouseCaptureCommand::Stop {
                                name: section.name.clone(),
                            },
                        );
                    }
                }
            }
            Bang::Move(target, x, y) => {
                let x = number(&x)?.trunc().to_string();
                let y = number(&y)?.trunc().to_string();
                for layer in self
                    .layers
                    .iter_mut()
                    .filter(|l| l.section.matches(&target))
                {
                    let options = self.ini.section_mut(&layer.section.name);
                    options.insert("x".into(), x.clone());
                    options.insert("y".into(), y.clone());
                    layer.section.dirty = true;
                }
                work.meters(target);
            }
            Bang::MouseAction(target, options, mode) => {
                let mut changed = false;
                if matches!(
                    &target,
                    crate::section::Target::Name(name) if name.eq_ignore_ascii_case("rainmeter")
                ) {
                    changed = self.mouse_actions.apply(mode, &options);
                } else {
                    for layer in self
                        .layers
                        .iter_mut()
                        .filter(|layer| layer.section.matches(&target))
                    {
                        changed |= layer.mouse_actions.apply(mode, &options);
                    }
                }
                if changed {
                    work.effects.redraw = true;
                }
            }
            Bang::UpdateMeter(target) => work.meters(target),
            Bang::UpdateMeasure(target) => work.measures(target),
            Bang::Update => {
                work.cycle(self)?;
                work.effects.redraw = true;
            }
            Bang::SetUpdate(update) => {
                self.update = update;
                work.effects.restart_timer = true;
            }
            Bang::ForceEnableVisibleMode => {
                let change = self.force_visible_mode();
                if change.action || change.resume || change.shown {
                    work.effects.force_visible = Some(change);
                }
            }
            Bang::Redraw => work.effects.redraw = true,
            Bang::Delay(delay) => work.delay(delay),
            Bang::Refresh => work.effects.refresh = true,
            Bang::Close => work.effects.close = true,
            Bang::Command(name, action) => {
                if let Some(result) = self.measures.file_command(&self.ini, &name, &action)? {
                    match result {
                        crate::measure::FileCommand::Open(path) => {
                            work.effects.open.push(vec![path])
                        }
                        crate::measure::FileCommand::Properties(path) => {
                            work.effects.properties.push(path)
                        }
                        crate::measure::FileCommand::Changed(updates) => {
                            work.publish(self, &updates)?
                        }
                    }
                    return Ok(());
                }
                if let Some(result) = self.measures.mouse_command(&name, &action)? {
                    if let crate::measure::MouseCommandResult::Capture(command) = result {
                        work.effects.mouse_capture.push(command);
                    }
                    return Ok(());
                }
                if self.measures.web_command(&name, &action)? {
                    return Ok(());
                }
                if action.eq_ignore_ascii_case("reset") && self.measures.reset_loop(&name)? {
                    return Ok(());
                }
                if let Some(key) = self.measures.media_key_command(&name, &action)? {
                    work.effects.keys.push(key);
                    return Ok(());
                }
                if let Some(request) = self.measures.window_message_command(&name, &action)? {
                    work.effects.window_messages.push(request);
                    return Ok(());
                }
                if let Some(updates) = self.measures.audio_command(&name, &action)? {
                    work.publish(self, &updates)?;
                    return Ok(());
                }
                if self.measures.nowplaying_command(&name, &action)? {
                    return Ok(());
                }
                if let Some(updates) = self.measures.run_command(&self.ini, &name, &action)? {
                    work.publish(self, &updates)?;
                    return Ok(());
                }
                if self.measures.is_input(&name) {
                    work.batch(crate::editor::Batch::new(self, name, &action)?);
                } else if let Some(section) = self.measures.action_timer(&name) {
                    work.effects
                        .timers
                        .push(crate::timer::command(section, &action)?);
                } else if let Some(commands) =
                    self.measures.script_command(&self.ini, &name, &action)?
                {
                    work.script(&name, commands)?;
                } else if crate::measure::measure_type(self.ini.section(&name)?)?
                    == "recyclemanager"
                {
                    let Some(command) = crate::recycle::RecycleCommand::parse(&action) else {
                        anyhow::bail!("unsupported command on [{name}]")
                    };
                    work.effects.recycle.push(command);
                } else {
                    anyhow::bail!("unsupported command on [{name}]")
                }
            }
            Bang::Open(args) => work.effects.open.push(args),
            Bang::SetClip(text) => work.effects.clipboard = Some(text),
            Bang::Log(message, level) => eprintln!("[{}] {message}", level.as_str()),
            Bang::SendKey(key) => work.effects.keys.push(key),
            Bang::SkinCustomMenu => {
                work.effects.context_menu = Some(crate::desktop::menu::Kind::Custom);
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests;
