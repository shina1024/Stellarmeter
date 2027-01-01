use anyhow::{Result, bail};
use std::collections::{HashMap, HashSet};

pub type Options = HashMap<String, String>;

const RAINMETER_VERSION: [u32; 4] = [5, 0, 3, 5430];

fn app_version_parts(raw: &str) -> Option<Vec<u32>> {
    if raw.is_empty()
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    Some(
        raw.split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0))
            .collect(),
    )
}

fn app_version_string(raw: &str) -> String {
    if raw.contains('.') {
        return raw.to_owned();
    }
    let packed = if raw.starts_with('(') && raw.ends_with(')') {
        crate::formula::number(raw)
            .ok()
            .filter(|value| *value >= 0. && *value <= f64::from(u32::MAX))
            .map_or(0, |value| value as u32)
    } else {
        let digits: String = raw
            .bytes()
            .take_while(u8::is_ascii_digit)
            .map(char::from)
            .collect();
        digits.parse::<u32>().unwrap_or(0)
    };
    if packed % 1000 != 0 {
        format!(
            "{}.{}.{}",
            packed / 1_000_000,
            (packed / 1_000) % 1_000,
            packed % 1_000
        )
    } else {
        format!("{}.{}", packed / 1_000_000, (packed / 1_000) % 1_000)
    }
}

fn version_is_newer(required: &[u32], supported: &[u32]) -> bool {
    let len = required.len().max(supported.len());
    for index in 0..len {
        let left = required.get(index).copied().unwrap_or(0);
        let right = supported.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

pub fn check_app_version(raw: &str) -> Result<()> {
    let raw = app_version_string(raw.trim());
    if let Some(required) = app_version_parts(&raw)
        && version_is_newer(&required, &RAINMETER_VERSION)
    {
        bail!("AppVersion {raw} requires a newer Rainmeter version");
    }
    Ok(())
}

pub struct Section {
    pub name: String,
    pub spelling: String,
    pub entries: Vec<(String, String)>,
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

pub fn trim(value: &str) -> &str {
    value.trim_matches(|c| c <= ' ')
}

pub fn header(line: &str) -> Option<&str> {
    let rest = trim(line).strip_prefix('[')?;
    Some(trim(rest.split_once(']').map_or(rest, |(name, _)| name)))
}

pub fn parse(source: &str) -> Vec<Section> {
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
    sections
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_sections_preserve_spelling_order_and_first_keys() {
        let mut sections = parse(
            "[First]\nA='日本語'\na=ignored\n@Include=more.inc\n[FIRST]\nB=ignored\n[Other]\nSubstitute=\"x\":\"y\"",
        );
        assert_eq!(sections.len(), 2);
        let first = sections.remove(0);
        assert_eq!(first.spelling, "First");
        assert_eq!(first.entries[1].0, "@include");
        let (name, opts) = first.into_options();
        assert_eq!(name, "first");
        assert_eq!(opts, Options::from([("a".into(), "日本語".into())]));
        assert_eq!(sections[0].entries[0].1, "\"x\":\"y\"");
    }

    #[test]
    fn version_gate_accepts_dotted_packed_and_calculated_versions() {
        for version in ["5.0.3.5430", "5000003", "(5000000+3)"] {
            assert!(check_app_version(version).is_ok());
        }
        for version in ["5.0.3.5431", "5000004", "(5000000+4)"] {
            assert!(check_app_version(version).is_err());
        }
    }
}
