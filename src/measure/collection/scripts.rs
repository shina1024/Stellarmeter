use super::{Measures, Source};
use crate::{
    ini::Ini,
    measure::script::{Command, View},
};
use anyhow::{Context, Result};

pub struct Initialized {
    pub next: usize,
    pub name: String,
    pub commands: Vec<Command>,
}

impl Measures {
    pub fn allow_scripts(&mut self, allow: bool) {
        self.scripts = allow;
        if !allow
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

    pub fn initialize_scripts(&mut self, ini: &Ini, start: usize) -> Result<Option<Initialized>> {
        if !self.scripts {
            return Ok(None);
        }
        for (index, (section, measure)) in self.entries.iter_mut().enumerate().skip(start) {
            let Source::Script(script) = &mut measure.source else {
                continue;
            };
            let mut commands = Vec::new();
            let view = View {
                ini,
                section,
                values: &self.values,
            };
            script
                .initialize(view, &mut commands)
                .with_context(|| format!("[{}]", section.name))?;
            if !commands.is_empty() {
                return Ok(Some(Initialized {
                    next: index + 1,
                    name: section.name.clone(),
                    commands,
                }));
            }
        }
        Ok(None)
    }

    pub fn script_command(&self, ini: &Ini, name: &str, raw: &str) -> Result<Option<Vec<Command>>> {
        let Some((section, measure)) = self.entries.iter().find(|(s, _)| s.name == name) else {
            return Ok(None);
        };
        let Source::Script(script) = &measure.source else {
            return Ok(None);
        };
        let view = View {
            ini,
            section,
            values: &self.values,
        };
        script.command(view, raw).map(Some)
    }
}
