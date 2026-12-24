use anyhow::{Context, Result, ensure};
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub const DEFAULT_SELECTED_COLOR: u32 = 0xADD8E6FF;

pub fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

pub fn settings() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Stellarmeter"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoomSettings {
    pub default_zoom: u16,
    pub force_default_zoom: bool,
}

impl Default for ZoomSettings {
    fn default() -> Self {
        Self {
            default_zoom: 100,
            force_default_zoom: false,
        }
    }
}

fn read_int(raw: &str) -> Option<i32> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let value = crate::formula::number(raw).ok()?;
    value.is_finite().then_some(value as i32)
}

impl ZoomSettings {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let ini = crate::ini::Ini::parse(bytes)?;
        let Some((_, section)) = ini
            .sections
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("rainmeter"))
        else {
            return Ok(Self::default());
        };
        let default_zoom = section
            .get("defaultzoom")
            .and_then(|raw| read_int(raw))
            .map_or(100, |value| value.clamp(10, 500) as u16);
        let force_default_zoom = section
            .get("forcedefaultzoom")
            .and_then(|raw| read_int(raw))
            .is_some_and(|value| value != 0);
        Ok(Self {
            default_zoom,
            force_default_zoom,
        })
    }

    pub fn effective_percent(self, override_percent: Option<u16>) -> u16 {
        if self.force_default_zoom {
            self.default_zoom
        } else {
            override_percent.unwrap_or(self.default_zoom)
        }
    }

    pub fn factor(self, override_percent: Option<u16>) -> f32 {
        self.effective_percent(override_percent) as f32 / 100.0
    }
}

pub fn zoom_settings() -> ZoomSettings {
    let Some(path) = settings().map(|dir| dir.join("Rainmeter.ini")) else {
        return ZoomSettings::default();
    };
    let Ok(bytes) = fs::read(path) else {
        return ZoomSettings::default();
    };
    ZoomSettings::parse(&bytes).unwrap_or_default()
}

fn parse_selected_color(bytes: &[u8]) -> Option<u32> {
    let ini = crate::ini::Ini::parse(bytes).ok()?;
    let (_, section) = ini
        .sections
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("rainmeter"))?;
    let raw = section.get("selectedcolor")?.trim();
    if raw.is_empty() {
        return None;
    }
    crate::meter::color_value(raw).ok()
}

pub fn selected_color() -> u32 {
    let Some(path) = settings().map(|dir| dir.join("Rainmeter.ini")) else {
        return DEFAULT_SELECTED_COLOR;
    };
    let Ok(bytes) = fs::read(path) else {
        return DEFAULT_SELECTED_COLOR;
    };
    parse_selected_color(&bytes).unwrap_or(DEFAULT_SELECTED_COLOR)
}

pub fn library(directory: &Path) -> &Path {
    directory
        .ancestors()
        .find(|p| {
            p.parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n.eq_ignore_ascii_case("Skins"))
                || p.join("@Resources").is_dir()
        })
        .unwrap_or(directory)
        .parent()
        .unwrap_or(directory)
}

pub fn same_name(a: &str, b: &str) -> bool {
    a.replace('/', "\\").to_lowercase() == b.replace('/', "\\").to_lowercase()
}

fn validate_part(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
        && !name.ends_with([' ', '.'])
        && !name.eq_ignore_ascii_case("@Resources")
        && !name.eq_ignore_ascii_case("@Vault")
}

pub fn variants(library: &Path, config: &str) -> Result<Vec<PathBuf>> {
    let mut directory = library.to_owned();
    for name in config.split(['/', '\\']) {
        ensure!(validate_part(name), "invalid config name: {config}");
        directory.push(name);
        let metadata = directory.symlink_metadata()?;
        ensure!(
            metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "not a skin folder: {config}"
        );
    }
    let canonical = directory.canonicalize()?;
    let relative = canonical
        .strip_prefix(library.canonicalize()?)
        .with_context(|| format!("config outside the skins folder: {config}"))?;
    let directory = library.join(relative);
    let mut files = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let metadata = entry.metadata()?;
        if metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
            files.push(path);
        }
    }
    files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
    ensure!(!files.is_empty(), "no skin variants found for {config}");
    Ok(files)
}

pub fn choose<'a>(
    variants: &'a [PathBuf],
    requested: Option<&str>,
    active: Option<&Path>,
) -> Result<&'a Path> {
    let matches_file = |path: &Path, name: &str| {
        path.file_name()
            .is_some_and(|p| same_name(&p.to_string_lossy(), name))
    };
    if let Some(file) = requested {
        ensure!(validate_part(file), "invalid skin filename: {file}");
        return variants
            .iter()
            .find(|p| matches_file(p, file))
            .map(PathBuf::as_path)
            .with_context(|| format!("missing skin variant: {file}"));
    }
    ensure!(!variants.is_empty(), "no skin variants");
    let index = active
        .and_then(Path::file_name)
        .and_then(|name| {
            variants
                .iter()
                .position(|p| matches_file(p, &name.to_string_lossy()))
        })
        .map_or(0, |index| (index + 1) % variants.len());
    Ok(&variants[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_the_top_level_even_without_resources() {
        assert_eq!(
            library(Path::new(r"C:\Demo\Skins\Suite\Clock\Compact")),
            Path::new(r"C:\Demo\Skins")
        );
        assert!(same_name("Suite/Clock", r"SUITE\clock"));
        assert!(!same_name("Suite", "Suite/Clock"));
    }

    #[test]
    fn variants_cycle_and_match_only_direct_ini_files() -> Result<()> {
        let files = variants(Path::new("tests/fixtures"), "scan")?;
        assert_eq!(files, [PathBuf::from("tests/fixtures/scan/Broken.ini")]);
        let files = vec![PathBuf::from("A.ini"), PathBuf::from("Small B.ini")];
        assert_eq!(choose(&files, None, None)?, files[0]);
        assert_eq!(choose(&files, None, Some(&files[0]))?, files[1]);
        assert_eq!(choose(&files, None, Some(&files[1]))?, files[0]);
        assert_eq!(choose(&files, Some("small B.INI"), None)?, files[1]);
        assert!(choose(&files, Some("../A.ini"), None).is_err());
        assert!(choose(&files, Some("absent.ini"), None).is_err());
        Ok(())
    }

    #[test]
    fn excludes_non_config_paths() {
        for key in [
            r"..\examples",
            "scan/../scan",
            "scan/@Resources",
            "scan/@vault",
            r"C:\examples",
            r"\\server\share",
            "scan/.",
            "scan/",
            "",
        ] {
            assert!(variants(Path::new("tests/fixtures"), key).is_err(), "{key}");
        }
    }

    #[test]
    fn zoom_settings_follow_rainmeter_defaults_formulas_and_clamping() -> Result<()> {
        let defaults = ZoomSettings::parse(b"[Rainmeter]\n")?;
        assert_eq!(defaults, ZoomSettings::default());
        assert_eq!(defaults.effective_percent(None), 100);
        assert_eq!(defaults.effective_percent(Some(125)), 125);

        let custom =
            ZoomSettings::parse(b"[rainmeter]\nDefaultZoom=(100*1280/1920)\nForceDefaultZoom=1\n")?;
        assert_eq!(custom.default_zoom, 66);
        assert!(custom.force_default_zoom);
        assert_eq!(custom.effective_percent(None), 66);
        assert_eq!(custom.effective_percent(Some(150)), 66);
        assert_eq!(custom.factor(Some(150)), 0.66);

        let low = ZoomSettings::parse(b"[Rainmeter]\nDefaultZoom=5\nForceDefaultZoom=0\n")?;
        assert_eq!(low.default_zoom, 10);
        assert!(!low.force_default_zoom);
        let high = ZoomSettings::parse(b"[Rainmeter]\nDefaultZoom=900\nForceDefaultZoom=2\n")?;
        assert_eq!(high.default_zoom, 500);
        assert!(high.force_default_zoom);
        let invalid = ZoomSettings::parse(b"[Rainmeter]\nDefaultZoom=nope\n")?;
        assert_eq!(invalid, ZoomSettings::default());
        assert_eq!(
            ZoomSettings::parse(b"[Other]\nDefaultZoom=150\n")?,
            ZoomSettings::default()
        );
        Ok(())
    }

    #[test]
    fn selected_color_reads_rgb_rgba_and_rejects_invalid_values() {
        assert_eq!(
            parse_selected_color(b"[Rainmeter]\nSelectedColor=112233\n"),
            Some(0x112233FF)
        );
        assert_eq!(
            parse_selected_color(b"[Rainmeter]\nSelectedColor=11223344\n"),
            Some(0x11223344)
        );
        assert_eq!(
            parse_selected_color(b"[Rainmeter]\nSelectedColor=0x112233\n"),
            Some(0x112233FF)
        );
        assert_eq!(
            parse_selected_color(b"[Rainmeter]\nSelectedColor=bad\n"),
            None
        );
        assert_eq!(parse_selected_color(b"[Rainmeter]\nSelectedColor=\n"), None);
        assert_eq!(
            parse_selected_color(b"[Other]\nSelectedColor=112233\n"),
            None
        );
    }
}
