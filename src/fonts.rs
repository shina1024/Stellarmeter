use crate::{config::local_path, skin::Skin};
use anyhow::{Result, ensure};
use gpui::{App, Global};
use std::{
    borrow::Cow,
    collections::{BTreeSet, HashSet},
    fs::{self, File},
    io::Read,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Default)]
struct Loaded(HashSet<PathBuf>);

impl Global for Loaded {}

pub fn load(skin: &mut Skin, cx: &mut App) {
    let system = cx.text_system().clone();
    let loaded = cx.default_global::<Loaded>();
    let files = files(skin);
    if files.is_empty() {
        return;
    }
    for path in files {
        if let Err(error) = loaded.register(&path, |bytes| {
            if let Err(error) = direct_write::add(&bytes) {
                eprintln!("DirectWrite font {}: {error:#}", path.display());
            }
            system.add_fonts(vec![Cow::Owned(bytes)])
        }) {
            eprintln!("Font {}: {error:#}", path.display());
        }
    }
    for layer in &mut skin.layers {
        if let Some(field) = &mut layer.meter.edit
            && let crate::meter::Kind::String(label) = &layer.meter.kind
        {
            field.update_password_glyph(label);
        }
    }
}

pub(crate) mod direct_write {
    use anyhow::Result;
    use std::{
        cell::{OnceCell, RefCell},
        collections::HashMap,
    };
    use windows::Win32::Graphics::DirectWrite::*;

    struct Fonts {
        factory: IDWriteFactory5,
        loader: IDWriteInMemoryFontFileLoader,
        builder: IDWriteFontSetBuilder1,
        collection: Option<IDWriteFontCollection>,
        aliases: OnceCell<HashMap<String, IDWriteFont>>,
    }

    impl Drop for Fonts {
        fn drop(&mut self) {
            unsafe {
                let _ = self.factory.UnregisterFontFileLoader(&self.loader);
            }
        }
    }

    thread_local! {
        static FONTS: RefCell<Option<Fonts>> = const { RefCell::new(None) };
    }

    pub fn collection() -> Option<IDWriteFontCollection> {
        FONTS.with_borrow(|fonts| fonts.as_ref()?.collection.clone())
    }

    fn win32_name(font: &IDWriteFont) -> Result<Option<String>> {
        let mut names = None;
        let mut exists = Default::default();
        unsafe {
            font.GetInformationalStrings(
                DWRITE_INFORMATIONAL_STRING_WIN32_FAMILY_NAMES,
                &mut names,
                &mut exists,
            )?;
            if let Some(names) = names.filter(|_| exists.as_bool()) {
                let mut buffer = [0; 32];
                names.GetString(0, &mut buffer)?;
                let len = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
                return Ok(Some(String::from_utf16(&buffer[..len])?.to_lowercase()));
            }
        }
        Ok(None)
    }

    pub fn win32_face(name: &str) -> Option<IDWriteFont> {
        FONTS.with_borrow(|slot| {
            let fonts = slot.as_ref()?;
            let collection = fonts.collection.as_ref()?;
            let aliases = fonts.aliases.get_or_init(|| unsafe {
                let mut aliases = HashMap::new();
                for i in 0..collection.GetFontFamilyCount() {
                    let Ok(family) = collection.GetFontFamily(i) else {
                        continue;
                    };
                    for j in 0..family.GetFontCount() {
                        if let Ok(font) = family.GetFont(j)
                            && let Ok(Some(name)) = win32_name(&font)
                        {
                            aliases.entry(name).or_insert(font);
                        }
                    }
                }
                aliases
            });
            aliases.get(&name.to_lowercase()).cloned()
        })
    }

    pub(super) fn add(bytes: &[u8]) -> Result<()> {
        FONTS.with_borrow_mut(|slot| unsafe {
            if slot.is_none() {
                let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
                let builder = factory.CreateFontSetBuilder()?;
                let loader = factory.CreateInMemoryFontFileLoader()?;
                factory.RegisterFontFileLoader(&loader)?;
                *slot = Some(Fonts {
                    factory,
                    builder,
                    loader,
                    collection: None,
                    aliases: OnceCell::new(),
                });
            }
            let fonts = slot.as_mut().unwrap();
            let file = fonts.loader.CreateInMemoryFontFileReference(
                &fonts.factory,
                bytes.as_ptr().cast(),
                bytes.len().try_into()?,
                None,
            )?;
            fonts.builder.AddFontFile(&file)?;
            let set = fonts.builder.CreateFontSet()?;
            fonts.collection = Some(fonts.factory.CreateFontCollectionFromFontSet(&set)?.into());
            fonts.aliases.take();
            Ok(())
        })
    }
}

fn files(skin: &Skin) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    if let Some(resources) = skin.ini.variable("@") {
        let folder = Path::new(resources).join("Fonts");
        if local_path(&folder)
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
                .filter(|path| local_path(path) && path.is_file())
                .unwrap_or_else(|| Path::new(dir).join(name));
            files.insert(path);
            key = format!("localfont{next}");
        }
    }
    files.retain(|path| {
        local_path(path)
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
        ensure!(local_path(&path), "expected a local font file");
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
    fn direct_write_keeps_font_bytes_and_refreshes_win32_aliases() -> Result<()> {
        let fonts = PathBuf::from(std::env::var("WINDIR")?).join("Fonts");
        direct_write::add(&fs::read(fonts.join("segoeui.ttf"))?)?;
        assert!(direct_write::win32_face("Segoe UI").is_some());
        assert!(direct_write::win32_face("Segoe UI Light").is_none());
        direct_write::add(&fs::read(fonts.join("segoeuil.ttf"))?)?;
        let light = direct_write::win32_face("segoe ui LIGHT").unwrap();
        assert_eq!(unsafe { light.GetWeight() }.0, 300);
        Ok(())
    }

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
