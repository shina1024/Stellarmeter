use super::{Ini, Options};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Section {
    pub name: String,
    pub spelling: String,
    pub values: Options,
    includes: Vec<String>,
}

fn legacy(bytes: &[u8], page: u32) -> Result<String> {
    use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    ensure!(
        i32::try_from(bytes.len()).is_ok(),
        "INI exceeds Windows decoder limit"
    );
    let mut output = vec![0u16; bytes.len()];
    // SAFETY: both slices remain live for the call and fit the signed Win32 lengths.
    let count =
        unsafe { MultiByteToWideChar(page, MB_ERR_INVALID_CHARS, bytes, Some(&mut output)) };
    ensure!(count > 0, "invalid ANSI text for Windows code page {page}");
    Ok(String::from_utf16(&output[..count as usize])?)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<String> {
    if let Some(data) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (pairs, remainder) = data.as_chunks::<2>();
        ensure!(remainder.is_empty(), "truncated UTF-16 input");
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        Ok(String::from_utf16(&units)?)
    } else if let Some(utf8) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        Ok(std::str::from_utf8(utf8)?.to_owned())
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        Ok(text.to_owned())
    } else {
        legacy(bytes, windows::Win32::Globalization::CP_ACP)
    }
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Section>> {
    let source = decode(bytes)?;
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
                    spelling: header.trim().into(),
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
        let value = if key == "substitute" {
            value
        } else {
            value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(value)
        };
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
            self.spellings
                .entry(section.name.clone())
                .or_insert(section.spelling);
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
        let ini = Ini::load(&std::path::absolute("examples/Day.ini")?, None)?;
        let names: Vec<_> = ini.sections.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.starts_with(&["rainmeter", "variables", "base", "hours"]));
        let opts = ini.resolve("Percent")?;
        assert_eq!(opts["fontcolor"], "98E2C3");
        assert_eq!(opts["w"], "(304 - 2 * 18)");
        assert!(
            ini.variable("programpath")
                .is_some_and(|path| path.ends_with('\\'))
        );
        assert!(
            ini.variable("pluginspath")
                .is_some_and(|path| path.ends_with("Plugins\\"))
        );
        assert!(
            ini.variable("programdrive")
                .is_some_and(|path| !path.is_empty())
        );
        assert!(
            ini.variable("configeditor")
                .is_some_and(|path| !path.is_empty())
        );
        Ok(())
    }

    #[test]
    fn inherit_merges_parents_in_order_and_does_not_inherit_identity() -> Result<()> {
        let ini = Ini::parse(
            b"[First]\nMeter=Image\nText=parent\nFontColor=FF0000\nFontFace=First\n\
              [Second]\nFontColor=00FF00\nStringStyle=Italic\n\
              [Child]\nMeter=String\nMeterStyle=First\n@Inherit=First|Second\nText=child\n\
              [Fallback]\nMeter=String\n@Inherit=\nMeterStyle=First\n\
              [Grand]\nFontSize=20\n[Parent]\n@Inherit=Grand\nFontFace=Parent\n\
              [Measure]\nMeasure=Calc\n@Inherit=First|Parent\nFormula=2+2\n\
              [MeasureLegacy]\nMeasure=Calc\nMeterStyle=First\nFormula=3+3\n",
        )?;
        let child = ini.resolve("Child")?;
        assert_eq!(child["text"], "child");
        assert_eq!(child["fontcolor"], "00FF00");
        assert_eq!(child["fontface"], "First");
        assert_eq!(child["stringstyle"], "Italic");
        assert_eq!(child["meter"], "String");
        let fallback = ini.resolve("Fallback")?;
        assert_eq!(fallback["fontcolor"], "FF0000");
        assert_eq!(fallback["fontface"], "First");
        let measure = ini.resolve("Measure")?;
        assert_eq!(measure["formula"], "2+2");
        assert_eq!(measure["fontface"], "Parent");
        assert_eq!(measure["measure"], "Calc");
        assert!(!measure.contains_key("fontsize"));
        let legacy = ini.resolve("MeasureLegacy")?;
        assert_eq!(legacy["formula"], "3+3");
        assert!(!legacy.contains_key("fontcolor"));
        Ok(())
    }

    #[test]
    fn currentsection_in_inherited_options_uses_the_child_name() -> Result<()> {
        let ini = Ini::parse(b"[Parent]\nText=#CURRENTSECTION#\n[Child]\n@Inherit=Parent\n")?;
        assert_eq!(ini.resolve("Child")?["text"], "Child");
        Ok(())
    }

    #[test]
    fn config_editor_variable_expands_to_a_command() -> Result<()> {
        let ini = Ini::parse(b"[Child]\nText=#CONFIGEDITOR#\n")?;
        assert!(!ini.resolve("Child")?["text"].trim().is_empty());
        Ok(())
    }

    #[test]
    fn program_drive_extracts_disk_and_unc_roots() {
        use crate::ini::program_drive;
        use std::path::Path;
        assert_eq!(
            program_drive(Path::new(r"C:\Program Files\App")),
            Some("C:".into())
        );
        assert_eq!(
            program_drive(Path::new(r"\\server\share\App")),
            Some(r"\\server\share\".into())
        );
        assert_eq!(program_drive(Path::new(r"relative\path")), None);
    }

    #[test]
    fn escape_and_cycle_handling_preserve_literal_references() -> Result<()> {
        let ini=Ini::parse(b"[Variables]\nX=#Y#\nY=#X#\n[Test]\nText=#*X*# #Unknown# #CURRENTSECTION#\n[Bad]\nText=#X#")?;
        assert_eq!(ini.resolve("Test")?["text"], "#X# #Unknown# Test");
        assert!(ini.resolve("Bad").is_err());
        Ok(())
    }

    #[test]
    fn legacy_western_and_japanese_skin_text_decodes() -> Result<()> {
        let western = legacy(b"[Label]\nText=\xbb Help", 1252)?;
        let western = Ini::parse(western.as_bytes())?;
        assert_eq!(western.section("label")?["text"], "» Help");
        let japanese = legacy(b"[Label]\nText=\x93\xfa\x96\x7b\x8c\xea", 932)?;
        let japanese = Ini::parse(japanese.as_bytes())?;
        assert_eq!(japanese.section("label")?["text"], "日本語");
        assert_eq!(legacy(b"\xbb Help", 932)?, "ｻ Help");
        Ok(())
    }
}
