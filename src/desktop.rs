mod tooltip;
pub use tooltip::Tooltips;
pub(crate) mod keys;
pub(crate) mod menu;
pub(crate) mod mouse_capture;
pub(crate) mod occlusion;
mod presentation;
pub(crate) mod sound;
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

pub(crate) fn position_file(path: &Path) -> Result<PathBuf> {
    let mut hash = DefaultHasher::new();
    path.canonicalize()?.hash(&mut hash);
    Ok(crate::config::settings()
        .context("LOCALAPPDATA missing")?
        .join(format!("{:016x}.pos", hash.finish())))
}

struct Saved {
    x: i32,
    y: i32,
    zoom: Option<u16>,
}

fn decode(data: &str) -> Option<Saved> {
    let mut parts = data.trim().split(',');
    let x = parts.next()?.parse::<i32>().ok()?;
    let y = parts.next()?.parse::<i32>().ok()?;
    let zoom = parts
        .next()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|zoom| (10..=500).contains(zoom));
    Some(Saved { x, y, zoom })
}

fn read(file: &Path) -> Option<Saved> {
    decode(&fs::read_to_string(file).ok()?)
}

fn restore(file: &Path) -> Option<(i32, i32)> {
    let saved = read(file)?;
    let rect = RECT {
        left: saved.x,
        top: saved.y,
        right: saved.x.checked_add(48)?,
        bottom: saved.y.checked_add(32)?,
    };
    // SAFETY: MonitorFromRect reads this initialized local rectangle synchronously.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONULL) };
    (!monitor.is_invalid()).then_some((saved.x, saved.y))
}

pub fn saved_zoom(path: &Path) -> Option<u16> {
    read(&position_file(path).ok()?).and_then(|saved| saved.zoom)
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

pub fn save(window: &Window, file: &Path, zoom: Option<u16>) -> Result<()> {
    let bounds = frame_bounds(window)?;
    let data = match zoom {
        Some(zoom) => format!("{},{},{}", bounds.x, bounds.y, zoom),
        None => format!("{},{}", bounds.x, bounds.y),
    };
    if fs::read_to_string(file).ok().as_ref() != Some(&data) {
        fs::create_dir_all(file.parent().context("missing settings directory")?)?;
        fs::write(file, data)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_state_keeps_optional_zoom_and_old_position_files() {
        let old = decode("10,-20").expect("old position");
        assert_eq!((old.x, old.y, old.zoom), (10, -20, None));
        let zoomed = decode("10,-20,150").expect("zoomed position");
        assert_eq!((zoomed.x, zoomed.y, zoomed.zoom), (10, -20, Some(150)));
        assert_eq!(decode("10,-20,5").and_then(|saved| saved.zoom), None);
        assert_eq!(decode("10,-20,500").and_then(|saved| saved.zoom), Some(500));
        assert!(decode("bad").is_none());
    }
}
