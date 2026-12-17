use anyhow::{Context, Result, bail, ensure};
use std::collections::HashMap;

pub type Options = HashMap<String, String>;

#[derive(Default)]
pub struct Ini {
    pub sections: Vec<(String, Options)>,
}

impl Ini {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let source = if let Some(data) = bytes.strip_prefix(&[0xff, 0xfe]) {
            let (pairs, remainder) = data.as_chunks::<2>();
            ensure!(remainder.is_empty(), "truncated UTF-16 input");
            let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
            String::from_utf16(&units)?
        } else {
            std::str::from_utf8(bytes)?
                .trim_start_matches('\u{feff}')
                .to_owned()
        };
        let mut ini = Self::default();
        let mut current = None;
        for (index, line) in source.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let name = name.trim().to_ascii_lowercase();
                if !ini.sections.iter().any(|(n, _)| *n == name) {
                    ini.sections.push((name.clone(), Options::new()));
                }
                current = ini
                    .sections
                    .iter_mut()
                    .find(|(n, _)| *n == name)
                    .map(|(_, s)| s);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                bail!("invalid INI line {}", index + 1)
            };
            let section = current
                .as_deref_mut()
                .context("option before first section")?;
            section.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
        Ok(ini)
    }

    pub fn section(&self, name: &str) -> Result<&Options> {
        self.sections
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, s)| s)
            .with_context(|| format!("missing section [{name}]"))
    }

    pub fn resolve(&self, options: &Options) -> Result<Options> {
        let mut merged = Options::new();
        if let Some(names) = options.get("meterstyle") {
            for name in names.split('|') {
                merged.extend(self.section(name.trim())?.clone());
            }
        }
        merged.extend(options.clone());
        for value in merged.values_mut() {
            let mut rest = value.as_str();
            let mut output = String::new();
            while let Some((before, tail)) = rest.split_once('#') {
                let Some((name, after)) = tail.split_once('#') else {
                    break;
                };
                output.push_str(before);
                let variable = self
                    .section("variables")?
                    .get(&name.to_ascii_lowercase())
                    .with_context(|| format!("unknown variable #{name}#"))?;
                output.push_str(variable);
                rest = after;
            }
            output.push_str(rest);
            *value = output;
        }
        Ok(merged)
    }
}
