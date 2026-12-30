mod audio;
mod clipboard;
mod dragdrop;
mod files;
pub use files::FileCommand;
mod ping;
mod run;
mod scripts;
mod web;
use super::Source;
use super::nowplaying::PlayerKind;
use super::plugin::{CustomFunctionResult, PluginHandle as NativePlugin};
use super::{Frame, Measure, Reading, Readings, script};
use crate::{
    ini::Ini,
    metrics::Sample,
    section::{CustomResolver, Section, Target},
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Local, Locale};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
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
pub(super) enum PluginHandle {
    Native(NativePlugin),
    WebNowPlaying(super::web_now_playing::Access),
    ConfigActive(crate::desktop::ActiveConfig),
}

pub struct Measures {
    entries: Vec<(Section, Measure)>,
    plugins: HashMap<String, PluginHandle>,
    scripts: bool,
    last_clip: Option<String>,
    pub background_files: bool,
    pub allow_writes: bool,
    pub allow_web: bool,
    pub allow_launch: bool,
    pub values: Readings,
    pub counter: u64,
}

impl Measure {
    fn initialize_plugin(
        &mut self,
        section: &str,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Option<PluginHandle> {
        let plugin = match &mut self.source {
            Source::WebNowPlaying(player) => {
                return Some(PluginHandle::WebNowPlaying(player.access.clone()));
            }
            Source::ConfigActive(_) => {
                return Some(PluginHandle::ConfigActive(
                    crate::desktop::ActiveConfig::current(ini),
                ));
            }
            Source::Plugin(plugin) => plugin,
            _ => return None,
        };
        if let Err(error) = plugin.initialize(ini, values, custom) {
            self.source = Source::unavailable_plugin(section, format!("{error:#}"));
            return None;
        }
        plugin.handle().map(PluginHandle::Native)
    }
}

impl Measures {
    pub fn parse(ini: &Ini) -> Result<Self> {
        let mut measures = Self::prepare(ini);
        measures.read_entries(ini, false)?;
        Ok(measures)
    }

    pub(crate) fn prepare(ini: &Ini) -> Self {
        let plugins = ini
            .sections
            .iter()
            .filter(|(_, opts)| super::measure_type(opts).is_ok_and(|kind| kind == "configactive"))
            .map(|(name, _)| {
                (
                    name.clone(),
                    PluginHandle::ConfigActive(crate::desktop::ActiveConfig::current(ini)),
                )
            })
            .collect();
        let values = ini
            .sections
            .iter()
            .filter(|(_, opts)| opts.contains_key("measure"))
            .map(|(name, _)| (name.clone(), Reading::default()))
            .collect();
        Self {
            entries: Vec::new(),
            plugins,
            scripts: false,
            last_clip: None,
            background_files: false,
            allow_writes: false,
            allow_web: false,
            allow_launch: false,
            values,
            counter: 0,
        }
    }

    pub(crate) fn read_entries(&mut self, ini: &Ini, defer_native: bool) -> Result<bool> {
        let scripts: HashSet<_> = ini
            .sections
            .iter()
            .filter(|(_, opts)| {
                opts.get("measure")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("script"))
            })
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect();
        for (name, _) in ini
            .sections
            .iter()
            .filter(|(_, opts)| opts.contains_key("measure"))
            .skip(self.entries.len())
        {
            let section = {
                let resolver = PluginResolver::new(&self.plugins, &scripts);
                Section::new_with_custom(ini, name, &self.values, Some(&resolver))
            }
            .with_context(|| format!("[{name}]"))?;
            let mut measure =
                Measure::parse_in(&section.options, name).with_context(|| format!("[{name}]"))?;
            if let Source::UDisk(disks) = &mut measure.source
                && let Some(parent) = disks.parent_name().map(str::to_owned)
            {
                let valid = self.entries.iter().any(|(section, previous)| {
                    section.name.eq_ignore_ascii_case(&parent)
                        && matches!(
                            &previous.source,
                            Source::UDisk(parent) if parent.is_parent()
                        )
                });
                disks.set_parent_valid(valid);
                if !valid {
                    crate::debug::push_log("Error", "", "UDisk.dll: Invalid DriveMeasure");
                }
            }
            if defer_native && matches!(measure.source, Source::Plugin(_)) {
                return Ok(false);
            }
            let handle = {
                let resolver = PluginResolver::new(&self.plugins, &scripts);
                measure.initialize_plugin(name, ini, &self.values, Some(&resolver))
            };
            if let Some(handle) = handle {
                self.plugins.insert(name.to_ascii_lowercase(), handle);
            }
            self.entries.push((section, measure));
        }
        self.resolve_nowplaying_parents();
        Ok(true)
    }

    pub fn validate_static_formulas(&self) -> Result<()> {
        for (section, measure) in &self.entries {
            if let Source::Calc(calc) = &measure.source
                && !section.enabled("dynamicvariables")
                && let Some(error) = calc.parse_error()
            {
                bail!("[{}] Formula: {error:#}", section.name);
            }
        }
        Ok(())
    }

    pub fn validate_plugins(&self) -> Result<()> {
        let mut seen = HashSet::new();
        let mut errors = Vec::new();
        for (section, measure) in &self.entries {
            if let Source::MissingPlugin(message) = &measure.source
                && seen.insert(super::plugin_name(&section.options["plugin"]))
            {
                errors.push(format!("[{}] {message}", section.name));
            }
        }
        if !errors.is_empty() {
            bail!("{}", errors.join("; "));
        }
        Ok(())
    }

    pub(crate) fn resolver<'a>(&'a self, ini: &'a Ini) -> MeasureResolver<'a> {
        self.resolver_measured(ini, None)
    }

    pub(crate) fn resolver_measured<'a>(
        &'a self,
        ini: &'a Ini,
        text_measure: Option<&'a crate::meter::TextMeasure<'a>>,
    ) -> MeasureResolver<'a> {
        MeasureResolver::new(
            &self.plugins,
            ini,
            &self.values,
            ScriptAccess {
                scripts: self.scripts,
                allow_writes: self.allow_writes,
                text_measure,
            },
            &self.entries,
        )
    }

    pub fn sections(&mut self) -> impl Iterator<Item = &mut Section> {
        self.entries.iter_mut().map(|(section, _)| section)
    }

    pub fn notify_skin_setting_change(&self, setting: u8, window: super::WindowSettings) {
        for plugin in self.plugins.values() {
            if let PluginHandle::Native(plugin) = plugin {
                plugin.handle_skin_setting_change(setting, window);
            }
        }
    }

    fn nowplaying_parents(&self) -> HashMap<String, PlayerKind> {
        self.entries
            .iter()
            .filter_map(|(section, measure)| {
                let Source::NowPlaying(nowplaying) = &measure.source else {
                    return None;
                };
                nowplaying
                    .direct_kind()
                    .map(|kind| (section.name.to_ascii_lowercase(), kind))
            })
            .collect()
    }

    fn resolve_nowplaying_parents(&mut self) {
        let parents = self.nowplaying_parents();
        for (_, measure) in &mut self.entries {
            if let Source::NowPlaying(nowplaying) = &mut measure.source {
                nowplaying.resolve_parent(&parents);
            }
        }
    }
}

pub(crate) struct PluginResolver<'a> {
    plugins: &'a HashMap<String, PluginHandle>,
    scripts: &'a HashSet<String>,
}

impl<'a> PluginResolver<'a> {
    pub(super) fn new(
        plugins: &'a HashMap<String, PluginHandle>,
        scripts: &'a HashSet<String>,
    ) -> Self {
        Self { plugins, scripts }
    }
}

impl CustomResolver for PluginResolver<'_> {
    fn custom_function(
        &self,
        _caller: &str,
        measure: &str,
        function: &str,
        args: &[String],
    ) -> Option<String> {
        custom_plugin_function(self.plugins, measure, function, args)
    }

    fn inline_lua(
        &self,
        _caller: &str,
        measure: &str,
        _function: &str,
        _raw_args: &str,
    ) -> Option<String> {
        self.scripts.contains(measure).then(|| "0".into())
    }

    fn inline_lua_variable(&self, _caller: &str, measure: &str, _name: &str) -> Option<String> {
        self.scripts.contains(measure).then(|| "0".into())
    }
}

fn custom_plugin_function(
    plugins: &HashMap<String, PluginHandle>,
    measure: &str,
    function: &str,
    args: &[String],
) -> Option<String> {
    let handle = match plugins.get(measure)? {
        PluginHandle::Native(handle) => handle,
        PluginHandle::WebNowPlaying(access) => return access.custom_function(function, args),
        PluginHandle::ConfigActive(current) => {
            return super::config_active::custom_function(current, function, args);
        }
    };
    match handle.custom_function(function, args) {
        CustomFunctionResult::Value(value) => Some(value),
        CustomFunctionResult::Missing => {
            crate::debug::push_log(
                "Error",
                handle.section_name(),
                format!("Cannot find function: {function}"),
            );
            None
        }
        CustomFunctionResult::Invalid => {
            crate::debug::push_log(
                "Error",
                handle.section_name(),
                format!("Invalid return type in function: {function}"),
            );
            None
        }
    }
}

pub(crate) struct MeasureResolver<'a> {
    plugins: &'a HashMap<String, PluginHandle>,
    before: &'a [(Section, Measure)],
    current: Option<(&'a str, &'a Measure)>,
    after: &'a [(Section, Measure)],
    ini: &'a Ini,
    values: &'a Readings,
    scripts: bool,
    allow_writes: bool,
    text_measure: Option<&'a crate::meter::TextMeasure<'a>>,
    commands: RefCell<Vec<script::Command>>,
}

#[derive(Clone, Copy)]
pub(super) struct ScriptAccess<'a> {
    pub scripts: bool,
    pub allow_writes: bool,
    pub text_measure: Option<&'a crate::meter::TextMeasure<'a>>,
}

impl<'a> MeasureResolver<'a> {
    pub(super) fn new(
        plugins: &'a HashMap<String, PluginHandle>,
        ini: &'a Ini,
        values: &'a Readings,
        access: ScriptAccess<'a>,
        entries: &'a [(Section, Measure)],
    ) -> Self {
        Self {
            plugins,
            before: entries,
            current: None,
            after: &[],
            ini,
            values,
            scripts: access.scripts,
            allow_writes: access.allow_writes,
            text_measure: access.text_measure,
            commands: RefCell::new(Vec::new()),
        }
    }

    pub(super) fn split(
        plugins: &'a HashMap<String, PluginHandle>,
        ini: &'a Ini,
        values: &'a Readings,
        access: ScriptAccess<'a>,
        before: &'a [(Section, Measure)],
        current: Option<(&'a str, &'a Measure)>,
        after: &'a [(Section, Measure)],
    ) -> Self {
        Self {
            plugins,
            before,
            current,
            after,
            ini,
            values,
            scripts: access.scripts,
            allow_writes: access.allow_writes,
            text_measure: access.text_measure,
            commands: RefCell::new(Vec::new()),
        }
    }

    pub(crate) fn take_commands(&self) -> Vec<script::Command> {
        std::mem::take(&mut self.commands.borrow_mut())
    }

    fn script(&self, name: &str) -> Option<(&str, &script::Script)> {
        find_script(self.before, name)
            .or_else(|| {
                self.current.and_then(|(section, measure)| {
                    if !section.eq_ignore_ascii_case(name) {
                        return None;
                    }
                    let Source::Script(script) = &measure.source else {
                        return None;
                    };
                    Some((section, script.as_ref()))
                })
            })
            .or_else(|| find_script(self.after, name))
    }

    fn report_error(&self, section: &str, error: anyhow::Error) {
        let message = format!("{error:#}");
        crate::debug::push_log("Error", section.to_owned(), message.clone());
        eprintln!("[{section}] {message}");
    }
}

fn find_script<'a>(
    entries: &'a [(Section, Measure)],
    name: &str,
) -> Option<(&'a str, &'a script::Script)> {
    entries.iter().find_map(|(section, measure)| {
        if !section.name.eq_ignore_ascii_case(name) {
            return None;
        }
        let Source::Script(script) = &measure.source else {
            return None;
        };
        Some((section.name.as_str(), script.as_ref()))
    })
}

impl script::ScriptRunner for MeasureResolver<'_> {
    fn command_measure(
        &self,
        target: &str,
        action: &str,
        view: script::View<'_>,
        state: &script::Bindings<'_>,
        sink: &script::CommandSink<'_>,
    ) -> Result<bool> {
        if view.depth >= 16 {
            bail!("nested !CommandMeasure limit exceeded");
        }
        let Some((section, script)) = self.script(target) else {
            return Ok(false);
        };
        if !script.initialized() {
            return Ok(false);
        }
        let nested = script::View {
            ini: view.ini,
            values: view.values,
            section,
            caller: section,
            custom: view.custom,
            allow_writes: view.allow_writes,
            clock: view.clock,
            counter: view.counter,
            measure: view.measure,
            scripts: view.scripts,
            depth: view.depth.saturating_add(1),
        };
        script.command_shared(nested, action, state, sink)?;
        Ok(true)
    }
}

impl CustomResolver for MeasureResolver<'_> {
    fn custom_function(
        &self,
        _caller: &str,
        measure: &str,
        function: &str,
        args: &[String],
    ) -> Option<String> {
        custom_plugin_function(self.plugins, measure, function, args)
    }

    fn inline_lua(
        &self,
        caller: &str,
        measure: &str,
        function: &str,
        raw_args: &str,
    ) -> Option<String> {
        let (section, script) = self.script(measure)?;
        if !self.scripts {
            return Some("0".into());
        }
        let view = script::View {
            ini: self.ini,
            values: self.values,
            section,
            caller,
            custom: Some(self),
            allow_writes: self.allow_writes,
            clock: None,
            counter: 0,
            measure: self.text_measure,
            scripts: Some(self),
            depth: 0,
        };
        let mut commands = Vec::new();
        match script.inline_function(view, function, raw_args, &mut commands) {
            Ok(value) => {
                self.commands.borrow_mut().extend(commands);
                Some(value)
            }
            Err(error) => {
                self.report_error(section, error);
                None
            }
        }
    }

    fn inline_lua_variable(&self, caller: &str, measure: &str, name: &str) -> Option<String> {
        let (section, script) = self.script(measure)?;
        if !self.scripts {
            return Some("0".into());
        }
        let view = script::View {
            ini: self.ini,
            values: self.values,
            section,
            caller,
            custom: Some(self),
            allow_writes: self.allow_writes,
            clock: None,
            counter: 0,
            measure: self.text_measure,
            scripts: Some(self),
            depth: 0,
        };
        let mut commands = Vec::new();
        match script.inline_variable(view, name, &mut commands) {
            Ok(value) => {
                self.commands.borrow_mut().extend(commands);
                Some(value)
            }
            Err(error) => {
                self.report_error(section, error);
                None
            }
        }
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
    #[cfg(test)]
    pub fn update(
        &mut self,
        ini: &Ini,
        clock: Clock,
        target: Option<Target>,
    ) -> Result<Option<Interrupted>> {
        self.update_measured(ini, clock, target, None)
    }

    pub fn update_measured(
        &mut self,
        ini: &Ini,
        clock: Clock,
        target: Option<Target>,
        text_measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<Option<Interrupted>> {
        if target.is_none() {
            self.counter += 1;
        }
        self.resume_measured(
            ini,
            Pass {
                index: 0,
                sample: Sample::default(),
                clock,
                target,
            },
            text_measure,
        )
    }

    pub fn resume_measured(
        &mut self,
        ini: &Ini,
        mut pass: Pass,
        text_measure: Option<&crate::meter::TextMeasure<'_>>,
    ) -> Result<Option<Interrupted>> {
        self.resolve_nowplaying_parents();
        let mut parents = self.nowplaying_parents();
        let mut frame = Frame {
            displays: &ini.displays,
            ini,
            now: pass.clock.now,
            locale: pass.clock.locale,
            counter: self.counter,
            sample: pass.sample,
            allow_writes: self.allow_writes,
            allow_web: self.allow_web,
            allow_launch: self.allow_launch,
        };
        while pass.index < self.entries.len() {
            let index = pass.index;
            pass.index += 1;
            let section_name = self.entries[index].0.name.clone();
            let (before, rest) = self.entries.split_at_mut(index);
            let (entry, after) = rest.split_first_mut().unwrap();
            let (section, measure) = entry;
            let forced = match pass.target.as_ref() {
                Some(target) => {
                    if !section.matches(target) {
                        continue;
                    }
                    section.force_ready();
                    true
                }
                None => false,
            };
            if !forced && !section.ready() {
                if !section.enabled("paused") && !section.enabled("disabled") {
                    section.due(None);
                }
                continue;
            }
            let mut commands = Vec::new();
            let (updated, dynamic) = {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    ScriptAccess {
                        scripts: self.scripts,
                        allow_writes: self.allow_writes,
                        text_measure,
                    },
                    &*before,
                    Some((section_name.as_str(), &*measure)),
                    &*after,
                );
                let dynamic = if matches!(
                    &measure.source,
                    Source::Chameleon(chameleon) if chameleon.is_parent()
                ) && !section.dirty
                    && !section.enabled("dynamicvariables")
                {
                    Some(crate::section::resolve_with_custom(
                        ini,
                        &section_name,
                        &self.values,
                        Some(&resolver),
                    )?)
                } else {
                    None
                };
                let updated = section.update(ini, &self.values, Some(&resolver), |options| {
                    Measure::parse_in(options, &section_name)
                })?;
                commands.extend(resolver.take_commands());
                (updated, dynamic)
            };
            if let Some(mut new) = updated {
                new.events.inherit(&measure.events);
                new.average.inherit(&mut measure.average);
                match (&mut new.source, &mut measure.source) {
                    (Source::Input(next), Source::Input(previous))
                    | (Source::Clipboard(next), Source::Clipboard(previous)) => {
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
                    (Source::WebNowPlaying(next), Source::WebNowPlaying(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::Gpmdp(next), Source::Gpmdp(previous)) => next.inherit(previous),
                    (Source::Ping(next), Source::Ping(previous)) => next.inherit(previous),
                    (Source::PerfMon(next), Source::PerfMon(previous)) => next.inherit(previous),
                    (Source::NowPlaying(next), Source::NowPlaying(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::Plugin(next), Source::Plugin(previous)) => {
                        let resolver = MeasureResolver::split(
                            &self.plugins,
                            ini,
                            &self.values,
                            ScriptAccess {
                                scripts: self.scripts,
                                allow_writes: self.allow_writes,
                                text_measure,
                            },
                            &*before,
                            None,
                            &*after,
                        );
                        next.inherit(previous, ini, &self.values, Some(&resolver));
                        commands.extend(resolver.take_commands());
                    }
                    (Source::WifiStatus(next), Source::WifiStatus(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::UDisk(next), Source::UDisk(previous)) => next.inherit(previous),
                    (Source::RunCommand(next), Source::RunCommand(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::Mouse(next), Source::Mouse(previous)) => next.inherit(previous),
                    (Source::HotKey(next), Source::HotKey(previous)) => next.inherit(previous),
                    (Source::CursorColor(next), Source::CursorColor(previous)) => {
                        next.inherit(previous)
                    }
                    (Source::DragDrop(next), Source::DragDrop(previous)) => next.inherit(previous),
                    _ => {}
                }
                let key = section_name.to_ascii_lowercase();
                if let Source::NowPlaying(next) = &mut new.source {
                    if let Some(kind) = next.direct_kind() {
                        parents.insert(key.clone(), kind);
                    } else {
                        parents.remove(&key);
                    }
                    next.resolve_parent(&parents);
                } else {
                    parents.remove(&key);
                }
                *measure = new;
                let handle = {
                    let resolver = MeasureResolver::split(
                        &self.plugins,
                        ini,
                        &self.values,
                        ScriptAccess {
                            scripts: self.scripts,
                            allow_writes: self.allow_writes,
                            text_measure,
                        },
                        &*before,
                        None,
                        &*after,
                    );
                    measure.initialize_plugin(&section_name, ini, &self.values, Some(&resolver))
                };
                if let Some(handle) = handle {
                    self.plugins.insert(key, handle);
                } else {
                    self.plugins.remove(&key);
                }
            }
            if let Some(options) = dynamic {
                measure.update_dynamic_options(&options);
            }
            let paused = section.enabled("paused");
            let disabled = section.enabled("disabled");
            if disabled && let Source::AudioLevel(level) = &mut measure.source {
                level.disable();
            }
            if self.scripts
                && let Source::Script(script) = &measure.source
            {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    ScriptAccess {
                        scripts: self.scripts,
                        allow_writes: self.allow_writes,
                        text_measure,
                    },
                    &*before,
                    Some((section_name.as_str(), &*measure)),
                    &*after,
                );
                let view = script::View {
                    ini,
                    section: &section.name,
                    caller: &section.name,
                    values: &self.values,
                    custom: Some(&resolver),
                    allow_writes: self.allow_writes,
                    clock: Some(pass.clock),
                    counter: self.counter,
                    measure: text_measure,
                    scripts: Some(&resolver),
                    depth: 0,
                };
                script.initialize(view, &section.options, &mut commands)?;
                if !paused && !disabled {
                    script.update(view, &mut commands)?;
                }
                commands.extend(resolver.take_commands());
            }
            if paused || disabled {
                if disabled
                    && !paused
                    && let Some(reading) = self.values.get_mut(&section.name)
                {
                    reading.value = 0.;
                    reading.fraction = if reading.max > reading.min {
                        ((reading.value - reading.min) / (reading.max - reading.min)).clamp(0., 1.)
                    } else {
                        0.
                    };
                }
                if disabled && !paused {
                    measure.events.reset_state();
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
            if forced {
                section.due(pass.target.as_ref());
            } else {
                section.due(None);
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
                Source::CursorColor(color) => {
                    color.sample(ini, self.allow_writes, false);
                    false
                }
                Source::DragDrop(dragdrop) => dragdrop.take_pending_change(),
                _ => false,
            };
            let next = {
                let resolver = MeasureResolver::split(
                    &self.plugins,
                    ini,
                    &self.values,
                    ScriptAccess {
                        scripts: self.scripts,
                        allow_writes: self.allow_writes,
                        text_measure,
                    },
                    &*before,
                    None,
                    &*after,
                );
                let next = measure
                    .read(&mut frame, &self.values, Some(&resolver))
                    .with_context(|| format!("[{}]", section.name))?;
                commands.extend(resolver.take_commands());
                next
            };
            if let Source::Plugin(plugin) = &measure.source {
                commands.extend(plugin.take_commands().into_iter().map(script::Command::Raw));
            }
            let current = self
                .values
                .get_mut(&section.name)
                .context("missing measure state")?;
            let changed =
                current.value != next.value || current.text != next.text || pending_change;
            *current = next;
            let mut actions = measure
                .events
                .evaluate(section, &self.values, changed, ini)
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
    ) -> Result<Option<Vec<super::udisk::Command>>> {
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
    ) -> Result<Option<Vec<crate::desktop::keys::Key>>> {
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
        let keys: Vec<_> = crate::desktop::keys::Key::command(action)
            .into_iter()
            .collect();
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
    ) -> Result<Option<Vec<crate::measure::window::SendRequest>>> {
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

    pub fn nowplaying_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let allow_launch = self.allow_launch;
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        if let Source::Gpmdp(player) = &mut measure.source {
            player.command(action, self.allow_web)?;
            return Ok(true);
        }
        if let Source::WebNowPlaying(player) = &mut measure.source {
            player.command(action, self.allow_web)?;
            return Ok(true);
        }
        if let Source::Itunes(itunes) = &mut measure.source {
            itunes.command(action)?;
            return Ok(true);
        }
        let Source::NowPlaying(nowplaying) = &mut measure.source else {
            return Ok(false);
        };
        nowplaying.command(action, allow_launch)?;
        Ok(true)
    }

    pub fn nowplaying_bang_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let allow_launch = self.allow_launch;
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        let Source::NowPlaying(nowplaying) = &mut measure.source else {
            crate::debug::push_log(
                "Error",
                name.to_owned(),
                format!("Invalid bang for [{name}]"),
            );
            return Ok(true);
        };
        nowplaying.bang_command(action, allow_launch)?;
        Ok(true)
    }

    pub fn nowplaying_bang_group(&mut self, group: &str, action: &str) -> Result<()> {
        let target = crate::section::Target::Group(group.to_owned());
        let names: Vec<_> = self
            .entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target) && matches!(measure.source, Source::NowPlaying(_))
            })
            .map(|(section, _)| section.name.clone())
            .collect();
        for name in names {
            self.nowplaying_bang_command(&name, action)?;
        }
        Ok(())
    }

    pub fn measure_bang_group_names(
        &self,
        group: &str,
        kind: super::MeasureBangKind,
    ) -> Vec<String> {
        let target = crate::section::Target::Group(group.to_owned());
        self.entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target)
                    && match kind {
                        super::MeasureBangKind::ActionTimer => {
                            matches!(measure.source, Source::ActionTimer)
                        }
                        super::MeasureBangKind::Loop => matches!(measure.source, Source::Loop(_)),
                        super::MeasureBangKind::WebParser => {
                            matches!(measure.source, Source::Web(_))
                        }
                        super::MeasureBangKind::RunCommand => {
                            matches!(measure.source, Source::RunCommand(_))
                        }
                        super::MeasureBangKind::RecycleManager => matches!(
                            measure.source,
                            Source::Storage(
                                super::storage::Storage::Count | super::storage::Storage::Size
                            )
                        ),
                        super::MeasureBangKind::WindowMessage => {
                            matches!(measure.source, Source::WindowMessage(_))
                        }
                    }
            })
            .map(|(section, _)| section.name.clone())
            .collect()
    }

    pub(crate) fn window_blur(&self) -> super::Blur {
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
                color.sample(ini, self.allow_writes, true);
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
                ScriptAccess {
                    scripts: self.scripts,
                    allow_writes: self.allow_writes,
                    text_measure: None,
                },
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

    pub fn has_hotkeys(&self) -> bool {
        self.entries.iter().any(|(section, measure)| {
            matches!(measure.source, Source::HotKey(_))
                && (section.options.contains_key("keydownaction")
                    || section.options.contains_key("keyupaction"))
        })
    }

    pub fn hotkey_actions(&mut self, now: Instant) -> Vec<(String, String)> {
        self.entries
            .iter_mut()
            .filter_map(|(section, measure)| {
                let Source::HotKey(hotkey) = &mut measure.source else {
                    return None;
                };
                let enabled = !section.enabled("disabled") && !section.enabled("paused");
                let key = hotkey.poll(enabled, now)?;
                let action = section.options.get(key).filter(|s| !s.is_empty())?;
                Some((section.name.clone(), action.clone()))
            })
            .collect()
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
        Ok(Some(mouse.command(&section.name, action)?))
    }

    pub fn mouse_bang_command(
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
            crate::debug::push_log(
                "Error",
                name.to_owned(),
                format!("Invalid bang for [{name}]"),
            );
            return Ok(Some(crate::measure::MouseCommandResult::Handled));
        };
        if action.eq_ignore_ascii_case("StartCapture")
            && (section.enabled("paused") || section.enabled("disabled"))
        {
            return Ok(Some(crate::measure::MouseCommandResult::Handled));
        }
        Ok(Some(mouse.bang_command(&section.name, action)?))
    }

    pub fn mouse_bang_group(
        &mut self,
        group: &str,
        action: &str,
    ) -> Result<Vec<crate::measure::MouseCaptureCommand>> {
        let target = crate::section::Target::Group(group.to_owned());
        let names: Vec<_> = self
            .entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target) && matches!(measure.source, Source::Mouse(_))
            })
            .map(|(section, _)| section.name.clone())
            .collect();
        let mut commands = Vec::new();
        for name in names {
            if let Some(crate::measure::MouseCommandResult::Capture(command)) =
                self.mouse_bang_command(&name, action)?
            {
                commands.push(command);
            }
        }
        Ok(commands)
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
        pressed: &[&str],
        now: Instant,
    ) -> Vec<crate::measure::MouseEvent> {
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
            if let Some(action) = section
                .options
                .get("mousemoveaction")
                .filter(|value| !value.is_empty())
            {
                events.push(crate::measure::MouseEvent {
                    name: section.name.clone(),
                    action: action.clone(),
                    relative_to_skin: mouse.relative_to_skin,
                });
            }
            for button in ["left", "middle", "right", "x1", "x2"] {
                if !pressed.contains(&button) {
                    continue;
                }
                let key = format!("{button}mousedragaction");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nowplaying_children_resolve_parent_player_kind() -> Result<()> {
        let ini = Ini::parse(
            b"[Parent]\nMeasure=NowPlaying\nPlayerName=Winamp\nPlayerType=Title\n\
              [Child]\nMeasure=NowPlaying\nPlayerName=[Parent]\nPlayerType=Artist\n",
        )?;
        let measures = Measures::parse(&ini)?;
        let (_, measure) = measures
            .entries
            .iter()
            .find(|(section, _)| section.name.eq_ignore_ascii_case("Child"))
            .unwrap();
        let Source::NowPlaying(child) = &measure.source else {
            panic!("expected NowPlaying child");
        };
        assert_eq!(child.effective_kind(), Some(PlayerKind::Winamp));
        Ok(())
    }

    #[test]
    fn measure_bang_groups_filter_to_the_registered_measure_type() -> Result<()> {
        let ini = Ini::parse(
            br#"[Timer]
Measure=ActionTimer
Group=Targets
[Counter]
Measure=Loop
Group=Targets
[Feed]
Measure=WebParser
URL=http://example.com
Group=Targets
[Runner]
Measure=RunCommand
Group=Targets
[Bin]
Measure=RecycleManager
Group=Targets
[Window]
Measure=WindowMessage
Group=Targets
[Other]
Measure=Calc
Formula=1
Group=Targets
"#,
        )?;
        let measures = Measures::parse(&ini)?;
        for (kind, expected) in [
            (crate::measure::MeasureBangKind::ActionTimer, "Timer"),
            (crate::measure::MeasureBangKind::Loop, "Counter"),
            (crate::measure::MeasureBangKind::WebParser, "Feed"),
            (crate::measure::MeasureBangKind::RunCommand, "Runner"),
            (crate::measure::MeasureBangKind::RecycleManager, "Bin"),
            (crate::measure::MeasureBangKind::WindowMessage, "Window"),
        ] {
            let names = measures.measure_bang_group_names("Targets", kind);
            assert_eq!(names.len(), 1, "{kind:?}");
            assert!(
                names[0].eq_ignore_ascii_case(expected),
                "{kind:?}: {names:?}"
            );
        }
        Ok(())
    }
}
