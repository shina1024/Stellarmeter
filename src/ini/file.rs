use super::{Ini, Options};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) struct Section {
    pub name: String,
    pub spelling: String,
    entries: Vec<(String, String)>,
}

impl Section {
    pub fn into_options(self) -> (String, Options) {
        let values = self
            .entries
            .into_iter()
            .filter(|(key, _)| !key.starts_with("@include"))
            .collect();
        (self.name, values)
    }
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

pub(crate) fn utf16_le(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xfe])
        || (!bytes.starts_with(&[0xef, 0xbb, 0xbf])
            && bytes
                .as_chunks::<2>()
                .0
                .iter()
                .take(256)
                .any(|unit| matches!(unit, [b'[' | b']' | b'=' | b'\n' | b'\r' | b'\t', 0])))
}

pub(crate) fn decode(bytes: &[u8]) -> Result<String> {
    ensure!(
        !bytes.starts_with(&[0xfe, 0xff]),
        "unsupported UTF-16BE input"
    );
    if utf16_le(bytes) {
        let data = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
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

pub(crate) fn trim(value: &str) -> &str {
    value.trim_matches(|c| c <= ' ')
}

pub(crate) fn header(line: &str) -> Option<&str> {
    let rest = trim(line).strip_prefix('[')?;
    Some(trim(rest.split_once(']').map_or(rest, |(name, _)| name)))
}

pub(super) fn parse(bytes: &[u8]) -> Result<Vec<Section>> {
    let source = decode(bytes)?;
    let mut sections = Vec::new();
    let mut seen = HashSet::new();
    let mut keys = HashSet::new();
    let mut reading = false;
    for line in source.split(['\r', '\n']) {
        let line = trim(line);
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(header) = header(line) {
            let name = header.to_ascii_lowercase();
            reading = !name.is_empty() && seen.insert(name.clone());
            keys.clear();
            if reading {
                sections.push(Section {
                    name,
                    spelling: header.into(),
                    entries: Vec::new(),
                });
            }
            continue;
        }
        if !reading {
            continue;
        }
        let (Some(section), Some((key, value))) = (sections.last_mut(), line.split_once('='))
        else {
            continue;
        };
        let key = trim(key).to_ascii_lowercase();
        if key.is_empty() || !keys.insert(key.clone()) {
            continue;
        }
        let value = trim(value);
        let value = if key == "substitute" {
            value
        } else {
            value
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'')?.strip_suffix('\''))
                .unwrap_or(value)
        };
        section.entries.push((key, value.to_owned()));
    }
    Ok(sections)
}

impl Ini {
    pub(super) fn read_file(
        &mut self,
        path: &Path,
        active: &mut Vec<PathBuf>,
        mut insert: usize,
    ) -> Result<()> {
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
        // Reserve the file's section order before an include can supply options for a later section.
        for section in &sections {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.spellings.entry(section.name.clone())
            {
                entry.insert(section.spelling.clone());
                self.sections
                    .insert(insert, (section.name.clone(), Options::new()));
                insert += 1;
            }
        }
        let count = sections.len();
        for (index, section) in sections.into_iter().enumerate() {
            let mut slot = self
                .sections
                .iter()
                .position(|(name, _)| name == &section.name)
                .context("unregistered INI section")?;
            let mut next = if index + 1 == count {
                self.sections.len()
            } else {
                slot + 1
            };
            for (key, value) in section.entries {
                if !key.starts_with("@include") {
                    let value = if section.name == "variables"
                        && value.contains('#')
                        && !value.contains("#*")
                        && !value.to_ascii_lowercase().contains("currentsection")
                    {
                        self.expand_variables(&value, &section.name)?
                    } else {
                        value
                    };
                    self.sections[slot].1.insert(key, value);
                } else if !value.is_empty() {
                    let include = dir.join(self.expand(&value, &section.name)?);
                    if !include.try_exists()? {
                        let message = format!("Missing @Include: {}", include.display());
                        crate::debug::push_log(
                            "Error",
                            path.display().to_string(),
                            message.clone(),
                        );
                        eprintln!("{message}");
                        continue;
                    }
                    let anchor = self.sections.get(next).map(|(name, _)| name.clone());
                    self.read_file(&include, active, next)
                        .with_context(|| format!("@Include in {}", path.display()))?;
                    next = anchor
                        .and_then(|anchor| {
                            self.sections.iter().position(|(name, _)| name == &anchor)
                        })
                        .unwrap_or(self.sections.len());
                    slot = self
                        .sections
                        .iter()
                        .position(|(name, _)| name == &section.name)
                        .context("unregistered INI section")?;
                }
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
    fn profile_lines_keep_first_key_and_ignore_non_options() -> Result<()> {
        let ini = Ini::parse(b"ignored=1\r[A] ; title\rRight\rX='abc=def'\rx=last\r[B\rY=ok")?;
        assert_eq!(ini.section("a")?["x"], "abc=def");
        assert_eq!(ini.section("b")?["y"], "ok");
        Ok(())
    }

    #[test]
    fn includes_merge_in_place_and_keep_later_sections_in_their_original_slots() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Test.ini");
        fs::write(
            &path,
            "[Variables]\nFile=part.inc\n@Include=#File#\n@INCLUDE=other.inc\nColor=red\n[A]\nMeter=String\nMeterStyle=Missing|Style\n[B]\nMeter=String",
        )?;
        fs::write(
            dir.path().join("part.inc"),
            "[Variables]\nColor=green\n[B]\nText=B\n[Style]\nFontSize=11\n[Inserted]\nMeter=Image",
        )?;
        fs::write(dir.path().join("other.inc"), "[Variables]\nFile=wrong")?;
        let ini = Ini::load(&path, None)?;
        assert_eq!(ini.variable("color"), Some("red"));
        assert_eq!(ini.variable("file"), Some("part.inc"));
        assert_eq!(ini.resolve("a")?["fontsize"], "11");
        assert_eq!(ini.section("b")?["text"], "B");
        assert_eq!(
            ini.sections
                .iter()
                .map(|(key, _)| key.as_str())
                .collect::<Vec<_>>(),
            ["variables", "style", "inserted", "a", "b"]
        );
        Ok(())
    }

    #[test]
    fn nested_include_at_end_keeps_the_outer_insertion_point() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("Test.ini");
        fs::write(
            &path,
            "[Base]\n@Include=first.inc\n@Include2=second.inc\n[After]\nMeter=String",
        )?;
        fs::write(dir.path().join("first.inc"), "[First]\n@Include=tail.inc")?;
        fs::write(dir.path().join("tail.inc"), "[Tail]\nMeter=String")?;
        fs::write(dir.path().join("second.inc"), "[Second]\nMeter=String")?;
        let ini = Ini::load(&path, None)?;
        let names: Vec<_> = ini.sections.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["base", "first", "second", "after", "tail"]);
        Ok(())
    }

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
