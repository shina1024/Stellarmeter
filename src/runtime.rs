mod driver;
mod textedit;
use crate::{
    bang::Bang,
    formula::{format_result, number},
    skin::Skin,
};
use anyhow::{Context, Result, ensure};
pub use driver::WindowEvent;
use driver::Work;

mod effects;
pub use crate::effect::Effect;
pub use effects::Effects;

pub(crate) fn sound_path(ini: &crate::ini::Ini, file: &str) -> Result<std::path::PathBuf> {
    ensure!(!file.trim().is_empty(), "missing Play sound file");
    local_path(ini, file)
}

pub(crate) fn wallpaper_path(ini: &crate::ini::Ini, file: &str) -> Result<std::path::PathBuf> {
    ensure!(!file.trim().is_empty(), "missing SetWallpaper file");
    local_path(ini, file)
}

fn local_path(ini: &crate::ini::Ini, file: &str) -> Result<std::path::PathBuf> {
    use std::path::Path;
    let path = Path::new(file);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        Path::new(
            ini.variable("currentpath")
                .context("missing skin directory")?,
        )
        .join(path)
    };
    ensure!(crate::config::local_path(&path), "expected a local file");
    Ok(path)
}

impl Skin {
    fn apply(
        &mut self,
        bang: Bang,
        work: &mut Work,
        clock: crate::measure::Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<()> {
        match bang {
            Bang::Audio(name, action) => {
                work.effects
                    .commands
                    .push(Effect::Media(crate::measure::MediaCommand::Audio(
                        name, action,
                    )));
            }
            Bang::AudioGroup(group, action) => {
                work.effects.commands.push(Effect::Media(
                    crate::measure::MediaCommand::AudioGroup(group, action),
                ));
            }
            Bang::TextEdit(name, command) => self.edit_command(&name, command, work, measure)?,
            Bang::TextEditGroup(group, command) => {
                let target = crate::section::Target::Group(group);
                let names: Vec<_> = self
                    .layers
                    .iter()
                    .filter(|layer| layer.section.matches(&target) && layer.meter.edit.is_some())
                    .map(|layer| layer.section.name.clone())
                    .collect();
                for name in names {
                    self.edit_command(&name, command.clone(), work, measure)?;
                }
            }
            Bang::Host(command) => work.effects.commands.push(Effect::Host(command)),
            Bang::Window(action) => {
                if let crate::bang::WindowAction::Move(x, y) = action {
                    self.ini.set_window_position(x, y);
                }
                work.effects.commands.push(Effect::Window(action));
            }
            Bang::Write(change) => work.effects.commands.push(Effect::Write(change)),
            Bang::Variable(key, value) => {
                let value = if value.starts_with('(') && value.ends_with(')') {
                    number(&value).map(format_result).unwrap_or(value)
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
                    if key.starts_with("context") {
                        self.set_rainmeter_option(&key, &value)?;
                    }
                    return Ok(());
                }
                for layer in self
                    .layers
                    .iter_mut()
                    .filter(|layer| layer.section.matches(&target))
                {
                    let options = self.ini.section_mut(&layer.section.name);
                    if value.is_empty() {
                        options.remove(&key);
                    } else {
                        options.insert(key.clone(), value.clone());
                    }
                    layer.section.dirty = true;
                    layer.string_text = None;
                }
                for section in self
                    .measures
                    .sections()
                    .filter(|section| section.matches(&target))
                {
                    let options = self.ini.section_mut(&section.name);
                    if value.is_empty() {
                        options.remove(&key);
                    } else {
                        options.insert(key.clone(), value.clone());
                    }
                    section.dirty = true;
                }
            }
            Bang::MeterOption(target, key, value) => {
                ensure!(
                    !matches!(key.as_str(), "measure" | "meter"),
                    "cannot change section type"
                );
                let indices: Vec<_> = self
                    .layers
                    .iter()
                    .enumerate()
                    .filter(|(_, layer)| layer.section.matches(&target))
                    .map(|(index, _)| index)
                    .collect();
                for &index in &indices {
                    let name = self.layers[index].section.name.clone();
                    let options = self.ini.section_mut(&name);
                    if value.is_empty() {
                        options.remove(&key);
                    } else {
                        options.insert(key.clone(), value.clone());
                    }
                    self.layers[index].section.dirty = true;
                }
                for index in indices {
                    let string_text = self.layers[index].string_text.clone();
                    let text = self.layers[index].text.clone();
                    self.refresh_layer(index, false, measure)?;
                    if string_text.is_some() {
                        self.layers[index].string_text = string_text;
                        self.layers[index].text = text;
                    }
                }
                work.flush_pending(self)?;
            }
            Bang::MeterText(target, text) => {
                for layer in self
                    .layers
                    .iter_mut()
                    .filter(|layer| layer.section.matches(&target))
                {
                    if matches!(layer.meter.kind, crate::meter::Kind::String(_)) {
                        layer.string_text = Some(text.clone());
                    }
                }
            }
            Bang::Visibility(target, switch) => {
                for layer in self
                    .layers
                    .iter_mut()
                    .filter(|l| l.section.matches(&target))
                {
                    layer.hidden = switch.apply(layer.hidden);
                    let hidden = u8::from(layer.hidden).to_string();
                    layer
                        .section
                        .options
                        .insert("hidden".into(), hidden.clone());
                    self.ini
                        .meters
                        .insert(layer.section.name.clone(), layer.bounds());
                    self.ini
                        .anchors
                        .insert(layer.section.name.clone(), layer.anchor());
                    self.ini
                        .section_mut(&layer.section.name)
                        .insert("hidden".into(), hidden);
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
                        work.effects.commands.push(Effect::MouseCapture(
                            crate::measure::MouseCaptureCommand::Stop {
                                name: section.name.clone(),
                            },
                        ));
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
                self.schedule.interval = update;
                work.effects.restart_timer = true;
            }
            Bang::ForceEnableVisibleMode => {
                let change = self.force_visible_mode();
                if change.action || change.resume || change.shown {
                    work.effects.commands.push(Effect::Visibility(change));
                }
            }
            Bang::ResetStats => crate::measure::reset_network_stats(),
            Bang::Redraw => work.effects.redraw = true,
            Bang::Delay(delay) => work.delay(delay),
            Bang::Refresh => work.effects.refresh = true,
            Bang::Close => work.effects.close = true,
            Bang::Command(name, action) => {
                match self.command_measure(&name, &action, work, clock, measure) {
                    Ok(true) => {}
                    Ok(false) => {
                        let message = if self.measures.contains(&name) {
                            "!CommandMeasure: Not supported".to_owned()
                        } else {
                            format!("!CommandMeasure: [{name}] not found")
                        };
                        crate::debug::push_log("Warning", name.clone(), message);
                    }
                    Err(error) => {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                }
            }
            Bang::NowPlaying(name, action) => {
                work.effects
                    .commands
                    .push(Effect::Media(crate::measure::MediaCommand::Bang(
                        name, action,
                    )));
            }
            Bang::NowPlayingGroup(group, action) => {
                work.effects
                    .commands
                    .push(Effect::Media(crate::measure::MediaCommand::Group(
                        group, action,
                    )));
            }
            Bang::Mouse(name, action) => {
                if let Some(result) = self.measures.mouse_bang_command(&name, &action)? {
                    if let crate::measure::MouseCommandResult::Capture(command) = result {
                        work.effects.commands.push(Effect::MouseCapture(command));
                    }
                } else {
                    crate::debug::push_log("Error", "Mouse", format!("Mouse: [{name}] not found"));
                }
            }
            Bang::MouseGroup(group, action) => {
                work.effects.commands.extend(
                    self.measures
                        .mouse_bang_group(&group, &action)?
                        .into_iter()
                        .map(Effect::MouseCapture),
                );
            }
            Bang::CommandGroup(group, action) => {
                let target = crate::section::Target::Group(group);
                let names: Vec<_> = self
                    .measures
                    .sections()
                    .filter(|section| section.matches(&target))
                    .map(|section| section.name.clone())
                    .collect();
                for name in names {
                    match self.command_measure(&name, &action, work, clock, measure) {
                        Ok(true) => {}
                        Ok(false) => {
                            crate::debug::push_log(
                                "Warning",
                                name.clone(),
                                "!CommandMeasure: Not supported",
                            );
                        }
                        Err(error) => {
                            let message = format!("{error:#}");
                            crate::debug::push_log("Error", name.clone(), message.clone());
                            eprintln!("[{name}] {message}");
                        }
                    }
                }
            }
            Bang::MeasureGroup(group, action, kind) => {
                let names = self.measures.measure_bang_group_names(&group, kind);
                for name in names {
                    if let Err(error) = self.command_measure(&name, &action, work, clock, measure) {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                }
            }
            Bang::CommandGroupMember(name, action) => {
                match self.command_measure(&name, &action, work, clock, measure) {
                    Ok(true) => {}
                    Ok(false) => crate::debug::push_log(
                        "Warning",
                        name.clone(),
                        "!CommandMeasure: Not supported",
                    ),
                    Err(error) => {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                }
            }
            Bang::Open(args) => work.effects.commands.push(Effect::Open(args)),
            Bang::Play(file, looped) => {
                if !file.is_empty() {
                    let file = sound_path(&self.ini, &file)?;
                    work.effects
                        .commands
                        .push(Effect::Sound(crate::effect::Sound::Play { file, looped }));
                }
            }
            Bang::PlayStop => work
                .effects
                .commands
                .push(Effect::Sound(crate::effect::Sound::Stop)),
            Bang::SetClip(text) => work.effects.commands.push(Effect::Clipboard(text)),
            Bang::SetWallpaper(file, style) => {
                let file = wallpaper_path(&self.ini, &file)?;
                work.effects
                    .commands
                    .push(Effect::Wallpaper(crate::effect::Wallpaper { file, style }));
            }
            Bang::Log(message, level) => {
                let source = match (
                    self.ini.variable("currentconfig"),
                    self.ini.variable("currentfile"),
                ) {
                    (Some(config), Some(file)) => format!("{config}\\{file}"),
                    (Some(config), None) => config.to_owned(),
                    (None, Some(file)) => file.to_owned(),
                    (None, None) => "Stellarmeter".into(),
                };
                crate::debug::push_log(level.as_str(), source, message.clone());
                eprintln!("[{}] {message}", level.as_str());
            }
            Bang::SendKey(key) => work.effects.commands.push(Effect::Key(key)),
            Bang::EditSkin => {
                let file = self
                    .ini
                    .variable("currentfile")
                    .context("missing skin filename")?;
                let path =
                    crate::persist::destination(&self.ini, std::path::Path::new(file), true)?;
                work.effects
                    .commands
                    .push(Effect::Open(vec![path.to_string_lossy().into_owned()]));
            }
            Bang::EditSkinFile(config, file) => {
                let library = self.ini.library().context("missing skin library")?;
                let variants = crate::config::variants(library, &config)
                    .with_context(|| format!("cannot open config {config}"))?;
                let path = crate::config::choose(&variants, Some(&file), None)?;
                work.effects
                    .commands
                    .push(Effect::Open(vec![path.to_string_lossy().into_owned()]));
            }
            Bang::SkinMenu => {
                work.effects
                    .commands
                    .push(Effect::SkinMenu(crate::effect::MenuKind::Skin));
            }
            Bang::SkinCustomMenu => {
                work.effects
                    .commands
                    .push(Effect::SkinMenu(crate::effect::MenuKind::Custom));
            }
        }

        Ok(())
    }

    fn command_measure(
        &mut self,
        name: &str,
        action: &str,
        work: &mut Work,
        clock: crate::measure::Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<bool> {
        use crate::measure::Outcome;
        match self.measures.command(
            name,
            action,
            crate::measure::CommandContext {
                ini: &self.ini,
                clock,
                text: measure,
                effects: &mut work.effects.commands,
            },
        )? {
            Outcome::Handled => {}
            Outcome::Unsupported => return Ok(false),
            Outcome::Publish(updates) => work.publish(self, &updates)?,
            Outcome::Script(commands) => work.script(name, commands)?,
            Outcome::Prompt => {
                work.batch(crate::editor::Batch::new(self, name.to_owned(), action)?)
            }
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
