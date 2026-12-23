use crate::{Widget, skin::ContextEntry};
use anyhow::Result;
use gpui::{Context as GpuiContext, Window};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::{LPARAM, POINT, WPARAM},
        UI::WindowsAndMessaging::*,
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Skin,
    Custom,
}

const ID_OPEN_FOLDER: u32 = 1000;
const ID_EDIT_SKIN: u32 = 1001;
const ID_REFRESH: u32 = 1002;
const ID_REFRESH_ALL: u32 = 1003;
const ID_UNLOAD: u32 = 1004;
const ID_QUIT: u32 = 1005;
const ID_VARIANT_BASE: u32 = 2000;
const ID_CUSTOM_BASE: u32 = 3000;

struct Menu(HMENU);

impl Menu {
    fn new() -> Result<Self> {
        // SAFETY: CreatePopupMenu takes no arguments and returns a new menu or null.
        let menu = unsafe { CreatePopupMenu()? };
        Ok(Self(menu))
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: self.0 was created by CreatePopupMenu and is not owned by a parent menu.
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn append_item(menu: HMENU, flags: MENU_ITEM_FLAGS, id: u32, text: &str) -> Result<()> {
    let text = wide(text);
    // SAFETY: menu is live and text is NUL-terminated for the duration of the call.
    unsafe { AppendMenuW(menu, flags, id as usize, PCWSTR(text.as_ptr()))? };
    Ok(())
}

fn append_separator(menu: HMENU) -> Result<()> {
    // SAFETY: menu is live; separator items ignore the id and text arguments.
    unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null())? };
    Ok(())
}

fn append_popup(parent: HMENU, submenu: Menu, title: &str) -> Result<()> {
    let text = wide(title);
    // SAFETY: both handles are live; the parent takes ownership of the popup on success.
    unsafe {
        AppendMenuW(
            parent,
            MF_POPUP,
            submenu.0.0 as usize,
            PCWSTR(text.as_ptr()),
        )?
    };
    std::mem::forget(submenu);
    Ok(())
}

fn append_entries(menu: HMENU, entries: &[ContextEntry]) -> Result<()> {
    for (index, entry) in entries.iter().enumerate() {
        if entry.separator {
            append_separator(menu)?;
        } else {
            append_item(menu, MF_STRING, ID_CUSTOM_BASE + index as u32, &entry.title)?;
        }
    }
    Ok(())
}

fn build_menu(
    widget: &Widget,
    kind: Kind,
    entries: &[ContextEntry],
    variants: &[PathBuf],
) -> Result<Menu> {
    let top = Menu::new()?;
    if kind == Kind::Custom {
        append_entries(top.0, entries)?;
        return Ok(top);
    }

    let folder = widget
        .skin
        .ini
        .variable("currentconfig")
        .filter(|name| !name.is_empty())
        .unwrap_or("Skin");
    append_item(top.0, MF_STRING, ID_OPEN_FOLDER, folder)?;
    append_separator(top.0)?;

    if !entries.is_empty() {
        if entries.len() <= 3 {
            append_item(top.0, MF_STRING | MF_GRAYED, 0, "Custom skin actions")?;
            append_entries(top.0, entries)?;
        } else {
            let submenu = Menu::new()?;
            append_entries(submenu.0, entries)?;
            append_popup(top.0, submenu, "Custom skin actions")?;
        }
        append_separator(top.0)?;
    }

    if !variants.is_empty() {
        let current = widget.skin.ini.variable("currentfile").unwrap_or("");
        let submenu = Menu::new()?;
        for (index, path) in variants.iter().enumerate() {
            let id = ID_VARIANT_BASE + index as u32;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            append_item(submenu.0, MF_STRING, id, &name)?;
            if is_current(path, current) {
                // SAFETY: submenu is live and id identifies the item just appended.
                unsafe { CheckMenuItem(submenu.0, id, MF_CHECKED.0) };
            }
        }
        append_popup(top.0, submenu, "Variants")?;
        append_separator(top.0)?;
    }

    append_item(top.0, MF_STRING, ID_EDIT_SKIN, "Edit skin")?;
    append_item(top.0, MF_STRING, ID_REFRESH, "Refresh skin")?;
    append_separator(top.0)?;
    append_item(top.0, MF_STRING, ID_UNLOAD, "Unload skin")?;
    append_separator(top.0)?;
    let submenu = Menu::new()?;
    append_item(submenu.0, MF_STRING, ID_REFRESH_ALL, "Refresh all")?;
    append_item(submenu.0, MF_STRING, ID_QUIT, "Exit")?;
    append_popup(top.0, submenu, "Rainmeter")?;
    Ok(top)
}

fn is_current(path: &Path, current: &str) -> bool {
    path.file_name()
        .is_some_and(|name| crate::config::same_name(&name.to_string_lossy(), current))
}

fn variants(widget: &Widget) -> Vec<PathBuf> {
    let Some(library) = widget.skin.ini.library() else {
        return Vec::new();
    };
    let Some(config) = widget.skin.ini.variable("currentconfig") else {
        return Vec::new();
    };
    crate::config::variants(library, config).unwrap_or_default()
}

pub fn show_skin_menu(
    widget: &mut Widget,
    kind: Kind,
    window: &mut Window,
    cx: &mut GpuiContext<Widget>,
) {
    let entries = match widget.skin.context_entries() {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("Context menu: {error:#}");
            return;
        }
    };
    if kind == Kind::Custom && entries.is_empty() {
        return;
    }
    let variants = if kind == Kind::Skin {
        variants(widget)
    } else {
        Vec::new()
    };
    let menu = match build_menu(widget, kind, &entries, &variants) {
        Ok(menu) => menu,
        Err(error) => {
            eprintln!("Context menu: {error:#}");
            return;
        }
    };
    let Ok(hwnd) = crate::desktop::handle(window) else {
        return;
    };
    let mut pos = POINT::default();
    // SAFETY: GetCursorPos writes the cursor position into the local POINT.
    if unsafe { GetCursorPos(&mut pos) }.is_err() {
        return;
    }
    // SAFETY: hwnd belongs to the live GPUI window; changing foreground is safe.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: menu is live and hwnd is live; TrackPopupMenu blocks until the user chooses or cancels.
    let command = unsafe {
        TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN,
            pos.x,
            pos.y,
            None,
            hwnd,
            None,
        )
        .0 as u32
    };
    // SAFETY: hwnd is live; WM_NULL is a harmless message used to finish menu tracking.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    drop(menu);
    if command != 0 {
        execute_command(widget, command, &entries, &variants, window, cx);
    }
}

fn execute_command(
    widget: &mut Widget,
    command: u32,
    entries: &[ContextEntry],
    variants: &[PathBuf],
    window: &mut Window,
    cx: &mut GpuiContext<Widget>,
) {
    match command {
        ID_OPEN_FOLDER => {
            if let Some(folder) = widget.path.parent() {
                cx.open_with_system(folder);
            }
        }
        ID_EDIT_SKIN => cx.open_with_system(&widget.path),
        ID_REFRESH => widget.run_action("rainmeter", "[!Refresh]", window, cx),
        ID_REFRESH_ALL => widget.run_action("rainmeter", "[!RefreshApp]", window, cx),
        ID_UNLOAD => widget.run_action("rainmeter", "[!DeactivateConfig]", window, cx),
        ID_QUIT => widget.run_action("rainmeter", "[!Quit]", window, cx),
        id if id >= ID_VARIANT_BASE => {
            let index = (id - ID_VARIANT_BASE) as usize;
            if let Some(file) = variants.get(index).and_then(|path| path.file_name()) {
                let file = file.to_string_lossy();
                let config = widget
                    .skin
                    .ini
                    .variable("currentconfig")
                    .unwrap_or_default();
                let action = format!("[!ActivateConfig \"{config}\" \"{file}\"]");
                widget.run_action("rainmeter", &action, window, cx);
            }
        }
        id if id >= ID_CUSTOM_BASE => {
            let index = (id - ID_CUSTOM_BASE) as usize;
            if let Some(ContextEntry {
                action,
                separator: false,
                ..
            }) = entries.get(index)
            {
                let action = action.clone();
                widget.run_action("rainmeter", &action, window, cx);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_variant_matches_case_insensitively() {
        assert!(is_current(
            Path::new(r"C:\Skins\Clock\Clock.ini"),
            "clock.INI"
        ));
        assert!(!is_current(
            Path::new(r"C:\Skins\Clock\Clock.ini"),
            "Other.ini"
        ));
        assert!(!is_current(Path::new(r"C:\Skins\Clock"), ""));
    }
}
