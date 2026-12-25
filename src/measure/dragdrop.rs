use super::Readings;
use crate::{formula::Formula, ini::Options, meter::components};
use anyhow::{Context, Result, bail, ensure};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::HWND,
        Storage::FileSystem::{CopyFileW, MoveFileW},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile},
        System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE},
        UI::Shell::{
            FILEOPERATION_FLAGS, FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI,
            FOF_SILENT, IShellLinkW, SHFILEOPSTRUCTW, SHFileOperationW, ShellLink,
        },
    },
    core::{BOOL, HSTRING, Interface, PCWSTR},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragDropAction {
    pub name: String,
    pub action: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Move,
    Copy,
    Delete,
    Shortcut,
    Path,
}

impl Action {
    fn parse(raw: Option<&str>) -> Result<Self> {
        let Some(raw) = raw.map(str::trim).filter(|raw| !raw.is_empty()) else {
            return Ok(Self::None);
        };
        match raw.to_ascii_lowercase().as_str() {
            "none" => Ok(Self::None),
            "move" => Ok(Self::Move),
            "copy" => Ok(Self::Copy),
            "delete" => Ok(Self::Delete),
            "shortcut" => Ok(Self::Shortcut),
            "path" => Ok(Self::Path),
            _ => bail!("invalid Action {raw}"),
        }
    }

    pub fn modifies_files(self) -> bool {
        matches!(
            self,
            Self::Move | Self::Copy | Self::Delete | Self::Shortcut
        )
    }

    pub fn drop_effect(self) -> u32 {
        match self {
            Self::Move | Self::Delete => DROPEFFECT_MOVE.0,
            Self::Copy | Self::Shortcut => DROPEFFECT_COPY.0,
            Self::Path => DROPEFFECT_LINK.0,
            Self::None => DROPEFFECT_NONE.0,
        }
    }
}

pub enum Bounds {
    Skin,
    Meter(String),
    Fixed([Formula; 4]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileInfo {
    pub file: String,
    pub directory: String,
    pub name: String,
    pub kind: String,
    pub folder: bool,
}

impl FileInfo {
    pub fn from_path(path: &Path) -> Self {
        let file = path.to_string_lossy().into_owned();
        let separator = file.rfind(['\\', '/']);
        let leaf = separator.map_or(file.as_str(), |index| &file[index + 1..]);
        let directory = match separator {
            Some(index) => {
                let folder = &file[..=index];
                folder
                    .strip_suffix(['\\', '/'])
                    .unwrap_or(folder)
                    .to_owned()
            }
            None => ".".to_owned(),
        };
        let folder = path.is_dir();
        let (name, kind) = if folder {
            (leaf.to_owned(), "folder".to_owned())
        } else {
            match leaf.rfind('.') {
                Some(index) => (leaf[..index].to_owned(), leaf[index + 1..].to_owned()),
                None => (leaf.to_owned(), String::new()),
            }
        };
        Self {
            file,
            directory,
            name,
            kind,
            folder,
        }
    }
}

pub struct DragDrop {
    action: Action,
    path: String,
    on_drop: String,
    on_enter: String,
    on_over: String,
    on_leave: String,
    silent: bool,
    override_existing: bool,
    process_all_files: bool,
    bounds: Bounds,
    drop_active: bool,
    value: String,
    pending_change: bool,
}

impl DragDrop {
    pub fn parse(opts: &Options) -> Result<Self> {
        let action = Action::parse(opts.get("action").map(String::as_str))?;
        let path = opts
            .get("path")
            .map(|path| path.trim().to_owned())
            .unwrap_or_default();
        if matches!(action, Action::Move | Action::Copy | Action::Shortcut) {
            ensure!(!path.trim().is_empty(), "No Path specified");
        }
        let on_drop = opts
            .get("ondropaction")
            .filter(|value| !value.is_empty())
            .or_else(|| opts.get("ondroppedaction"))
            .cloned()
            .unwrap_or_default();
        let bounds = parse_bounds(opts.get("bounds").map_or("", String::as_str))?;
        Ok(Self {
            action,
            path,
            on_drop,
            on_enter: opts.get("onenteraction").cloned().unwrap_or_default(),
            on_over: opts.get("onoveraction").cloned().unwrap_or_default(),
            on_leave: opts.get("onleaveaction").cloned().unwrap_or_default(),
            silent: bool_option(opts, "silent", false),
            override_existing: bool_option(opts, "overrideexisting", false),
            process_all_files: bool_option(opts, "processallfiles", false),
            bounds,
            drop_active: false,
            value: String::new(),
            pending_change: false,
        })
    }

    pub fn inherit(&mut self, previous: &Self) {
        self.drop_active = previous.drop_active;
        self.value = previous.value.clone();
        self.pending_change = previous.pending_change;
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn modifies_files(&self) -> bool {
        self.action.modifies_files()
    }

    pub fn drop_effect(&self) -> u32 {
        self.action.drop_effect()
    }

    pub fn on_drop(&self) -> &str {
        &self.on_drop
    }

    pub fn on_enter(&self) -> &str {
        &self.on_enter
    }

    pub fn on_over(&self) -> &str {
        &self.on_over
    }

    pub fn on_leave(&self) -> &str {
        &self.on_leave
    }

    pub fn active(&self) -> bool {
        self.drop_active
    }

    pub fn set_active(&mut self, active: bool) {
        self.drop_active = active;
    }

    pub fn selected_count(&self, len: usize) -> usize {
        if self.process_all_files {
            len
        } else {
            len.min(1)
        }
    }

    pub fn contains(
        &self,
        local: [f32; 2],
        values: &Readings,
        skin: [f32; 2],
        layers: &[(String, [f32; 4])],
    ) -> Result<bool> {
        let [left, top, width, height] = match &self.bounds {
            Bounds::Skin => [0., 0., skin[0], skin[1]],
            Bounds::Meter(name) => {
                let Some((_, bounds)) = layers
                    .iter()
                    .find(|(layer, _)| layer.eq_ignore_ascii_case(name))
                else {
                    return Ok(false);
                };
                *bounds
            }
            Bounds::Fixed(formulas) => {
                let mut bounds = [0_f32; 4];
                for (index, formula) in formulas.iter().enumerate() {
                    let value = formula.eval(&mut |name| {
                        values
                            .get(name)
                            .map(|reading| reading.value)
                            .with_context(|| format!("unknown measure {name}"))
                    })?;
                    bounds[index] = value.trunc() as i32 as f32;
                }
                bounds
            }
        };
        Ok(width > 0.
            && height > 0.
            && local[0] >= left
            && local[0] <= left + width
            && local[1] >= top
            && local[1] <= top + height)
    }

    pub fn push_actions(
        &self,
        measure: &str,
        action: &str,
        paths: &[PathBuf],
        screen: [i32; 2],
        out: &mut Vec<DragDropAction>,
    ) {
        if action.is_empty() {
            return;
        }
        for (index, path) in paths
            .iter()
            .take(self.selected_count(paths.len()))
            .enumerate()
        {
            let info = FileInfo::from_path(path);
            out.push(DragDropAction {
                name: measure.to_owned(),
                action: self.expand(action, &info, index + 1, screen),
            });
        }
    }

    pub fn expand(&self, action: &str, info: &FileInfo, number: usize, screen: [i32; 2]) -> String {
        let number = number.to_string();
        let mouse_x = screen[0].to_string();
        let mouse_y = screen[1].to_string();
        let mut expanded = action.to_owned();
        for (token, replacement) in [
            ("$Name$", info.name.as_str()),
            ("$FileName$", info.name.as_str()),
            ("$Type$", info.kind.as_str()),
            ("$FileType$", info.kind.as_str()),
            ("$Directory$", info.directory.as_str()),
            ("$FileDirectory$", info.directory.as_str()),
            ("$File$", info.file.as_str()),
            ("$FilePath$", info.file.as_str()),
            ("$FileNr$", number.as_str()),
            ("$MouseX$", mouse_x.as_str()),
            ("$MouseY$", mouse_y.as_str()),
        ] {
            expanded = expanded.replace(token, replacement);
        }
        expanded
    }

    pub fn set_value(&mut self, value: String) {
        self.value = value;
        self.pending_change = true;
    }

    pub fn take_pending_change(&mut self) -> bool {
        std::mem::take(&mut self.pending_change)
    }

    pub fn destination(&self, info: &FileInfo) -> Option<PathBuf> {
        if self.path.is_empty() {
            return None;
        }
        let mut name = info.name.clone();
        if !info.kind.is_empty() && info.kind != "folder" && self.action != Action::Shortcut {
            name.push('.');
            name.push_str(&info.kind);
        }
        Some(PathBuf::from(&self.path).join(name))
    }

    pub fn perform_drop(&self, source: &Path, destination: Option<&Path>) -> Result<()> {
        match self.action {
            Action::None | Action::Path => Ok(()),
            Action::Copy => {
                let destination = destination.context("missing Path")?;
                std::fs::create_dir_all(&self.path)
                    .with_context(|| format!("create directory {}", self.path))?;
                if source.is_dir() {
                    copy_directory(source, destination, self.override_existing)
                } else {
                    copy_file(source, destination, self.override_existing)
                }
            }
            Action::Move => {
                let destination = destination.context("missing Path")?;
                std::fs::create_dir_all(&self.path)
                    .with_context(|| format!("create directory {}", self.path))?;
                let from = HSTRING::from(source.as_os_str());
                let to = HSTRING::from(destination.as_os_str());
                // SAFETY: Both paths are NUL-terminated UTF-16 strings live for the call.
                unsafe { MoveFileW(&from, &to) }.with_context(|| {
                    format!("move {} to {}", source.display(), destination.display())
                })
            }
            Action::Delete => delete(source, self.silent),
            Action::Shortcut => {
                let destination = destination.context("missing Path")?;
                std::fs::create_dir_all(&self.path)
                    .with_context(|| format!("create directory {}", self.path))?;
                create_shortcut(source, destination)
            }
        }
    }
}

fn parse_bounds(raw: &str) -> Result<Bounds> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(Bounds::Skin);
    }
    let tokens: Vec<_> = components(raw).collect();
    match tokens.as_slice() {
        [name] if !name.is_empty() => Ok(Bounds::Meter((*name).to_owned())),
        [x, y, width, height] => Ok(Bounds::Fixed([
            Formula::parse(x).context("invalid Bounds")?,
            Formula::parse(y).context("invalid Bounds")?,
            Formula::parse(width).context("invalid Bounds")?,
            Formula::parse(height).context("invalid Bounds")?,
        ])),
        _ => bail!("Bounds must contain either a meter name or X,Y,W,H"),
    }
}

fn bool_option(opts: &Options, key: &str, default: bool) -> bool {
    opts.get(key).map_or(default, |value| {
        value
            .trim()
            .parse::<i32>()
            .map_or(default, |number| number != 0)
    })
}

fn copy_file(from: &Path, to: &Path, override_existing: bool) -> Result<()> {
    let from_wide = HSTRING::from(from.as_os_str());
    let to_wide = HSTRING::from(to.as_os_str());
    // SAFETY: Both paths are NUL-terminated UTF-16 strings live for the call.
    unsafe { CopyFileW(&from_wide, &to_wide, !override_existing) }
        .with_context(|| format!("copy {} to {}", from.display(), to.display()))
}

fn copy_directory(from: &Path, to: &Path, override_existing: bool) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("create directory {}", to.display()))?;
    for entry in std::fs::read_dir(from).with_context(|| format!("read {}", from.display()))? {
        let entry = entry?;
        let source = entry.path();
        let destination = to.join(entry.file_name());
        if source.is_dir() {
            copy_directory(&source, &destination, override_existing)?;
        } else {
            copy_file(&source, &destination, override_existing)?;
        }
    }
    Ok(())
}

fn delete_flags(silent: bool) -> FILEOPERATION_FLAGS {
    let mut flags = FOF_ALLOWUNDO;
    if silent {
        flags |= FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI;
    }
    flags
}

fn delete(path: &Path, silent: bool) -> Result<()> {
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.push(0);
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        hwnd: HWND::default(),
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        pTo: PCWSTR::null(),
        fFlags: delete_flags(silent).0 as u16,
        fAnyOperationsAborted: BOOL(0),
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: PCWSTR::null(),
    };
    // SAFETY: pFrom is double-NUL-terminated and lives through the synchronous call.
    let result = unsafe { SHFileOperationW(&mut operation) };
    ensure!(
        result == 0,
        "failed to move {} to the Recycle Bin (code {result})",
        path.display()
    );
    Ok(())
}

fn create_shortcut(target: &Path, shortcut: &Path) -> Result<()> {
    let _com = crate::com::Com::enter()?;
    // SAFETY: The shell link CLSID is a documented in-process COM class.
    let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }
        .context("create shell link")?;
    let target = HSTRING::from(target.as_os_str());
    let description = HSTRING::from("Automatically generated shortcut by Rainmeter DragDrop");
    // SAFETY: The target and description strings live through the calls.
    unsafe {
        link.SetPath(&target).context("set shortcut target")?;
        link.SetDescription(&description)
            .context("set shortcut description")?;
    }
    let persist: IPersistFile = link.cast().context("query shortcut persistence")?;
    let shortcut_wide = HSTRING::from(shortcut.as_os_str());
    // SAFETY: The destination path lives through the call.
    unsafe { persist.Save(&shortcut_wide, true) }
        .with_context(|| format!("save shortcut {}", shortcut.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;

    fn opts(pairs: &[(&str, &str)]) -> Options {
        pairs
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn parses_defaults_overrides_and_rejects_invalid_options() -> Result<()> {
        let defaults = DragDrop::parse(&Options::new())?;
        assert_eq!(defaults.action, Action::None);
        assert!(defaults.path.is_empty());
        assert!(!defaults.silent);
        assert!(!defaults.override_existing);
        assert!(!defaults.process_all_files);
        assert!(matches!(defaults.bounds, Bounds::Skin));

        let custom = DragDrop::parse(&opts(&[
            ("action", "copy"),
            ("path", "C:\\dest"),
            ("silent", "1"),
            ("overrideexisting", "1"),
            ("processallfiles", "1"),
            ("ondropaction", "[!Log \"$File$\"]"),
            ("onenteraction", "enter"),
            ("onoveraction", "over"),
            ("onleaveaction", "leave"),
            ("bounds", "10,20,30,40"),
        ]))?;
        assert_eq!(custom.action, Action::Copy);
        assert_eq!(custom.path, "C:\\dest");
        assert!(custom.silent);
        assert!(custom.override_existing);
        assert!(custom.process_all_files);
        assert_eq!(custom.on_drop, "[!Log \"$File$\"]");
        assert_eq!(custom.on_enter, "enter");
        assert_eq!(custom.on_over, "over");
        assert_eq!(custom.on_leave, "leave");
        assert!(matches!(custom.bounds, Bounds::Fixed(_)));

        let bools = DragDrop::parse(&opts(&[
            ("silent", " 2 "),
            ("overrideexisting", "-1"),
            ("processallfiles", "0"),
        ]))?;
        assert!(bools.silent);
        assert!(bools.override_existing);
        assert!(!bools.process_all_files);

        let fallback = DragDrop::parse(&opts(&[("action", "path"), ("ondroppedaction", "old")]))?;
        assert_eq!(fallback.on_drop, "old");

        let meter = DragDrop::parse(&opts(&[("bounds", "Target")]))?;
        assert!(matches!(meter.bounds, Bounds::Meter(name) if name == "Target"));

        assert!(DragDrop::parse(&opts(&[("action", "invalid")])).is_err());
        assert!(DragDrop::parse(&opts(&[("action", "move")])).is_err());
        assert!(DragDrop::parse(&opts(&[("action", "path"), ("bounds", "1,2,3")])).is_err());
        assert!(DragDrop::parse(&opts(&[("action", "path"), ("bounds", "1,2,3,4,5")])).is_err());
        Ok(())
    }

    #[test]
    fn file_tokens_match_rainmeter_and_aliases_replace_in_order() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("archive.tar.gz");
        std::fs::write(&file, b"x")?;
        let info = FileInfo::from_path(&file);
        assert_eq!(info.name, "archive.tar");
        assert_eq!(info.kind, "gz");
        assert!(!info.folder);
        assert_eq!(info.directory, temp.path().to_string_lossy());
        assert_eq!(info.file, file.to_string_lossy());

        let folder = temp.path().join("Photos");
        std::fs::create_dir(&folder)?;
        let info = FileInfo::from_path(&folder);
        assert_eq!(info.name, "Photos");
        assert_eq!(info.kind, "folder");
        assert!(info.folder);

        let extensionless = temp.path().join("README");
        std::fs::write(&extensionless, b"x")?;
        let info = FileInfo::from_path(&extensionless);
        assert_eq!(info.name, "README");
        assert_eq!(info.kind, "");

        let drop = DragDrop::parse(&Options::new())?;
        let info = FileInfo {
            file: "C:\\src\\hello.txt".into(),
            directory: "C:\\src".into(),
            name: "hello".into(),
            kind: "txt".into(),
            folder: false,
        };
        assert_eq!(
            drop.expand(
                "$Name$|$FileName$|$Type$|$FileType$|$Directory$|$FileDirectory$|$File$|$FilePath$|$FileNr$|$MouseX$|$MouseY$",
                &info,
                3,
                [120, 80],
            ),
            "hello|hello|txt|txt|C:\\src|C:\\src|C:\\src\\hello.txt|C:\\src\\hello.txt|3|120|80"
        );
        assert_eq!(drop.expand("$name$", &info, 1, [0, 0]), "$name$");
        Ok(())
    }

    #[test]
    fn bounds_resolve_skin_meter_and_fixed_formulas() -> Result<()> {
        let values = Readings::from([(
            "left".into(),
            Reading {
                value: 10.,
                ..Reading::default()
            },
        )]);
        let layers = vec![("Target".into(), [100., 50., 20., 30.])];
        let skin = [400., 300.];

        let whole = DragDrop::parse(&Options::new())?;
        assert!(whole.contains([0., 0.], &values, skin, &layers)?);
        assert!(whole.contains([400., 300.], &values, skin, &layers)?);
        assert!(!whole.contains([401., 300.], &values, skin, &layers)?);

        let meter = DragDrop::parse(&opts(&[("bounds", "target")]))?;
        assert!(meter.contains([100., 50.], &values, skin, &layers)?);
        assert!(meter.contains([120., 80.], &values, skin, &layers)?);
        assert!(!meter.contains([121., 80.], &values, skin, &layers)?);

        let fixed = DragDrop::parse(&opts(&[("bounds", "Left, 20, (2*10), (30+10)")]))?;
        assert!(fixed.contains([10., 20.], &values, skin, &layers)?);
        assert!(fixed.contains([30., 60.], &values, skin, &layers)?);
        assert!(!fixed.contains([31., 60.], &values, skin, &layers)?);

        let empty = DragDrop::parse(&opts(&[("bounds", "0,0,0,10")]))?;
        assert!(!empty.contains([0., 0.], &values, skin, &layers)?);
        Ok(())
    }

    #[test]
    fn copy_move_and_shortcut_operations_match_the_options() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        let source_dir = source.join("folder");
        std::fs::create_dir_all(&source_dir)?;
        let file = source_dir.join("note.txt");
        std::fs::write(&file, b"hello")?;
        let nested = source_dir.join("nested");
        std::fs::create_dir(&nested)?;
        std::fs::write(nested.join("deep.bin"), b"deep")?;

        let copy = DragDrop::parse(&opts(&[
            ("action", "copy"),
            ("path", temp.path().join("copy").to_str().unwrap()),
        ]))?;
        copy.perform_drop(
            &file,
            copy.destination(&FileInfo::from_path(&file)).as_deref(),
        )?;
        assert_eq!(std::fs::read(temp.path().join("copy/note.txt"))?, b"hello");

        std::fs::write(&file, b"changed")?;
        assert!(
            copy.perform_drop(
                &file,
                copy.destination(&FileInfo::from_path(&file)).as_deref()
            )
            .is_err()
        );
        let overwrite = DragDrop::parse(&opts(&[
            ("action", "copy"),
            ("path", temp.path().join("copy").to_str().unwrap()),
            ("overrideexisting", "1"),
        ]))?;
        overwrite.perform_drop(
            &file,
            overwrite
                .destination(&FileInfo::from_path(&file))
                .as_deref(),
        )?;
        assert_eq!(
            std::fs::read(temp.path().join("copy/note.txt"))?,
            b"changed"
        );

        let copy_dir = DragDrop::parse(&opts(&[
            ("action", "copy"),
            ("path", temp.path().join("folders").to_str().unwrap()),
            ("overrideexisting", "1"),
        ]))?;
        copy_dir.perform_drop(
            &source_dir,
            copy_dir
                .destination(&FileInfo::from_path(&source_dir))
                .as_deref(),
        )?;
        assert_eq!(
            std::fs::read(temp.path().join("folders/folder/nested/deep.bin"))?,
            b"deep"
        );

        let move_dir = DragDrop::parse(&opts(&[
            ("action", "move"),
            ("path", temp.path().join("moved").to_str().unwrap()),
        ]))?;
        move_dir.perform_drop(
            &source_dir,
            move_dir
                .destination(&FileInfo::from_path(&source_dir))
                .as_deref(),
        )?;
        assert!(!source_dir.exists());
        assert_eq!(
            std::fs::read(temp.path().join("moved/folder/note.txt"))?,
            b"changed"
        );

        let shortcut = DragDrop::parse(&opts(&[
            ("action", "shortcut"),
            ("path", temp.path().join("links").to_str().unwrap()),
        ]))?;
        let destination = shortcut
            .destination(&FileInfo::from_path(&file))
            .expect("destination");
        assert_eq!(destination.file_name().unwrap(), "note");
        shortcut.perform_drop(&file, Some(&destination))?;
        assert!(destination.is_file());
        Ok(())
    }

    #[test]
    fn delete_flags_match_rainmeter() {
        assert_eq!(delete_flags(false), FOF_ALLOWUNDO);
        assert_eq!(
            delete_flags(true),
            FOF_ALLOWUNDO | FOF_SILENT | FOF_NOCONFIRMATION | FOF_NOERRORUI
        );
    }
}
