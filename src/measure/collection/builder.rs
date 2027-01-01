use super::{
    Measure, Measures, PluginHandle, Reading, Readings, Section, Source, resolver::PluginResolver,
};
use crate::{ini::Ini, section::CustomResolver};
use anyhow::{Context, Result, bail};
use std::collections::HashSet;
use stellarmeter_policy::Permissions;

impl Measure {
    pub(super) fn initialize_plugin(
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
    #[cfg(test)]
    pub fn parse(ini: &Ini) -> Result<Self> {
        let mut measures = Self::prepare(
            ini,
            Permissions {
                allow_plugins: true,
                ..Permissions::default()
            },
        );
        measures.read_entries(ini, false)?;
        Ok(measures)
    }

    pub(crate) fn prepare(ini: &Ini, permissions: Permissions) -> Self {
        let plugins = ini
            .sections
            .iter()
            .filter(|(_, opts)| {
                crate::measure::measure_type(opts).is_ok_and(|kind| kind == "configactive")
            })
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
            services: Default::default(),
            entries: Vec::new(),
            plugins,
            permissions,
            last_clip: None,
            background_updates: false,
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
                Measure::parse_for(&section.options, name, self.permissions.allow_plugins)
                    .with_context(|| format!("[{name}]"))?;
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
                && seen.insert(crate::measure::plugin_name(&section.options["plugin"]))
            {
                errors.push(format!("[{}] {message}", section.name));
            }
        }
        if !errors.is_empty() {
            bail!("{}", errors.join("; "));
        }
        Ok(())
    }
}
