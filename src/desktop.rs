mod tooltip;
pub use tooltip::Tooltips;
pub(crate) mod keys;
pub(crate) mod menu;
pub(crate) mod mouse_capture;
pub(crate) mod occlusion;
mod presentation;
pub(crate) mod wallpaper;
use anyhow::{Context, Result, bail};
use gpui::Window;
pub use mouse_capture::{CaptureResult, MouseCapture};
pub use presentation::Presentation;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    },
    Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONULL, MonitorFromRect},
    UI::WindowsAndMessaging::*,
};

pub(crate) fn handle(window: &Window) -> Result<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
        bail!("Windows required")
    };
    Ok(HWND(raw.hwnd.get() as *mut _))
}

fn position_file(path: &Path) -> Result<PathBuf> {
    let mut hash = DefaultHasher::new();
    path.canonicalize()?.hash(&mut hash);
    Ok(crate::config::settings()
        .context("LOCALAPPDATA missing")?
        .join(format!("{:016x}.pos", hash.finish())))
}

fn restore(file: &Path) -> Option<(i32, i32)> {
    let data = fs::read_to_string(file).ok()?;
    let (x, y) = data.trim().split_once(',')?;
    let (x, y) = (x.parse::<i32>().ok()?, y.parse::<i32>().ok()?);
    let rect = RECT {
        left: x,
        top: y,
        right: x.checked_add(48)?,
        bottom: y.checked_add(32)?,
    };
    // SAFETY: MonitorFromRect reads this initialized local rectangle synchronously.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
    (!monitor.is_invalid()).then_some((x, y))
}

pub fn setup(
    window: &Window,
    path: &Path,
    state: &mut Presentation,
    position: Option<(i32, i32)>,
) -> Result<PathBuf> {
    let hwnd = handle(window)?;
    let file = position_file(path)?;
    let position = position.or_else(|| restore(&file));
    let (x, y) = position.unwrap_or_default();
    let mut flags = SWP_NOSIZE | SWP_NOACTIVATE;
    if position.is_none() {
        flags |= SWP_NOMOVE;
    }
    let z = if state.z < 0 {
        HWND_BOTTOM
    } else {
        HWND_NOTOPMOST
    };
    state.attach(hwnd)?;
    // SAFETY: the window is live on this UI thread and DWM copies each
    // four-byte attribute during the call. Older Windows versions may reject it.
    unsafe {
        for (attribute, value) in [
            (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32),
            (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
            (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32),
        ] {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attribute,
                std::ptr::from_ref(&value).cast(),
                size_of::<u32>() as u32,
            );
        }
        SetWindowPos(hwnd, Some(z), x, y, 0, 0, flags)?;
    }
    Ok(file)
}

pub fn move_to(window: &Window, x: i32, y: i32) -> Result<()> {
    let hwnd = handle(window)?;
    let client = bounds(window)?;
    let frame = frame_bounds(window)?;
    let x = x.saturating_sub(client.x - frame.x);
    let y = y.saturating_sub(client.y - frame.y);
    // SAFETY: this live HWND is borrowed from the current UI thread and the other arguments are values.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
        )?
    };
    Ok(())
}

pub fn bounds(window: &Window) -> Result<crate::displays::Area> {
    let hwnd = handle(window)?;
    let mut origin = POINT::default();
    let mut rect = RECT::default();
    // SAFETY: both output buffers are writable during the calls on the window's UI thread.
    unsafe {
        GetClientRect(hwnd, &mut rect)?;
        ClientToScreen(hwnd, &mut origin).ok()?;
    }
    Ok(crate::displays::Area {
        x: origin.x,
        y: origin.y,
        w: rect.right,
        h: rect.bottom,
    })
}

pub fn frame_bounds(window: &Window) -> Result<crate::displays::Area> {
    let hwnd = handle(window)?;
    let mut bounds = RECT::default();
    // SAFETY: the handle is borrowed from this live window and bounds is writable.
    unsafe { GetWindowRect(hwnd, &mut bounds)? };
    Ok(bounds.into())
}

pub fn save(window: &Window, file: &Path) -> Result<()> {
    let bounds = frame_bounds(window)?;
    let data = format!("{},{}", bounds.x, bounds.y);
    if fs::read_to_string(file).ok().as_ref() != Some(&data) {
        fs::create_dir_all(file.parent().context("missing settings directory")?)?;
        fs::write(file, data)?;
    }
    Ok(())
}
