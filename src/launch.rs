mod menu;

use anyhow::{Context, Result, ensure};
use gpui::App;
use std::{
    path::{Path, PathBuf},
    process::Command,
};
use windows::{
    Win32::UI::Shell::{SHOP_FILEPATH, SHObjectProperties},
    core::{HSTRING, PCWSTR},
};

pub fn open(args: &[String], skin: &Path, cx: &App) -> Result<()> {
    let (target, params) = args.split_first().context("empty external action")?;
    let dir = skin.parent().context("missing skin folder")?;
    ensure!(!target.is_empty(), "empty target");
    if target.starts_with("http://") || target.starts_with("https://") {
        ensure!(params.is_empty(), "unexpected URL parameters");
        cx.open_url(url::Url::parse(target)?.as_str());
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
