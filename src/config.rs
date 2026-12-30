use anyhow::{Context, Result, ensure};
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub const DEFAULT_SELECTED_COLOR: u32 = 0xADD8E6FF;
static DISABLE_DRAGGING: AtomicBool = AtomicBool::new(false);
static ASSOCIATED_EDITOR: OnceLock<String> = OnceLock::new();

pub fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

pub fn settings() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Stellarmeter"))
}

pub fn data_file() -> Option<PathBuf> {
    settings().map(|dir| dir.join("Rainmeter.ini"))
}

pub fn default_skin_path() -> Option<PathBuf> {
    let user = std::env::var_os("USERPROFILE").map(|dir| {
        PathBuf::from(dir)
            .join("Documents")
            .join("Rainmeter")
            .join("Skins")
    });
    if let Some(path) = &user
        && path.is_dir()
    {
        return Some(path.clone());
    }
    let program = std::env::var_os("ProgramFiles").map(|dir| {
        PathBuf::from(dir)
            .join("Rainmeter")
            .join("Defaults")
            .join("Skins")
    });
    if let Some(path) = &program
        && path.is_dir()
    {
        return Some(path.clone());
    }
    user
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

impl ZoomSettings {
    #[cfg(test)]
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let ini = crate::ini::Ini::parse(bytes)?;
        let Some((_, section)) = ini
            .sections
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("rainmeter"))
        else {
            return Ok(Self::default());
        };
        let default_zoom = section.get("defaultzoom").map_or(100, |raw| {
            crate::measure::string::read_int(raw, 100).clamp(10, 500) as u16
        });
        let force_default_zoom = crate::section::enabled_or(section, "forcedefaultzoom", false);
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

#[derive(Clone, Debug, PartialEq)]
pub struct GlobalSettings {
    pub default_zoom: u16,
    pub force_default_zoom: bool,
    pub selected_color: u32,
    pub normal_stay_desktop: bool,
    pub disable_dragging: bool,
    pub hardware_acceleration: bool,
    pub config_editor: String,
    pub disable_auto_update: bool,
    pub ui_theme: u8,
    pub language: String,
    pub tray_icon: bool,
    pub net_in_speed: f64,
    pub net_out_speed: f64,
}

impl Default for GlobalSettings {
    fn default() -> Self {
        Self {
            default_zoom: 100,
            force_default_zoom: false,
            selected_color: DEFAULT_SELECTED_COLOR,
            normal_stay_desktop: true,
            disable_dragging: false,
            hardware_acceleration: false,
            config_editor: String::new(),
            disable_auto_update: false,
            ui_theme: 0,
            language: String::new(),
            tray_icon: true,
            net_in_speed: 0.0,
            net_out_speed: 0.0,
        }
    }
}

impl GlobalSettings {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let ini = crate::ini::Ini::parse(bytes)?;
        let Some((_, section)) = ini
            .sections
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("rainmeter"))
        else {
            return Ok(Self::default());
        };
        let flag = |key: &str, default: bool| crate::section::enabled_or(section, key, default);
        let default_zoom = section.get("defaultzoom").map_or(100, |raw| {
            crate::measure::string::read_int(raw, 100).clamp(10, 500) as u16
        });
        let selected_color = section
            .get("selectedcolor")
            .and_then(|raw| {
                let raw = raw.trim();
                (!raw.is_empty()).then(|| crate::meter::color_value(raw))
            })
            .unwrap_or(DEFAULT_SELECTED_COLOR);
        let ui_theme = section
            .get("uitheme")
            .map_or(0, |raw| crate::measure::string::read_int_prefix(raw))
            .clamp(0, 2) as u8;
        let speed = |key: &str| {
            section
                .get(key)
                .map_or(0.0, |raw| crate::measure::string::read_float(raw, 0.0))
        };
        Ok(Self {
            default_zoom,
            force_default_zoom: flag("forcedefaultzoom", false),
            selected_color,
            normal_stay_desktop: flag("normalstaydesktop", true),
            disable_dragging: flag("disabledragging", false),
            hardware_acceleration: section
                .get("hardwareacceleration")
                .is_some_and(|raw| crate::measure::string::read_int_prefix(raw) != 0),
            config_editor: section.get("configeditor").cloned().unwrap_or_default(),
            disable_auto_update: flag("disableautoupdate", false)
                || flag("disableversioncheck", false),
            ui_theme,
            language: section.get("language").cloned().unwrap_or_default(),
            tray_icon: flag("trayicon", true),
            net_in_speed: speed("netinspeed"),
            net_out_speed: speed("netoutspeed"),
        })
    }

    pub fn load() -> Self {
        let Some(path) = data_file() else {
            return Self::default();
        };
        let Ok(bytes) = fs::read(path) else {
            return Self::default();
        };
        Self::parse(&bytes).unwrap_or_default()
    }

    pub fn zoom(&self) -> ZoomSettings {
        ZoomSettings {
            default_zoom: self.default_zoom,
            force_default_zoom: self.force_default_zoom,
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = data_file().context("LOCALAPPDATA missing")?;
        let parent = path.parent().context("missing settings directory")?;
        fs::create_dir_all(parent)?;
        match path.symlink_metadata() {
            Ok(metadata) => ensure!(
                metadata.is_file()
                    && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
                "settings file must be a regular file"
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                crate::persist::replace(&path, &[])?;
            }
            Err(error) => return Err(error.into()),
        }
        let values = [
            ("DefaultZoom", self.default_zoom.to_string()),
            (
                "ForceDefaultZoom",
                u8::from(self.force_default_zoom).to_string(),
            ),
            ("SelectedColor", format!("{:08X}", self.selected_color)),
            (
                "NormalStayDesktop",
                u8::from(self.normal_stay_desktop).to_string(),
            ),
            (
                "DisableDragging",
                u8::from(self.disable_dragging).to_string(),
            ),
            (
                "HardwareAcceleration",
                u8::from(self.hardware_acceleration).to_string(),
            ),
            ("ConfigEditor", self.config_editor.clone()),
            (
                "DisableAutoUpdate",
                u8::from(self.disable_auto_update).to_string(),
            ),
            ("UITheme", self.ui_theme.to_string()),
            ("Language", self.language.clone()),
            ("TrayIcon", u8::from(self.tray_icon).to_string()),
        ];
        let changes = values
            .into_iter()
            .map(|(key, value)| crate::persist::Change::new("Rainmeter", key, &value, None))
            .collect::<Result<Vec<_>>>()?;
        crate::persist::update(&path, &changes)
    }
}

pub fn zoom_settings() -> ZoomSettings {
    GlobalSettings::load().zoom()
}

pub fn refresh_runtime_settings() {
    DISABLE_DRAGGING.store(GlobalSettings::load().disable_dragging, Ordering::Relaxed);
}

pub fn set_disable_dragging(disabled: bool) {
    DISABLE_DRAGGING.store(disabled, Ordering::Relaxed);
}

pub fn disable_dragging() -> bool {
    DISABLE_DRAGGING.load(Ordering::Relaxed)
}

pub fn skin_editor() -> String {
    GlobalSettings::load().config_editor
}

pub fn config_editor() -> String {
    let configured = skin_editor();
    if !configured.trim().is_empty() {
        return configured;
    }
    associated_ini_editor()
}

fn associated_ini_editor() -> String {
    ASSOCIATED_EDITOR
        .get_or_init(|| {
            let _com = crate::com::Com::enter().ok();
            query_associated_ini_editor().unwrap_or_else(|| "notepad.exe".into())
        })
        .clone()
}

fn query_associated_ini_editor() -> Option<String> {
    use windows::{
        Win32::UI::Shell::{ASSOCF_NOTRUNCATE, ASSOCSTR_EXECUTABLE, AssocQueryStringW},
        core::{PCWSTR, PWSTR},
    };
    let association: Vec<u16> = ".ini\0".encode_utf16().collect();
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let mut length = 0u32;
    // SAFETY: both wide strings are NUL-terminated and remain live for each query.
    unsafe {
        let size = AssocQueryStringW(
            ASSOCF_NOTRUNCATE,
            ASSOCSTR_EXECUTABLE,
            PCWSTR(association.as_ptr()),
            PCWSTR(verb.as_ptr()),
            None,
            &mut length,
        );
        if !size.is_ok() || length == 0 {
            return None;
        }
        let mut buffer = vec![0u16; length as usize];
        let result = AssocQueryStringW(
            ASSOCF_NOTRUNCATE,
            ASSOCSTR_EXECUTABLE,
            PCWSTR(association.as_ptr()),
            PCWSTR(verb.as_ptr()),
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut length,
        );
        if result.is_ok() && length > 1 {
            let text = String::from_utf16(&buffer[..length as usize - 1]).ok()?;
            if !text.trim().is_empty() {
                return Some(text);
            }
        }
    }
    None
}

#[cfg(test)]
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
    Some(crate::meter::color_value(raw))
}

pub fn selected_color() -> u32 {
    GlobalSettings::load().selected_color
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
        assert_eq!(invalid.default_zoom, 10);
        assert!(!invalid.force_default_zoom);
        let empty = ZoomSettings::parse(b"[Rainmeter]\nDefaultZoom=\nForceDefaultZoom=True\n")?;
        assert_eq!(empty.default_zoom, 100);
        assert!(!empty.force_default_zoom);
        let prefix =
            ZoomSettings::parse(b"[Rainmeter]\nDefaultZoom=250abc\nForceDefaultZoom=2abc\n")?;
        assert_eq!(prefix.default_zoom, 250);
        assert!(prefix.force_default_zoom);
        assert_eq!(
            ZoomSettings::parse(b"[Other]\nDefaultZoom=150\n")?,
            ZoomSettings::default()
        );
        Ok(())
    }

    #[test]
    fn selected_color_matches_rainmeter_parse_color() {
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
            Some(0xffffffff)
        );
        assert_eq!(parse_selected_color(b"[Rainmeter]\nSelectedColor=\n"), None);
        assert_eq!(
            parse_selected_color(b"[Other]\nSelectedColor=112233\n"),
            None
        );
    }

    #[test]
    fn global_settings_parse_rainmeter_defaults_and_compatibility_keys() -> Result<()> {
        assert_eq!(
            GlobalSettings::parse(b"[Rainmeter]\n")?,
            GlobalSettings::default()
        );
        let settings = GlobalSettings::parse(
            b"[Rainmeter]\nDefaultZoom=150\nForceDefaultZoom=1\nSelectedColor=112233\nNormalStayDesktop=0\nDisableDragging=1\nHardwareAcceleration=1\nConfigEditor=C:\\Tools\\Code.exe\nDisableVersionCheck=1\nUITheme=2\nLanguage=1041\nTrayIcon=0\nNetInSpeed=8000\nNetOutSpeed=1200.5\n",
        )?;
        assert_eq!(settings.default_zoom, 150);
        assert!(settings.force_default_zoom);
        assert_eq!(settings.selected_color, 0x112233FF);
        assert!(!settings.normal_stay_desktop);
        assert!(settings.disable_dragging);
        assert!(settings.hardware_acceleration);
        assert_eq!(settings.config_editor, r"C:\Tools\Code.exe");
        assert!(settings.disable_auto_update);
        assert_eq!(settings.ui_theme, 2);
        assert_eq!(settings.language, "1041");
        assert!(!settings.tray_icon);
        assert_eq!(settings.net_in_speed, 8000.0);
        assert_eq!(settings.net_out_speed, 1200.5);
        assert_eq!(
            settings.zoom(),
            ZoomSettings {
                default_zoom: 150,
                force_default_zoom: true,
            }
        );
        Ok(())
    }
}
