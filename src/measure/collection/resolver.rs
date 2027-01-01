use super::{Measure, Measures, PluginHandle, Readings, Section, Source};
use crate::{
    ini::Ini,
    measure::{plugin::CustomFunctionResult, script},
    section::CustomResolver,
};
use anyhow::{Result, bail};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
};

impl Measures {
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
            ScriptAccess::new(self.permissions, text_measure),
            &self.entries,
        )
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
            return crate::measure::config_active::custom_function(current, function, args);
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
    pub(super) ini: &'a Ini,
    pub(super) values: &'a Readings,
    access: ScriptAccess<'a>,
    commands: RefCell<Vec<script::Command>>,
}

#[derive(Clone, Copy)]
pub(super) struct ScriptAccess<'a> {
    permissions: stellarmeter_policy::Permissions,
    text_measure: Option<&'a crate::meter::TextMeasure<'a>>,
}

impl<'a> ScriptAccess<'a> {
    pub(super) fn new(
        permissions: stellarmeter_policy::Permissions,
        text_measure: Option<&'a crate::meter::TextMeasure<'a>>,
    ) -> Self {
        Self {
            permissions,
            text_measure,
        }
    }
}

impl<'a> MeasureResolver<'a> {
    pub(super) fn new(
        plugins: &'a HashMap<String, PluginHandle>,
        ini: &'a Ini,
        values: &'a Readings,
        access: ScriptAccess<'a>,
        entries: &'a [(Section, Measure)],
    ) -> Self {
        Self::split(plugins, ini, values, access, entries, None, &[])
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
            access,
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
        if !self.access.permissions.allow_script {
            return Some("0".into());
        }
        let view = script::View {
            ini: self.ini,
            values: self.values,
            section,
            caller,
            custom: Some(self),
            allow_writes: self.access.permissions.allow_write,
            clock: None,
            counter: 0,
            measure: self.access.text_measure,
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
        if !self.access.permissions.allow_script {
            return Some("0".into());
        }
        let view = script::View {
            ini: self.ini,
            values: self.values,
            section,
            caller,
            custom: Some(self),
            allow_writes: self.access.permissions.allow_write,
            clock: None,
            counter: 0,
            measure: self.access.text_measure,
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
