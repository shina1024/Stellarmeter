use super::{Ini, Options};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Section {
    pub name: String,
    pub values: Options,
    includes: Vec<String>,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Section>> {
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
    let mut sections = Vec::new();
    let mut seen = HashSet::new();
    let mut duplicate = false;
    for (index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = header.trim().to_ascii_lowercase();
            duplicate = !seen.insert(name.clone());
            if !duplicate {
                sections.push(Section {
                    name,
                    values: Options::new(),
                    includes: Vec::new(),
                });
            }
            continue;
        }
        if duplicate {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            bail!("invalid INI line {}", index + 1)
        };
        let section = sections.last_mut().context("option before first section")?;
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(value);
        if key.starts_with("@include") {
            if !value.is_empty() {
                section.includes.push(value.to_owned());
            }
        } else {
            section.values.insert(key, value.to_owned());
        }
    }
    Ok(sections)
}

impl Ini {
    pub(super) fn read_file(&mut self, path: &Path, active: &mut Vec<PathBuf>) -> Result<()> {
        let canonical = path
            .canonicalize()
            .with_context(|| format!("loading {}", path.display()))?;
        ensure!(
            active.len() < 32 && !active.contains(&canonical),
            "recursive include: {}",
            path.display()
        );
        active.push(canonical);
        let dir = path.parent().context("missing include directory")?;
        let sections = parse(&fs::read(path)?).with_context(|| path.display().to_string())?;
        for section in sections {
            self.section_mut(&section.name).extend(section.values);
            for include in section.includes {
                let name = self.expand(&include, &section.name)?;
                self.read_file(&dir.join(name), active)
                    .with_context(|| format!("@Include in {}", path.display()))?;
            }
        }
        active.pop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_first_section_in_the_same_file_is_used() -> Result<()> {
        let ini = Ini::parse(b"[A]\nText=first\n[a]\nText=second\n[B]\nText=third")?;
        assert_eq!(ini.section("a")?["text"], "first");
        assert_eq!(ini.section("b")?["text"], "third");
        Ok(())
    }

    #[test]
    fn include_resolves_resources_and_keeps_order() -> Result<()> {
        let ini = Ini::load(&std::path::absolute("examples/Day.ini")?)?;
        let names: Vec<_> = ini.sections.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.starts_with(&["rainmeter", "variables", "base", "hours"]));
        let opts = ini.resolve("Percent")?;
        assert_eq!(opts["fontcolor"], "98E2C3");
        assert_eq!(opts["w"], "(304 - 2 * 18)");
        Ok(())
    }

    #[test]
    fn escape_and_cycle_handling_preserve_literal_references() -> Result<()> {
        let ini=Ini::parse(b"[Variables]\nX=#Y#\nY=#X#\n[Test]\nText=#*X*# #Unknown# #CURRENTSECTION#\n[Bad]\nText=#X#")?;
        assert_eq!(ini.resolve("Test")?["text"], "#X# #Unknown# Test");
        assert!(ini.resolve("Bad").is_err());
        Ok(())
    }
}
