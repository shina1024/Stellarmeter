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

#[derive(Default)]
pub struct Effects {
    pub redraw: bool,
    pub refresh: bool,
    pub close: bool,
    pub host: Vec<crate::bang::HostAction>,
    pub window: Vec<crate::bang::WindowAction>,
    pub timers: Vec<crate::timer::Request>,
    pub open: Vec<Vec<String>>,
    pub sounds: Vec<crate::desktop::sound::Command>,
    pub properties: Vec<String>,
    pub context_menus: Vec<String>,
    pub writes: Vec<crate::persist::Change>,
    pub keys: Vec<crate::desktop::keys::Key>,
    pub window_messages: Vec<crate::measure::window::SendRequest>,
    pub recycle: Vec<crate::recycle::RecycleCommand>,
    pub udisk: Vec<crate::measure::udisk::Command>,
    pub mouse_capture: Vec<crate::measure::MouseCaptureCommand>,
    pub editor: Option<Box<crate::editor::Prompt>>,
    pub context_menu: Option<crate::desktop::menu::Kind>,
    pub restart_timer: bool,
    pub force_visible: Option<crate::skin::VisibilityChange>,
    pub clipboard: Option<String>,
    pub wallpaper: Option<crate::desktop::wallpaper::Request>,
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
                if let Some(updates) = self.measures.audio_action(&name, action)? {
                    work.publish(self, &updates)?;
                } else {
                    anyhow::bail!("audio bang requires an Audio measure [{name}]");
                }
            }
            Bang::AudioGroup(group, action) => {
                let updates = self.measures.audio_group_action(&group, action)?;
                work.publish(self, &updates)?;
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
            Bang::Host(command) => work.effects.host.push(command),
            Bang::Window(action) => {
                if let crate::bang::WindowAction::Move(x, y) = action {
                    self.ini.set_window_position(x, y);
                }
                work.effects.window.push(action);
            }
            Bang::Write(change) => work.effects.writes.push(change),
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
                if !self.measures.nowplaying_bang_command(&name, &action)? {
                    crate::debug::push_log(
                        "Error",
                        "NowPlaying",
                        format!("NowPlaying: [{name}] not found"),
                    );
                }
            }
            Bang::NowPlayingGroup(group, action) => {
                self.measures.nowplaying_bang_group(&group, &action)?;
            }
            Bang::Mouse(name, action) => {
                if let Some(result) = self.measures.mouse_bang_command(&name, &action)? {
                    if let crate::measure::MouseCommandResult::Capture(command) = result {
                        work.effects.mouse_capture.push(command);
                    }
                } else {
                    crate::debug::push_log("Error", "Mouse", format!("Mouse: [{name}] not found"));
                }
            }
            Bang::MouseGroup(group, action) => {
                work.effects
                    .mouse_capture
                    .extend(self.measures.mouse_bang_group(&group, &action)?);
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
                                format!("!CommandMeasureGroup: [{name}] does not support {action}"),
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
                        format!("!CommandMeasureGroup: [{name}] does not support {action}"),
                    ),
                    Err(error) => {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                }
            }
            Bang::Open(args) => work.effects.open.push(args),
            Bang::Play(file, looped) => {
                if !file.is_empty() {
                    let file = crate::desktop::sound::resolve(&self.ini, &file)?;
                    work.effects
                        .sounds
                        .push(crate::desktop::sound::Command::Play { file, looped });
                }
            }
            Bang::PlayStop => work
                .effects
                .sounds
                .push(crate::desktop::sound::Command::Stop),
            Bang::SetClip(text) => work.effects.clipboard = Some(text),
            Bang::SetWallpaper(file, style) => {
                let file = crate::desktop::wallpaper::resolve(&self.ini, &file)?;
                work.effects.wallpaper = Some(crate::desktop::wallpaper::Request { file, style });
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
            Bang::SendKey(key) => work.effects.keys.push(key),
            Bang::EditSkin => {
                let file = self
                    .ini
                    .variable("currentfile")
                    .context("missing skin filename")?;
                let path =
                    crate::persist::destination(&self.ini, std::path::Path::new(file), true)?;
                work.effects
                    .open
                    .push(vec![path.to_string_lossy().into_owned()]);
            }
            Bang::EditSkinFile(config, file) => {
                let library = self.ini.library().context("missing skin library")?;
                let variants = crate::config::variants(library, &config)
                    .with_context(|| format!("cannot open config {config}"))?;
                let path = crate::config::choose(&variants, Some(&file), None)?;
                work.effects
                    .open
                    .push(vec![path.to_string_lossy().into_owned()]);
            }
            Bang::SkinMenu => {
                work.effects.context_menu = Some(crate::desktop::menu::Kind::Skin);
            }
            Bang::SkinCustomMenu => {
                work.effects.context_menu = Some(crate::desktop::menu::Kind::Custom);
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
        if self
            .measures
            .clipboard_command(name, action, &mut work.effects.clipboard)
        {
            return Ok(true);
        }
        if let Some(result) = self.measures.file_command(&self.ini, name, action)? {
            match result {
                crate::measure::FileCommand::Open(path) => work.effects.open.push(vec![path]),
                crate::measure::FileCommand::Properties(path) => work.effects.properties.push(path),
                crate::measure::FileCommand::ContextMenu(path) => {
                    work.effects.context_menus.push(path)
                }
                crate::measure::FileCommand::Changed(updates) => work.publish(self, &updates)?,
            }
            return Ok(true);
        }
        if let Some(result) = self.measures.mouse_command(name, action)? {
            if let crate::measure::MouseCommandResult::Capture(command) = result {
                work.effects.mouse_capture.push(command);
            }
            return Ok(true);
        }
        if self.measures.web_command(name, action)? {
            return Ok(true);
        }
        if self.measures.loop_command(name, action)? {
            return Ok(true);
        }
        if let Some(command) = self.measures.udisk_command(name, action)? {
            work.effects.udisk.push(command);
            return Ok(true);
        }
        if let Some(keys) = self.measures.media_key_command(name, action)? {
            work.effects.keys.extend(keys);
            return Ok(true);
        }
        if let Some(requests) = self.measures.window_message_command(name, action)? {
            work.effects.window_messages.extend(requests);
            return Ok(true);
        }
        if let Some(updates) = self.measures.audio_command(name, action)? {
            work.publish(self, &updates)?;
            return Ok(true);
        }
        if self.measures.nowplaying_command(name, action)? {
            return Ok(true);
        }
        if let Some(commands) = self.measures.plugin_command(&self.ini, name, action)? {
            work.script(name, commands)?;
            return Ok(true);
        }
        if let Some(updates) = self.measures.run_command(&self.ini, name, action)? {
            work.publish(self, &updates)?;
            return Ok(true);
        }
        if self.measures.is_input(name) {
            work.batch(crate::editor::Batch::new(self, name.to_owned(), action)?);
        } else if let Some(section) = self.measures.action_timer(name) {
            if let Some(request) = crate::timer::command(section, action) {
                work.effects.timers.push(request);
            }
        } else if let Some(commands) = self
            .measures
            .script_command(&self.ini, name, action, clock, measure)?
        {
            work.script(name, commands)?;
        } else if let Ok(section) = self.ini.section(name)
            && crate::measure::measure_type(section)? == "recyclemanager"
        {
            if let Some(command) = crate::recycle::RecycleCommand::parse(action) {
                work.effects.recycle.push(command);
            }
        } else {
            return Ok(false);
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
