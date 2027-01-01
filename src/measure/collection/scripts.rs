use super::{MeasureResolver, Measures, ScriptAccess, Source};
use crate::{
    ini::Ini,
    measure::{
        Clock,
        script::{Command, View},
    },
};
use anyhow::{Context, Result};

pub struct Initialized {
    pub next: usize,
    pub name: String,
    pub commands: Vec<Command>,
}

impl Measures {
    #[cfg(test)]
    pub fn allow_scripts(&mut self, allow: bool) {
        self.permissions.allow_script = allow;
    }

    pub(crate) fn warn_disabled_scripts(&self) {
        if !self.permissions.allow_script
            && self
                .entries
                .iter()
                .any(|(_, m)| matches!(m.source, Source::Script(_)))
        {
            eprintln!("Lua is off. Use --allow-script for a trusted skin.");
        }
    }

    pub fn validate_scripts(&self, ini: &Ini) -> Result<()> {
        for (section, measure) in &self.entries {
            if let Source::Script(script) = &measure.source {
                script
                    .validate(ini)
                    .with_context(|| format!("[{}]", section.name))?;
            }
        }
        Ok(())
    }

    pub fn initialize_scripts(
        &mut self,
        ini: &Ini,
        start: usize,
        clock: Clock,
        text_measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Option<Initialized>> {
        if !self.permissions.allow_script {
            return Ok(None);
        }
        let mut index = start;
        while index < self.entries.len() {
            let current = index;
            index += 1;
            let (before, rest) = self.entries.split_at_mut(current);
            let (entry, after) = rest.split_first_mut().unwrap();
            let (section, measure) = entry;
            let Source::Script(script) = &measure.source else {
                continue;
            };
            let mut commands = Vec::new();
            let resolver = MeasureResolver::split(
                &self.plugins,
                ini,
                &self.values,
                ScriptAccess {
                    scripts: self.permissions.allow_script,
                    allow_writes: self.permissions.allow_write,
                    text_measure,
                },
                &*before,
                None,
                &*after,
            );
            let view = View {
                ini,
                section: &section.name,
                caller: &section.name,
                values: &self.values,
                custom: Some(&resolver),
                allow_writes: self.permissions.allow_write,
                clock: Some(clock),
                counter: self.counter,
                measure: text_measure,
                scripts: Some(&resolver),
                depth: 0,
            };
            script
                .initialize(view, &section.options, &mut commands)
                .with_context(|| format!("[{}]", section.name))?;
            commands.extend(resolver.take_commands());
            if !commands.is_empty() {
                return Ok(Some(Initialized {
                    next: current + 1,
                    name: section.name.clone(),
                    commands,
                }));
            }
        }
        Ok(None)
    }

    pub fn script_command(
        &self,
        ini: &Ini,
        name: &str,
        raw: &str,
        clock: Clock,
        text_measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Option<Vec<Command>>> {
        let Some(index) = self.entries.iter().position(|(s, _)| s.name == name) else {
            return Ok(None);
        };
        let (section, measure) = &self.entries[index];
        let Source::Script(script) = &measure.source else {
            return Ok(None);
        };
        let (before, rest) = self.entries.split_at(index);
        let resolver = MeasureResolver::split(
            &self.plugins,
            ini,
            &self.values,
            ScriptAccess {
                scripts: self.permissions.allow_script,
                allow_writes: self.permissions.allow_write,
                text_measure,
            },
            before,
            Some((section.name.as_str(), measure)),
            &rest[1..],
        );
        let view = View {
            ini,
            section: &section.name,
            caller: &section.name,
            values: &self.values,
            custom: Some(&resolver),
            allow_writes: self.permissions.allow_write,
            clock: Some(clock),
            counter: self.counter,
            measure: text_measure,
            scripts: Some(&resolver),
            depth: 0,
        };
        let mut commands = script.command(view, raw)?;
        commands.extend(resolver.take_commands());
        Ok(Some(commands))
    }
}
