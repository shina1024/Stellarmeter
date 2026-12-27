mod menu;
pub(crate) use menu::drive_verb;

use anyhow::{Context, Result, ensure};
use gpui::App;
use std::{
    mem::size_of,
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::UI::{
        Shell::{
            SEE_MASK_DOENVSUBST, SEE_MASK_FLAG_NO_UI, SHELLEXECUTEINFOW, SHOP_FILEPATH,
            SHObjectProperties, ShellExecuteExW,
        },
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
    core::{HSTRING, PCWSTR},
};

pub fn open(args: &[String], skin: &Path, cx: &App) -> Result<()> {
    let (target, params) = args.split_first().context("empty external action")?;
    let dir = skin.parent().context("missing skin folder")?;
    ensure!(!target.is_empty(), "empty target");
    if target.starts_with("http://") || target.starts_with("https://") {
        ensure!(params.is_empty(), "unexpected URL parameters");
        cx.open_url(url::Url::parse(target)?.as_str());
    } else if Path::new(target).file_name().is_some_and(|name| {
        name.to_string_lossy()
            .eq_ignore_ascii_case("RestartRainmeter.exe")
    }) {
        crate::restart::spawn()?;
        cx.spawn(async move |cx| {
            cx.update(crate::host::quit);
        })
        .detach();
    } else if params.is_empty() && target.to_ascii_lowercase().ends_with(".ini") {
        let path = Path::new(target);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            dir.join(path)
        };
        open_editor(&path);
    } else if target.to_ascii_lowercase().ends_with(".exe") {
        Command::new(target).args(params).current_dir(dir).spawn()?;
    } else {
        ensure!(params.is_empty(), "arguments require an executable");
        let path = if target.ends_with(':') {
            dir.join(format!("{target}\\"))
        } else {
            dir.join(target)
        };
        cx.open_with_system(&path);
    }
    Ok(())
}

pub fn open_editor(path: &Path) {
    let editor = crate::config::config_editor();
    let verb = wide("open");
    let file = wide(&editor);
    let parameters = wide(&format!("\"{}\"", editor_path(path)));
    let directory = Path::new(&editor)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| wide(&parent.to_string_lossy()));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_DOENVSUBST | SEE_MASK_FLAG_NO_UI,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        lpDirectory: directory
            .as_ref()
            .map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: all referenced UTF-16 buffers remain live for the synchronous call.
    if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
        eprintln!("ConfigEditor {editor}: {error:#}");
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn editor_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(path) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{path}")
    } else if let Some(path) = raw.strip_prefix(r"\\?\") {
        path.to_owned()
    } else {
        raw.into_owned()
    }
}

pub fn properties(path: &Path) -> Result<()> {
    let _com = crate::com::Com::enter()?;
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: The UTF-16 path lives through the synchronous SHObjectProperties call.
    let shown = unsafe { SHObjectProperties(None, SHOP_FILEPATH, &file, PCWSTR::null()) };
    ensure!(
        shown.as_bool(),
        "failed to show properties for {}",
        path.display()
    );
    Ok(())
}

pub fn resolve(target: &str, skin: &Path) -> Result<PathBuf> {
    let dir = skin.parent().context("missing skin folder")?;
    let path = Path::new(target);
    Ok(if path.is_absolute() {
        path.to_path_buf()
    } else {
        dir.join(path)
    })
}

pub fn context_menu(
    path: &Path,
    hwnd: windows::Win32::Foundation::HWND,
    area: crate::displays::Area,
) -> Result<()> {
    menu::show(path, hwnd, area)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_path_removes_verbatim_prefixes() {
        assert_eq!(
            editor_path(Path::new(r"\\?\C:\Skins\Clock.ini")),
            r"C:\Skins\Clock.ini"
        );
        assert_eq!(
            editor_path(Path::new(r"\\?\UNC\server\share\Clock.ini")),
            r"\\server\share\Clock.ini"
        );
        assert_eq!(
            editor_path(Path::new(r"C:\Skins\Clock.ini")),
            r"C:\Skins\Clock.ini"
        );
    }
}
