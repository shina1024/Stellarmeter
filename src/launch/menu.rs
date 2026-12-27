use crate::displays::Area;
use anyhow::{Context, Result, ensure};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO, DefSubclassProc, IContextMenu,
                IContextMenu2, IContextMenu3, IShellItem, RemoveWindowSubclass,
                SHCreateItemFromParsingName, SetWindowSubclass,
            },
            WindowsAndMessaging::{
                CreatePopupMenu, DestroyMenu, GetCursorPos, HMENU, PostMessageW, SW_SHOWNORMAL,
                SetForegroundWindow, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON,
                TrackPopupMenuEx, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
                WM_NULL,
            },
        },
    },
    core::{HSTRING, Interface, PCSTR},
};

const MENU_SUBCLASS_ID: usize = 0x5354_4D4E;
const FIRST_COMMAND: u32 = 1;
const LAST_COMMAND: u32 = 0x7FFF;

struct MenuState {
    menu2: Option<IContextMenu2>,
    menu3: Option<IContextMenu3>,
}

unsafe extern "system" fn menu_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if data != 0
        && matches!(
            msg,
            WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
        )
    {
        // SAFETY: data points to the live MenuState on this UI thread during TrackPopupMenuEx.
        let state = unsafe { &*(data as *const MenuState) };
        if let Some(menu) = &state.menu3 {
            let mut result = LRESULT(0);
            // SAFETY: menu is a live COM interface and the message arguments came from Windows.
            if unsafe { menu.HandleMenuMsg2(msg, wparam, lparam, Some(&mut result)) }.is_ok() {
                return result;
            }
        }
        if let Some(menu) = &state.menu2 {
            // SAFETY: menu is a live COM interface and the message arguments came from Windows.
            if unsafe { menu.HandleMenuMsg(msg, wparam, lparam) }.is_ok() {
                return LRESULT(0);
            }
        }
    }
    // SAFETY: forwards the message to the previous procedure for this live window.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

fn menu_position(area: Area) -> Result<(i32, i32)> {
    let mut cursor = POINT::default();
    // SAFETY: GetCursorPos writes the cursor position into the local POINT.
    unsafe { GetCursorPos(&mut cursor)? };
    let inside = cursor.x >= area.x
        && cursor.x < area.x.saturating_add(area.w)
        && cursor.y >= area.y
        && cursor.y < area.y.saturating_add(area.h);
    Ok(if inside {
        (cursor.x, cursor.y)
    } else {
        (area.x, area.y)
    })
}

fn item_menu(path: &Path) -> Result<IContextMenu> {
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: name lives through the call and COM is initialized on this thread.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&name, None) }?;
    // SAFETY: item is a live shell item and BHID_SFUIObject requests its context menu handler.
    let menu: IContextMenu = unsafe { item.BindToHandler(None, &BHID_SFUIObject) }?;
    Ok(menu)
}

pub(crate) fn drive_verb(letter: char, eject: bool) -> Result<()> {
    let _com = crate::com::Com::enter_sta()?;
    let root = format!("{letter}:\\");
    let menu = item_menu(Path::new(&root)).map_err(|error| anyhow::anyhow!("{error:#}"))?;
    let info = CMINVOKECOMMANDINFO {
        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
        lpVerb: if eject {
            PCSTR(c"Eject".as_ptr().cast())
        } else {
            PCSTR(c"open".as_ptr().cast())
        },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the verb is a static C string and the shell interface stays in its COM apartment.
    unsafe { menu.InvokeCommand(&info) }.map_err(|error| anyhow::anyhow!("{error}"))
}

pub(super) fn show(path: &Path, hwnd: HWND, area: Area) -> Result<()> {
    let _com = crate::com::Com::enter_sta()?;
    let (x, y) = menu_position(area)?;
    let menu = item_menu(path)?;
    // SAFETY: CreatePopupMenu takes no pointers and returns a new menu handle.
    let hmenu = unsafe { CreatePopupMenu() }?;
    let result = track_and_invoke(&menu, hmenu, hwnd, x, y);
    // SAFETY: hmenu was created by CreatePopupMenu and is no longer referenced.
    let _ = unsafe { DestroyMenu(hmenu) };
    result
}

fn track_and_invoke(menu: &IContextMenu, hmenu: HMENU, hwnd: HWND, x: i32, y: i32) -> Result<()> {
    // SAFETY: menu and hmenu are live and the command range is within the documented limits.
    let inserted =
        unsafe { menu.QueryContextMenu(hmenu, 0, FIRST_COMMAND, LAST_COMMAND, CMF_NORMAL) };
    inserted.ok().context("shell context menu query failed")?;
    let menu3 = menu.cast::<IContextMenu3>().ok();
    let menu2 = menu.cast::<IContextMenu2>().ok();
    let mut state = MenuState { menu2, menu3 };
    let data = std::ptr::from_mut(&mut state) as usize;
    // SAFETY: hwnd is live on this UI thread and state remains alive until TrackPopupMenuEx returns.
    let installed = unsafe { SetWindowSubclass(hwnd, Some(menu_proc), MENU_SUBCLASS_ID, data) };
    ensure!(
        installed.as_bool(),
        "failed to install context menu handler"
    );
    // SAFETY: hwnd belongs to the live GPUI window and TrackPopupMenuEx blocks until dismissal.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    let flags = TPM_RETURNCMD.0 | TPM_NONOTIFY.0 | TPM_RIGHTBUTTON.0 | TPM_LEFTALIGN.0;
    // SAFETY: hmenu is a live popup menu and hwnd is the live owner window.
    let command = unsafe { TrackPopupMenuEx(hmenu, flags, x, y, hwnd, None) }.0;
    // SAFETY: removes the temporary subclass installed above for this window.
    let _ = unsafe { RemoveWindowSubclass(hwnd, Some(menu_proc), MENU_SUBCLASS_ID) };
    // SAFETY: hwnd is live and WM_NULL is a harmless message that wakes the owner loop.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
    if command == 0 {
        return Ok(());
    }
    let offset = command - FIRST_COMMAND as i32;
    ensure!(offset >= 0, "invalid shell context menu command");
    let info = CMINVOKECOMMANDINFO {
        cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
        fMask: 0,
        hwnd,
        lpVerb: PCSTR(offset as usize as *const u8),
        lpParameters: PCSTR::null(),
        lpDirectory: PCSTR::null(),
        nShow: SW_SHOWNORMAL.0,
        dwHotKey: 0,
        hIcon: HANDLE::default(),
    };
    // SAFETY: info is initialized and lpVerb carries the command offset returned by the menu.
    unsafe { menu.InvokeCommand(&info) }?;
    Ok(())
}
