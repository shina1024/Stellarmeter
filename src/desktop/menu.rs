use crate::{
    Widget,
    bang::{Bang, HostAction},
    cli::Flags,
    language,
    section::Target,
    skin::ContextEntry,
};
use anyhow::Result;
use gpui::{App, Context as GpuiContext, Window};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::WindowsAndMessaging::*,
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Skin,
    Custom,
    Selection,
}

const ID_OPEN_FOLDER: u32 = 1000;
const ID_EDIT_SKIN: u32 = 1001;
const ID_REFRESH: u32 = 1002;
const ID_REFRESH_ALL: u32 = 1003;
const ID_UNLOAD: u32 = 1004;
const ID_QUIT: u32 = 1005;
const ID_ZOOM_DEFAULT: u32 = 1100;
const ID_ZOOM_BASE: u32 = 1101;
const ID_ZOOM_CUSTOM: u32 = 1109;
const ID_DRAGGABLE: u32 = 1200;
const ID_SNAP_EDGES: u32 = 1201;
const ID_KEEP_ON_SCREEN: u32 = 1202;
const ID_AUTO_SELECT_SCREEN: u32 = 1203;
const ID_SELECT_ALL: u32 = 1300;
const ID_REFRESH_SELECTION: u32 = 1301;
const ID_UNLOAD_SELECTION: u32 = 1302;
const ID_VARIANT_BASE: u32 = 2000;
const ID_CUSTOM_BASE: u32 = 3000;
const ID_APP_MANAGE: u32 = 4000;
const ID_APP_DEBUG: u32 = 4001;
const ID_APP_ABOUT: u32 = 4002;
const ID_APP_HELP: u32 = 4003;
const ID_APP_REFRESH_ALL: u32 = 4004;
const ID_APP_EXIT: u32 = 4005;
const ID_LANGUAGE_BASE: u32 = 5000;
const ID_THEME_BASE: u32 = 5100;
const ZOOMS: [u16; 8] = [80, 90, 100, 110, 120, 130, 140, 150];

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

fn popup_flags() -> TRACK_POPUP_MENU_FLAGS {
    let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_LEFTALIGN;
    if language::is_rtl() {
        flags | TPM_LAYOUTRTL
    } else {
        flags
    }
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

fn append_toggle(menu: HMENU, id: u32, text: &str, checked: bool) -> Result<()> {
    append_item(menu, MF_STRING, id, text)?;
    if checked {
        // SAFETY: menu is live and id identifies the item just appended.
        unsafe {
            CheckMenuItem(menu, id, MF_CHECKED.0);
        }
    }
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

fn zoom_entries(current: u16, override_set: bool) -> Vec<(u32, String, bool)> {
    let mut entries = vec![(
        ID_ZOOM_DEFAULT,
        language::text(language::id::DEFAULT),
        !override_set,
    )];
    let standard = ZOOMS.contains(&current);
    if !standard && current < ZOOMS[0] {
        entries.push((ID_ZOOM_CUSTOM, format!("{current}%"), true));
    }
    for (index, percent) in ZOOMS.iter().copied().enumerate() {
        entries.push((
            ID_ZOOM_BASE + index as u32,
            format!("{percent}%"),
            percent == current,
        ));
        let next = ZOOMS.get(index + 1).copied().unwrap_or(u16::MAX);
        if !standard && current > percent && current < next {
            entries.push((ID_ZOOM_CUSTOM, format!("{current}%"), true));
        }
    }
    entries
}

fn build_menu(
    widget: &Widget,
    kind: Kind,
    entries: &[ContextEntry],
    variants: &[PathBuf],
    selected_count: usize,
) -> Result<Menu> {
    let top = Menu::new()?;
    if kind == Kind::Selection {
        let label = if selected_count == 1 {
            language::format(language::id::SKIN_SELECTED, &["1"])
        } else {
            language::format(language::id::SKINS_SELECTED, &[&selected_count.to_string()])
        };
        append_item(top.0, MF_STRING | MF_GRAYED, 0, &label)?;
        append_separator(top.0)?;
        append_item(
            top.0,
            MF_STRING,
            ID_SELECT_ALL,
            &language::text(language::id::SELECT_ALL_SKINS),
        )?;
        append_separator(top.0)?;
        append_item(
            top.0,
            MF_STRING,
            ID_REFRESH_SELECTION,
            &language::text(language::id::REFRESH_SELECTION),
        )?;
        append_item(
            top.0,
            MF_STRING,
            ID_UNLOAD_SELECTION,
            &language::text(language::id::UNLOAD_SELECTION),
        )?;
        return Ok(top);
    }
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
            append_item(
                top.0,
                MF_STRING | MF_GRAYED,
                0,
                &language::text(language::id::CUSTOM_SKIN_ACTIONS),
            )?;
            append_entries(top.0, entries)?;
        } else {
            let submenu = Menu::new()?;
            append_entries(submenu.0, entries)?;
            append_popup(
                top.0,
                submenu,
                &language::text(language::id::CUSTOM_SKIN_ACTIONS),
            )?;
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
        append_popup(top.0, submenu, &language::text(language::id::VARIANTS))?;
        append_separator(top.0)?;
    }

    let zoom_settings = crate::config::zoom_settings();
    let settings_menu = Menu::new()?;
    append_toggle(
        settings_menu.0,
        ID_DRAGGABLE,
        &language::text(language::id::DRAGGABLE),
        widget.presentation.draggable,
    )?;
    append_toggle(
        settings_menu.0,
        ID_SNAP_EDGES,
        &language::text(language::id::SNAP_TO_EDGES),
        widget.presentation.snap_edges,
    )?;
    append_toggle(
        settings_menu.0,
        ID_KEEP_ON_SCREEN,
        &language::text(language::id::KEEP_ON_SCREEN),
        widget.presentation.keep_on_screen,
    )?;
    append_toggle(
        settings_menu.0,
        ID_AUTO_SELECT_SCREEN,
        &language::text(language::id::AUTO_SELECT_MONITOR),
        widget.presentation.auto_select_screen,
    )?;
    append_separator(settings_menu.0)?;
    let zoom_menu = Menu::new()?;
    let current = (widget.presentation.zoom * 100.0).round() as u16;
    for (index, (id, label, checked)) in
        zoom_entries(current, widget.presentation.zoom_override.is_some())
            .into_iter()
            .enumerate()
    {
        if index == 1 {
            append_separator(zoom_menu.0)?;
        }
        append_item(zoom_menu.0, MF_STRING, id, &label)?;
        if checked {
            // SAFETY: zoom_menu is live and id identifies the item just appended.
            unsafe { CheckMenuItem(zoom_menu.0, id, MF_CHECKED.0) };
        }
    }
    // SAFETY: settings_menu is live; the returned count is the position of the next item.
    let zoom_position = unsafe { GetMenuItemCount(Some(settings_menu.0)) };
    append_popup(
        settings_menu.0,
        zoom_menu,
        &language::text(language::id::ZOOM),
    )?;
    if zoom_settings.force_default_zoom && zoom_position >= 0 {
        // SAFETY: settings_menu is live and zoom_position identifies the Zoom submenu.
        let _ = unsafe {
            EnableMenuItem(
                settings_menu.0,
                zoom_position as u32,
                MF_BYPOSITION | MF_GRAYED,
            )
        };
    }
    append_popup(
        top.0,
        settings_menu,
        &language::text(language::id::SETTINGS),
    )?;
    append_separator(top.0)?;

    append_item(
        top.0,
        MF_STRING,
        ID_EDIT_SKIN,
        &language::text(language::id::EDIT_SKIN),
    )?;
    append_item(
        top.0,
        MF_STRING,
        ID_REFRESH,
        &language::text(language::id::REFRESH_SKIN),
    )?;
    append_separator(top.0)?;
    append_item(
        top.0,
        MF_STRING,
        ID_UNLOAD,
        &language::text(language::id::UNLOAD_SKIN),
    )?;
    append_separator(top.0)?;
    let submenu = Menu::new()?;
    append_item(
        submenu.0,
        MF_STRING,
        ID_REFRESH_ALL,
        &language::text(language::id::REFRESH_ALL),
    )?;
    append_item(
        submenu.0,
        MF_STRING,
        ID_QUIT,
        &language::text(language::id::EXIT),
    )?;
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
    let entries = if kind == Kind::Selection {
        Vec::new()
    } else {
        match widget.skin.context_entries() {
            Ok(entries) => entries,
            Err(error) => {
                eprintln!("Context menu: {error:#}");
                return;
            }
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
    let selected_count = if kind == Kind::Selection {
        crate::desktop::selection::count(cx)
    } else {
        0
    };
    let menu = match build_menu(widget, kind, &entries, &variants, selected_count) {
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
    cx.spawn(async move |widget, cx| {
        // SAFETY: hwnd belongs to the live GPUI window; changing foreground is safe.
        let _ = unsafe { SetForegroundWindow(hwnd) };
        // SAFETY: menu is live and hwnd is live; TrackPopupMenu blocks until the user chooses or cancels.
        let command = unsafe {
            TrackPopupMenu(menu.0, popup_flags(), pos.x, pos.y, None, hwnd, None).0 as u32
        };
        // SAFETY: hwnd is live; WM_NULL is a harmless message used to finish menu tracking.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
        drop(menu);
        if command != 0 {
            let _ = widget.update_in(cx, |widget, window, cx| {
                execute_command(widget, command, &entries, &variants, window, cx);
            });
        }
    })
    .detach();
}

fn build_app_menu() -> Result<Menu> {
    let top = Menu::new()?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_MANAGE,
        &language::text(language::id::MANAGE),
    )?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_DEBUG,
        &language::text(language::id::DEBUG_MODE),
    )?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_ABOUT,
        &language::text(language::id::ABOUT_STELLARMETER),
    )?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_HELP,
        &language::text(language::id::HELP),
    )?;
    append_separator(top.0)?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_REFRESH_ALL,
        &language::text(language::id::REFRESH_ALL),
    )?;
    append_item(
        top.0,
        MF_STRING,
        ID_APP_EXIT,
        &language::text(language::id::EXIT),
    )?;
    Ok(top)
}

pub fn show_app_menu(owner: Option<isize>, flags: Flags, cx: &mut App) {
    let menu = match build_app_menu() {
        Ok(menu) => menu,
        Err(error) => {
            eprintln!("Application menu: {error:#}");
            return;
        }
    };
    let mut pos = POINT::default();
    // SAFETY: GetCursorPos writes the cursor position into the local POINT.
    if unsafe { GetCursorPos(&mut pos) }.is_err() {
        return;
    }
    let hwnd = owner
        .map(|hwnd| HWND(hwnd as *mut _))
        .filter(|hwnd| !hwnd.0.is_null())
        .or_else(|| {
            // SAFETY: GetForegroundWindow returns the current foreground window or null.
            let hwnd = unsafe { GetForegroundWindow() };
            (!hwnd.0.is_null()).then_some(hwnd)
        })
        .unwrap_or_else(|| {
            // SAFETY: GetDesktopWindow returns the desktop window handle.
            unsafe { GetDesktopWindow() }
        });
    cx.spawn(async move |cx| {
        // SAFETY: hwnd is live; making it foreground lets the popup menu dismiss correctly.
        let _ = unsafe { SetForegroundWindow(hwnd) };
        // SAFETY: menu is live and hwnd is live; TrackPopupMenu blocks until the user chooses or cancels.
        let command = unsafe {
            TrackPopupMenu(menu.0, popup_flags(), pos.x, pos.y, None, hwnd, None).0 as u32
        };
        // SAFETY: hwnd is live; WM_NULL is a harmless message used to finish menu tracking.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
        drop(menu);
        if command != 0 {
            cx.update(|cx| execute_app_command(command, flags, cx));
        }
    })
    .detach();
}

pub fn choose_language(
    owner: isize,
    current: u32,
    languages: &[language::LanguageInfo],
) -> Option<u32> {
    let entries = languages
        .iter()
        .enumerate()
        .map(|(index, language)| {
            (
                ID_LANGUAGE_BASE + index as u32,
                language.name.clone(),
                language.lcid == current,
            )
        })
        .collect::<Vec<_>>();
    let command = choose_popup(owner, &entries)?;
    let index = command.checked_sub(ID_LANGUAGE_BASE)? as usize;
    languages.get(index).map(|language| language.lcid)
}

pub fn choose_theme(owner: isize, current: u32) -> Option<u32> {
    let entries = [
        language::text(language::id::AUTO),
        language::text(language::id::LIGHT),
        language::text(language::id::DARK),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, name)| (ID_THEME_BASE + index as u32, name, index as u32 == current))
    .collect::<Vec<_>>();
    let command = choose_popup(owner, &entries)?;
    let index = command.checked_sub(ID_THEME_BASE)?;
    (index < 3).then_some(index)
}

fn choose_popup(owner: isize, entries: &[(u32, String, bool)]) -> Option<u32> {
    let hwnd = HWND(owner as *mut _);
    if hwnd.0.is_null() || entries.is_empty() {
        return None;
    }
    let menu = Menu::new().ok()?;
    for (id, name, checked) in entries {
        append_toggle(menu.0, *id, name, *checked).ok()?;
    }
    let mut pos = POINT::default();
    // SAFETY: GetCursorPos writes the cursor position into the local POINT.
    if unsafe { GetCursorPos(&mut pos) }.is_err() {
        return None;
    }
    // SAFETY: hwnd belongs to the live Manager window; making it foreground lets the popup menu dismiss correctly.
    let _ = unsafe { SetForegroundWindow(hwnd) };
    // SAFETY: menu and hwnd are live; TrackPopupMenu blocks until the user chooses or cancels.
    let command =
        unsafe { TrackPopupMenu(menu.0, popup_flags(), pos.x, pos.y, None, hwnd, None).0 as u32 };
    // SAFETY: hwnd is live; WM_NULL is a harmless message used to finish menu tracking.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    (command != 0).then_some(command)
}

fn execute_app_command(command: u32, flags: Flags, cx: &mut App) {
    match command {
        ID_APP_MANAGE => crate::manager::open(None, flags, cx),
        ID_APP_DEBUG => crate::debug::open_debug(None, None, cx),
        ID_APP_ABOUT => crate::debug::open_about(cx),
        ID_APP_HELP => cx.open_url("https://docs.rainmeter.net/manual/"),
        ID_APP_REFRESH_ALL => crate::host::refresh_all(cx),
        ID_APP_EXIT => crate::host::quit(cx),
        _ => {}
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
        ID_EDIT_SKIN => crate::launch::open_editor(&widget.path),
        ID_REFRESH => widget.run_action("rainmeter", "[!Refresh]", window, cx),
        ID_REFRESH_ALL => widget.run_action("rainmeter", "[!RefreshApp]", window, cx),
        ID_UNLOAD => widget.run_action("rainmeter", "[!DeactivateConfig]", window, cx),
        ID_QUIT => widget.run_action("rainmeter", "[!Quit]", window, cx),
        ID_DRAGGABLE => widget.run_action("rainmeter", "[!Draggable -1]", window, cx),
        ID_SNAP_EDGES => widget.run_action("rainmeter", "[!SnapEdges -1]", window, cx),
        ID_KEEP_ON_SCREEN => widget.run_action("rainmeter", "[!KeepOnScreen -1]", window, cx),
        ID_AUTO_SELECT_SCREEN => {
            widget.run_action("rainmeter", "[!AutoSelectScreen -1]", window, cx)
        }
        ID_SELECT_ALL => {
            if crate::desktop::selection::select_all(cx) {
                crate::desktop::selection::refresh_windows(cx);
            }
        }
        ID_REFRESH_SELECTION => {
            let actions = selected_actions(cx, Bang::Refresh);
            widget.post(actions, window, crate::desktop::selection::app_mut(cx));
        }
        ID_UNLOAD_SELECTION => {
            let actions = selected_actions(cx, Bang::Close);
            widget.post(actions, window, crate::desktop::selection::app_mut(cx));
        }
        ID_ZOOM_DEFAULT => widget.run_action("rainmeter", "[!SetZoomFactor Default]", window, cx),
        id if (ID_ZOOM_BASE..ID_ZOOM_BASE + ZOOMS.len() as u32).contains(&id) => {
            let percent = ZOOMS[(id - ID_ZOOM_BASE) as usize];
            let factor = crate::ini::zoom_factor_text(percent as f32 / 100.0);
            let action = format!("[!SetZoomFactor {factor}]");
            widget.run_action("rainmeter", &action, window, cx);
        }
        ID_ZOOM_CUSTOM => {}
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

fn selected_actions(cx: &GpuiContext<Widget>, bang: Bang) -> Vec<HostAction> {
    crate::desktop::selection::selected_paths(cx)
        .into_iter()
        .map(|path| HostAction::Send(Target::Path(path), Box::new(bang.clone())))
        .collect()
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

    #[test]
    fn zoom_menu_marks_default_standard_and_custom_entries() {
        let entries = zoom_entries(100, false);
        assert_eq!(
            entries[0],
            (ID_ZOOM_DEFAULT, language::text(language::id::DEFAULT), true)
        );
        assert_eq!(entries[3], (ID_ZOOM_BASE + 2, "100%".into(), true));
        assert_eq!(entries.len(), 1 + ZOOMS.len());

        let entries = zoom_entries(125, true);
        assert_eq!(
            entries[0],
            (
                ID_ZOOM_DEFAULT,
                language::text(language::id::DEFAULT),
                false
            )
        );
        let custom = entries
            .iter()
            .position(|(id, _, _)| *id == ID_ZOOM_CUSTOM)
            .expect("custom entry");
        assert_eq!(entries[custom], (ID_ZOOM_CUSTOM, "125%".into(), true));
        assert_eq!(entries[custom - 1].1, "120%");
        assert_eq!(entries[custom + 1].1, "130%");
        assert_eq!(entries.len(), 1 + ZOOMS.len() + 1);

        let low = zoom_entries(50, false);
        assert_eq!(low[1], (ID_ZOOM_CUSTOM, "50%".into(), true));
        assert_eq!(low[2].1, "80%");
        let high = zoom_entries(200, true);
        assert_eq!(high.last(), Some(&(ID_ZOOM_CUSTOM, "200%".into(), true)));
        assert_eq!(high[high.len() - 2].1, "150%");
    }
}
