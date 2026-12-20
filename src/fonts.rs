use crate::skin::Skin;
use anyhow::{Result, ensure};
use gpui::{App, Global};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct Loaded(HashSet<PathBuf>);

impl Global for Loaded {}

pub fn load(skin: &Skin, cx: &mut App) {
    let system = cx.text_system().clone();
    let loaded = cx.default_global::<Loaded>();
    for path in files(skin) {
        if let Err(error) =
            loaded.register(&path, |bytes| system.add_fonts(vec![Cow::Owned(bytes)]))
        {
            eprintln!("Font {}: {error:#}", path.display());
        }
    }
}

fn local(path: &Path) -> bool {
    matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

fn files(skin: &Skin) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    if let Some(resources) = skin.ini.variable("@") {
        let folder = Path::new(resources).join("Fonts");
        if local(&folder)
            && folder.symlink_metadata().is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0
            })
            && let Ok(entries) = fs::read_dir(folder)
        {
            files.extend(entries.flatten().map(|e| e.path()));
        }
    }
    if let Some(dir) = skin.ini.variable("currentpath") {
        let program = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("Fonts")));
        let mut key = "localfont".to_owned();
        for next in 2.. {
            let Some(name) = skin.config.get(&key).filter(|name| !name.is_empty()) else {
                break;
            };
            let path = program
                .as_ref()
                .map(|dir| dir.join(name))
                .filter(|path| local(path) && path.is_file())
                .unwrap_or_else(|| Path::new(dir).join(name));
            files.insert(path);
            key = format!("localfont{next}");
        }
    }
    files.retain(|path| {
        local(path)
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("ttf") || s.eq_ignore_ascii_case("otf"))
    });
    files
}

impl Loaded {
    fn register(&mut self, path: &Path, add: impl FnOnce(Vec<u8>) -> Result<()>) -> Result<()> {
        let info = path.symlink_metadata()?;
        ensure!(
            info.is_file() && info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "expected a regular font file"
        );
        let path = path.canonicalize()?;
        ensure!(local(&path), "expected a local font file");
        if self.0.contains(&path) {
            return Ok(());
        }
        ensure!(info.len() <= MAX_BYTES, "font exceeds 64 MiB");
        let mut bytes = Vec::new();
        File::open(&path)?
            .take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "font exceeds 64 MiB");
        add(bytes)?;
        self.0.insert(path);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_resource_fonts_and_resolves_legacy_local_paths() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().join("Skins").join("Sample");
        let skin_dir = root.join("Clock");
        fs::create_dir_all(&skin_dir)?;
        let ini = skin_dir.join("Clock.ini");
        fs::write(
            &ini,
            "[Rainmeter]\nLocalFont=clock.ttf\nLocalFont2=#@#other.otf\nLocalFontList=ignore.ttf\n\
             LocalFont3=\\\\server\\share\\file.ttf\nLocalFont5=after-gap.ttf\n\
             [Title]\nMeter=String\nText=Clock",
        )?;
        let skin = Skin::load(&ini)?;
        let resources = root.join("@Resources");
        let mut expected =
            BTreeSet::from([skin_dir.join("clock.ttf"), resources.join("other.otf")]);
        assert_eq!(files(&skin), expected);
        let fonts = resources.join("Fonts");
        fs::create_dir_all(fonts.join("sub"))?;
        for file in ["one.TTF", "two.oTf", "license.txt", "sub/skip.ttf"] {
            fs::write(fonts.join(file), [])?;
        }
        expected.extend([fonts.join("one.TTF"), fonts.join("two.oTf")]);
        assert_eq!(files(&skin), expected);
        Ok(())
    }

    #[test]
    fn failed_registration_is_retryable_and_loaded_fonts_are_shared() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let file = tmp.path().join("demo.ttf");
        let mut loaded = Loaded::default();
        fs::write(&file, b"bad")?;
        assert!(
            loaded
                .register(&file, |_| anyhow::bail!("bad font"))
                .is_err()
        );
        fs::write(&file, b"replacement")?;
        loaded.register(&file, |bytes| {
            assert_eq!(bytes, b"replacement");
            Ok(())
        })?;
        loaded.register(&tmp.path().join("./demo.ttf"), |_| panic!("duplicate font"))?;
        assert_eq!(loaded.0.len(), 1);
        Ok(())
    }
}
