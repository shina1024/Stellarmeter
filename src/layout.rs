use crate::{
    config,
    formula::number,
    ini::{Ini, Options},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    env, fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::Win32::{
    Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
    UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    },
};

const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct SkinEntry {
    pub config: String,
    pub active: usize,
    pub load_order: i32,
    pub options: Options,
}

#[derive(Debug)]
pub struct Layout {
    pub skin_path: Option<PathBuf>,
    pub wallpaper: Option<PathBuf>,
    pub skins: Vec<SkinEntry>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SaveOptions {
    pub empty: bool,
    pub exclude_unused: bool,
    pub include_wallpaper: bool,
}

pub fn roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(settings) = config::settings() {
        roots.push(settings.join("Layouts"));
    }
    if let Some(appdata) = env::var_os("APPDATA") {
        roots.push(PathBuf::from(appdata).join("Rainmeter").join("Layouts"));
    }
    roots
}

pub fn list() -> Vec<String> {
    list_in(&roots())
}

fn list_in(roots: &[PathBuf]) -> Vec<String> {
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    for root in roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !valid_name(&name) || !seen.insert(name.to_lowercase()) {
                continue;
            }
            let Ok(metadata) = entry.path().symlink_metadata() else {
                continue;
            };
            if !metadata.is_dir()
                || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
            {
                continue;
            }
            let Ok(ini) = entry.path().join("Rainmeter.ini").symlink_metadata() else {
                continue;
            };
            if ini.is_file() && ini.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                names.push(name);
            }
        }
    }
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

pub fn exists(name: &str) -> bool {
    resolve_directory(name, &roots()).is_ok()
}

pub fn path(name: &str) -> Result<PathBuf> {
    resolve_in(name, &roots())
}

pub fn delete(name: &str) -> Result<()> {
    delete_in(name, &roots())
}

fn delete_in(name: &str, roots: &[PathBuf]) -> Result<()> {
    let (_, directory) = resolve_directory(name, roots)?;
    ensure!(
        !contains_reparse_point(&directory)?,
        "layout contains a reparse point: {name}"
    );
    fs::remove_dir_all(&directory).with_context(|| directory.display().to_string())
}

pub fn save(
    name: &str,
    skin_path: Option<&Path>,
    active: &[SkinEntry],
    unused: &[String],
    options: SaveOptions,
) -> Result<PathBuf> {
    ensure!(valid_name(name), "invalid layout name: {name}");
    ensure!(
        !name.eq_ignore_ascii_case("@Backup"),
        "layout name @Backup is reserved"
    );
    let root = config::settings()
        .context("LOCALAPPDATA missing")?
        .join("Layouts");
    save_in(&root, name, skin_path, active, unused, options)
}

fn save_in(
    root: &Path,
    name: &str,
    skin_path: Option<&Path>,
    active: &[SkinEntry],
    unused: &[String],
    options: SaveOptions,
) -> Result<PathBuf> {
    ensure!(valid_name(name), "invalid layout name: {name}");
    ensure!(
        !name.eq_ignore_ascii_case("@Backup"),
        "layout name @Backup is reserved"
    );
    fs::create_dir_all(root)?;
    let root_metadata = root.symlink_metadata()?;
    ensure!(
        root_metadata.is_dir()
            && root_metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "layouts folder must be a regular directory"
    );
    let canonical_root = root.canonicalize()?;
    let directory = root.join(name);
    match directory.symlink_metadata() {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir()
                    && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
                "layout folder must be a regular directory: {name}"
            );
            let canonical = directory.canonicalize()?;
            ensure!(
                canonical.parent() == Some(canonical_root.as_path()),
                "layout outside the layouts folder: {name}"
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir(&directory)?;
        }
        Err(error) => return Err(error.into()),
    }
    let ini = directory.join("Rainmeter.ini");
    let bytes = if options.empty {
        Vec::new()
    } else {
        render(skin_path, active, unused, options.exclude_unused)?
    };
    crate::persist::replace(&ini, &bytes)?;
    if !options.empty && options.include_wallpaper {
        save_wallpaper(&directory)?;
    }
    Ok(ini)
}

fn render(
    skin_path: Option<&Path>,
    active: &[SkinEntry],
    unused: &[String],
    exclude_unused: bool,
) -> Result<Vec<u8>> {
    let mut text = String::new();
    text.push_str("[Rainmeter]\r\n");
    if let Some(skin_path) = skin_path {
        let path = skin_path.display().to_string();
        text.push_str("SkinPath=");
        text.push_str(&path);
        if !path.ends_with(['/', '\\']) {
            text.push('\\');
        }
        text.push_str("\r\n");
    }
    for entry in active {
        section_name(&entry.config)?;
        text.push_str(&format!("\r\n[{}]\r\n", entry.config));
        text.push_str(&format!("Active={}\r\n", entry.active.max(1)));
        text.push_str(&format!("LoadOrder={}\r\n", entry.load_order));
        write_options(&mut text, &entry.options);
    }
    if !exclude_unused {
        let active_names: HashSet<_> = active
            .iter()
            .map(|entry| entry.config.to_lowercase())
            .collect();
        let mut seen = HashSet::new();
        for config in unused {
            let key = config.to_lowercase();
            if active_names.contains(&key) || !seen.insert(key) {
                continue;
            }
            section_name(config)?;
            text.push_str(&format!("\r\n[{config}]\r\nActive=0\r\n"));
        }
    }
    Ok(text.into_bytes())
}

fn section_name(config: &str) -> Result<()> {
    ensure!(
        !config.trim().is_empty() && !config.contains(['[', ']', '\r', '\n', '\0']),
        "invalid layout section: {config}"
    );
    Ok(())
}

fn write_options(text: &mut String, options: &Options) {
    const ORDER: [&str; 17] = [
        "windowx",
        "windowy",
        "anchorx",
        "anchory",
        "alwaysontop",
        "draggable",
        "clickthrough",
        "keeponscreen",
        "snapedges",
        "autoselectscreen",
        "saveposition",
        "onhover",
        "alphavalue",
        "fadeduration",
        "starthidden",
        "zoom",
        "group",
    ];
    let mut written = HashSet::new();
    for key in ORDER {
        if let Some(value) = options.get(key) {
            let name = canonical_key(key);
            text.push_str(&format!("{name}={}\r\n", value.replace(['\r', '\n'], "")));
            written.insert(key);
        }
    }
    let mut rest = options
        .iter()
        .filter(|(key, _)| !written.contains(key.as_str()))
        .filter(|(key, _)| !matches!(key.as_str(), "active" | "loadorder"))
        .collect::<Vec<_>>();
    rest.sort_by_cached_key(|(key, _)| key.to_lowercase());
    for (key, value) in rest {
        text.push_str(&format!(
            "{}={}\r\n",
            canonical_key(key),
            value.replace(['\r', '\n'], "")
        ));
    }
}

fn canonical_key(key: &str) -> String {
    match key.to_lowercase().as_str() {
        "windowx" => "WindowX".into(),
        "windowy" => "WindowY".into(),
        "anchorx" => "AnchorX".into(),
        "anchory" => "AnchorY".into(),
        "alwaysontop" => "AlwaysOnTop".into(),
        "draggable" => "Draggable".into(),
        "clickthrough" => "ClickThrough".into(),
        "keeponscreen" => "KeepOnScreen".into(),
        "snapedges" => "SnapEdges".into(),
        "autoselectscreen" => "AutoSelectScreen".into(),
        "saveposition" => "SavePosition".into(),
        "onhover" => "OnHover".into(),
        "alphavalue" => "AlphaValue".into(),
        "fadeduration" => "FadeDuration".into(),
        "starthidden" => "StartHidden".into(),
        "zoom" => "Zoom".into(),
        "group" => "Group".into(),
        _ => key.to_owned(),
    }
}

pub(crate) fn current_wallpaper() -> Result<Option<PathBuf>> {
    let mut buffer = vec![0u16; 32768];
    // SAFETY: buffer is writable and its UTF-16 length fits the API's UINT parameter.
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            Some(buffer.as_mut_ptr() as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
    }
    let len = buffer
        .iter()
        .position(|value| *value == 0)
        .unwrap_or(buffer.len());
    if len == 0 {
        return Ok(None);
    }
    let source = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
    let metadata = source.symlink_metadata()?;
    ensure!(
        config::local_path(&source)
            && metadata.is_file()
            && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "current wallpaper must be a regular local file"
    );
    ensure!(
        metadata.len() <= 64 * 1024 * 1024,
        "wallpaper exceeds 64 MiB"
    );
    Ok(Some(source))
}

fn save_wallpaper(directory: &Path) -> Result<()> {
    let Some(source) = current_wallpaper()? else {
        return Ok(());
    };
    let bytes = fs::read(&source)?;
    let target = directory.join("Wallpaper.bmp");
    if let Ok(metadata) = target.symlink_metadata() {
        ensure!(
            metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "layout wallpaper must be a regular file"
        );
    }
    crate::persist::replace(&target, &bytes)
}

pub fn load(name: &str) -> Result<Layout> {
    let path = resolve_in(name, &roots())?;
    let metadata = path.metadata()?;
    ensure!(metadata.len() <= LIMIT, "layout INI exceeds 16 MiB");
    let bytes = fs::read(&path).with_context(|| path.display().to_string())?;
    parse(&bytes, &path)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
        && !name.ends_with([' ', '.'])
}

fn resolve_in(name: &str, roots: &[PathBuf]) -> Result<PathBuf> {
    let (_, directory) = resolve_directory(name, roots)?;
    let candidate = directory.join("Rainmeter.ini");
    let metadata = candidate
        .symlink_metadata()
        .with_context(|| format!("layout INI not found: {name}"))?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "layout INI must be a regular file: {}",
        candidate.display()
    );
    let canonical = candidate.canonicalize()?;
    let directory = directory.canonicalize()?;
    ensure!(
        canonical.starts_with(&directory),
        "layout INI outside its layout folder: {name}"
    );
    Ok(candidate)
}

fn resolve_directory(name: &str, roots: &[PathBuf]) -> Result<(PathBuf, PathBuf)> {
    ensure!(valid_name(name), "invalid layout name: {name}");
    for root in roots {
        let directory = root.join(name);
        let Ok(metadata) = directory.symlink_metadata() else {
            continue;
        };
        ensure!(
            metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "layout must be a regular directory: {}",
            directory.display()
        );
        let canonical_root = root.canonicalize()?;
        let canonical_directory = directory.canonicalize()?;
        ensure!(
            canonical_directory.parent() == Some(canonical_root.as_path()),
            "layout outside the layouts folder: {name}"
        );
        return Ok((root.clone(), directory));
    }
    bail!("layout not found: {name}")
}

fn contains_reparse_point(path: &Path) -> Result<bool> {
    let metadata = path.symlink_metadata()?;
    if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
        return Ok(true);
    }
    if metadata.is_dir() {
        for entry in fs::read_dir(path)? {
            if contains_reparse_point(&entry?.path())? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn parse(bytes: &[u8], path: &Path) -> Result<Layout> {
    let ini = Ini::parse(bytes)?;
    let skin_path = ini
        .sections
        .iter()
        .find(|(name, _)| name == "rainmeter")
        .and_then(|(_, options)| options.get("skinpath"))
        .and_then(|raw| crate::ini::expand_environment(raw).ok())
        .map(PathBuf::from)
        .filter(|path| config::local_path(path) && path.is_dir());
    let mut skins = Vec::new();
    for (name, options) in &ini.sections {
        if matches!(name.as_str(), "rainmeter" | "traymeasure") {
            continue;
        }
        let Some(active) = options
            .get("active")
            .and_then(|raw| number(raw).ok())
            .filter(|value| value.is_finite() && *value >= 1.)
            .map(|value| value.trunc() as usize)
        else {
            continue;
        };
        let load_order = options
            .get("loadorder")
            .and_then(|raw| number(raw).ok())
            .filter(|value| value.is_finite())
            .map_or(0, |value| value.trunc() as i32);
        skins.push(SkinEntry {
            config: ini.spelling(name).to_owned(),
            active,
            load_order,
            options: options.clone(),
        });
    }
    skins.sort_by_key(|skin| skin.load_order);
    let wallpaper = path
        .parent()
        .map(|directory| directory.join("Wallpaper.bmp"))
        .filter(|path| {
            config::local_path(path)
                && path.symlink_metadata().is_ok_and(|metadata| {
                    metadata.is_file()
                        && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
                })
        });
    Ok(Layout {
        skin_path,
        wallpaper,
        skins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_skins_in_load_order_and_finds_wallpaper() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let layout = directory.path().join("Dark Mode");
        fs::create_dir_all(&layout)?;
        let path = layout.join("Rainmeter.ini");
        let skins = directory.path().join("Skins");
        fs::create_dir_all(&skins)?;
        let temp = std::env::var("TEMP")?;
        let root = directory.path().file_name().unwrap().to_string_lossy();
        fs::write(
            &path,
            format!(
                "[Rainmeter]\nSkinPath=%TEMP%\\{root}\\Skins\n\
                [Later]\nActive=2\nLoadOrder=5\nWindowX=10\n\
                [Inactive]\nActive=0\nWindowX=20\n\
                [Earlier]\nActive=1\nLoadOrder=-2\nWindowX=30\n\
                [TrayMeasure]\nActive=1\n"
            ),
        )?;
        fs::write(layout.join("Wallpaper.bmp"), b"bmp")?;
        let parsed = parse(&fs::read(&path)?, &path)?;
        assert_eq!(
            parsed
                .skins
                .iter()
                .map(|skin| (skin.config.as_str(), skin.active, skin.load_order))
                .collect::<Vec<_>>(),
            [("Earlier", 1, -2), ("Later", 2, 5)]
        );
        assert_eq!(parsed.skins[1].options["windowx"], "10");
        assert_eq!(
            parsed.skin_path,
            Some(PathBuf::from(temp).join(root.as_ref()).join("Skins"))
        );
        assert_eq!(parsed.wallpaper, Some(layout.join("Wallpaper.bmp")));
        Ok(())
    }

    #[test]
    fn resolution_uses_fallback_roots_and_rejects_escape() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let first = directory.path().join("first");
        let second = directory.path().join("second");
        let layout = second.join("Fallback");
        fs::create_dir_all(&layout)?;
        fs::write(layout.join("Rainmeter.ini"), b"[Rainmeter]\n")?;
        assert_eq!(
            resolve_in("Fallback", &[first, second])?,
            layout.join("Rainmeter.ini")
        );
        assert!(resolve_in("../Fallback", &[directory.path().to_owned()]).is_err());
        assert!(resolve_in("", &[directory.path().to_owned()]).is_err());
        assert!(resolve_in("Missing", &[directory.path().to_owned()]).is_err());
        Ok(())
    }

    #[test]
    fn saves_lists_and_deletes_layouts_with_unused_sections_and_empty_layouts() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().join("Layouts");
        let skins = directory.path().join("Skins");
        fs::create_dir_all(&skins)?;
        let active = vec![SkinEntry {
            config: r"Suite\Clock".into(),
            active: 2,
            load_order: 3,
            options: Options::from([
                ("windowx".into(), "10".into()),
                ("windowy".into(), "20".into()),
                ("zoom".into(), "125".into()),
            ]),
        }];
        let path = save_in(
            &root,
            "Dark Mode",
            Some(&skins),
            &active,
            &[r"Other\Unused".into()],
            SaveOptions::default(),
        )?;
        assert_eq!(list_in(std::slice::from_ref(&root)), ["Dark Mode"]);
        let text = fs::read_to_string(&path)?;
        assert!(text.contains("SkinPath="));
        assert!(text.contains("[Suite\\Clock]\r\nActive=2\r\nLoadOrder=3\r\n"));
        assert!(text.contains("WindowX=10\r\nWindowY=20\r\n"));
        assert!(text.contains("[Other\\Unused]\r\nActive=0\r\n"));
        let parsed = parse(&fs::read(&path)?, &path)?;
        assert_eq!(parsed.skins.len(), 1);
        assert_eq!(parsed.skins[0].options["zoom"], "125");

        let empty = save_in(
            &root,
            "Empty",
            None,
            &[],
            &[],
            SaveOptions {
                empty: true,
                ..Default::default()
            },
        )?;
        assert_eq!(fs::read(&empty)?, b"");
        assert!(save_in(&root, "@Backup", None, &[], &[], SaveOptions::default()).is_err());
        assert!(delete_in("../Dark Mode", std::slice::from_ref(&root)).is_err());
        delete_in("Dark Mode", std::slice::from_ref(&root))?;
        assert!(!root.join("Dark Mode").exists());
        assert_eq!(list_in(&[root]), ["Empty"]);
        Ok(())
    }
}
