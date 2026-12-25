use crate::{cli::Flags, config};
use anyhow::{Result, ensure};
use gpui::App;
use std::{
    collections::VecDeque,
    mem::size_of,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, AtomicIsize, Ordering},
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, IDI_APPLICATION, LoadIconW,
                RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU,
                WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSEXW,
            },
        },
    },
    core::{PCWSTR, w},
};

const TRAY_CLASS: PCWSTR = w!("StellarmeterTrayWindow");
const TRAY_TITLE: PCWSTR = w!("Stellarmeter");
const TRAY_ID: u32 = 1;
const CALLBACK_MESSAGE: u32 = WM_APP + 1;

static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
static ENABLED: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Click {
    Manage,
    Menu,
}

enum Event {
    Manage,
    Menu(isize),
}

fn queue() -> &'static Mutex<VecDeque<Event>> {
    static QUEUE: OnceLock<Mutex<VecDeque<Event>>> = OnceLock::new();
    QUEUE.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn click_action(lparam: u32) -> Option<Click> {
    match lparam {
        WM_LBUTTONUP => Some(Click::Manage),
        WM_RBUTTONUP | WM_CONTEXTMENU => Some(Click::Menu),
        _ => None,
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == CALLBACK_MESSAGE {
        if let Some(click) = click_action(lparam.0 as u32) {
            let event = match click {
                Click::Manage => Event::Manage,
                Click::Menu => Event::Menu(hwnd.0 as isize),
            };
            queue()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push_back(event);
        }
        return LRESULT(0);
    }
    if message == WM_CLOSE {
        let _ = set_enabled_for(hwnd, false);
        // SAFETY: hwnd is the hidden tray window currently receiving this message.
        let _ = unsafe { DestroyWindow(hwnd) };
        return LRESULT(0);
    }
    // SAFETY: unhandled messages are forwarded to the default window procedure.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn create_window() -> Result<HWND> {
    // SAFETY: GetModuleHandleW returns the current executable module when given NULL.
    let module = unsafe { GetModuleHandleW(None) }?;
    let instance = HINSTANCE(module.0);
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default();
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        hIcon: icon,
        lpszClassName: TRAY_CLASS,
        ..Default::default()
    };
    // SAFETY: class and its wide strings remain live for the duration of registration.
    let _ = unsafe { RegisterClassExW(&class) };
    // SAFETY: the class is registered and the hidden window retains no caller-owned state.
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            TRAY_CLASS,
            TRAY_TITLE,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }?;
    Ok(hwnd)
}

fn notify_data(hwnd: HWND) -> Result<NOTIFYICONDATAW> {
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION) }?;
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: CALLBACK_MESSAGE,
        hIcon: icon,
        ..Default::default()
    };
    for (slot, unit) in data.szTip.iter_mut().zip("Stellarmeter".encode_utf16()) {
        *slot = unit;
    }
    Ok(data)
}

fn set_enabled_for(hwnd: HWND, enabled: bool) -> Result<()> {
    if enabled == ENABLED.load(Ordering::Relaxed) {
        return Ok(());
    }
    let data = notify_data(hwnd)?;
    let (message, description) = if enabled {
        (NIM_ADD, "add")
    } else {
        (NIM_DELETE, "remove")
    };
    // SAFETY: data describes the live hidden window and remains valid for the call.
    let success = unsafe { Shell_NotifyIconW(message, &data) }.as_bool();
    ensure!(success, "failed to {description} tray icon");
    ENABLED.store(enabled, Ordering::Relaxed);
    Ok(())
}

pub fn install(cx: &mut App, flags: Flags) {
    match create_window() {
        Ok(hwnd) => {
            TRAY_HWND.store(hwnd.0 as isize, Ordering::Relaxed);
            set_enabled(config::GlobalSettings::load().tray_icon);
        }
        Err(error) => eprintln!("TrayIcon: {error:#}"),
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            cx.update(|cx| poll(cx, flags));
        }
    })
    .detach();
}

pub fn set_enabled(enabled: bool) {
    let raw = TRAY_HWND.load(Ordering::Relaxed);
    if raw == 0 {
        return;
    }
    if let Err(error) = set_enabled_for(HWND(raw as *mut _), enabled) {
        eprintln!("TrayIcon: {error:#}");
    }
}

fn poll(cx: &mut App, flags: Flags) {
    let events: Vec<_> = queue()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .drain(..)
        .collect();
    for event in events {
        match event {
            Event::Manage => crate::manager::open(None, flags, cx),
            Event::Menu(owner) => crate::desktop::menu::show_app_menu(Some(owner), flags, cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_clicks_map_to_manage_and_context_menu() {
        assert_eq!(click_action(WM_LBUTTONUP), Some(Click::Manage));
        assert_eq!(click_action(WM_RBUTTONUP), Some(Click::Menu));
        assert_eq!(click_action(WM_CONTEXTMENU), Some(Click::Menu));
        assert_eq!(click_action(0), None);
    }
}
