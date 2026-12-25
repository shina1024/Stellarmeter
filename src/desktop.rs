mod tooltip;
pub use tooltip::Tooltips;
pub(crate) mod keys;
pub(crate) mod menu;
pub(crate) mod mouse_capture;
pub(crate) mod occlusion;
mod presentation;
pub(crate) mod selection;
mod show_desktop;
mod snap;
pub(crate) mod sound;
pub(crate) mod titlebar;
pub(crate) mod wallpaper;
use anyhow::{Context, Result, bail};
use gpui::Window;
pub use mouse_capture::{CaptureResult, MouseCapture};
pub use presentation::Presentation;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
pub(crate) use snap::CursorRegion;
use std::{
    collections::HashMap,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    },
    Graphics::Gdi::{ClientToScreen, MONITOR_DEFAULTTONULL, MonitorFromRect},
    UI::{Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};

pub(crate) fn handle(window: &Window) -> Result<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
        bail!("Windows required")
    };
    Ok(HWND(raw.hwnd.get() as *mut _))
}

static WINDOWS: OnceLock<Mutex<HashMap<PathBuf, isize>>> = OnceLock::new();

fn window_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn register_window(path: &Path, hwnd: HWND) {
    let mut windows = WINDOWS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    windows.insert(window_key(path), hwnd.0 as isize);
    if let Some(parent) = path.parent() {
        windows.insert(window_key(parent), hwnd.0 as isize);
    }
}

pub(crate) fn window_for(path: &Path) -> Option<HWND> {
    WINDOWS
        .get()?
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .get(&window_key(path))
        .map(|hwnd| HWND(*hwnd as *mut _))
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
    snap_edges: Option<bool>,
    auto_select_screen: Option<bool>,
}

#[derive(Default)]
pub struct Persisted {
    pub zoom: Option<u16>,
    pub snap_edges: Option<bool>,
    pub auto_select_screen: Option<bool>,
}

fn decode(data: &str) -> Option<Saved> {
    let mut parts = data.trim().split(',');
    let x = parts.next()?.parse::<i32>().ok()?;
    let y = parts.next()?.parse::<i32>().ok()?;
    let zoom = parts
        .next()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|zoom| (10..=500).contains(zoom));
    let flag = |value: Option<&str>| match value.map(str::trim) {
        Some("0") => Some(false),
        Some("1") => Some(true),
        _ => None,
    };
    let snap_edges = flag(parts.next());
    let auto_select_screen = flag(parts.next());
    Some(Saved {
        x,
        y,
        zoom,
        snap_edges,
        auto_select_screen,
    })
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

pub fn saved_state(path: &Path) -> Persisted {
    let Some(saved) = position_file(path).ok().and_then(|file| read(&file)) else {
        return Persisted::default();
    };
    Persisted {
        zoom: saved.zoom,
        snap_edges: saved.snap_edges,
        auto_select_screen: saved.auto_select_screen,
    }
}

pub fn setup(
    window: &Window,
    path: &Path,
    state: &mut Presentation,
    position: Option<(i32, i32)>,
    displays: &crate::displays::Displays,
) -> Result<PathBuf> {
    let hwnd = handle(window)?;
    register_window(path, hwnd);
    let file = position_file(path)?;
    let position = position.or_else(|| {
        if state.skip_saved_position {
            None
        } else {
            restore(&file)
        }
    });
    let current = bounds(window)?;
    let frame = frame_bounds(window)?;
    let offset = (current.x - frame.x, current.y - frame.y);
    let factor = window.scale_factor();
    let default_position = state.default_position;
    let default_anchor = state.default_anchor;
    let position = if let Some(position) = position {
        state.placement.initial(current, factor, default_anchor);
        Some(position)
    } else if let Some(coords) = default_position {
        let area = state
            .placement
            .position(current, factor, displays, coords, default_anchor)?;
        Some((
            area.x.saturating_sub(offset.0),
            area.y.saturating_sub(offset.1),
        ))
    } else {
        state.placement.initial(current, factor, default_anchor);
        None
    };
    let (x, y) = position.unwrap_or_default();
    let mut flags = SWP_NOSIZE | SWP_NOACTIVATE;
    if position.is_none() {
        flags |= SWP_NOMOVE;
    }
    let z = if state.on_desktop() {
        HWND_BOTTOM
    } else {
        match state.z {
            -1 => HWND_BOTTOM,
            0 => HWND_NOTOPMOST,
            _ => HWND_TOPMOST,
        }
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
    show_desktop::place(hwnd, state.on_desktop())?;
    state.initial_visibility(hwnd)?;
    let area = bounds(window)?;
    state.install_snap(hwnd, displays, displays.current_number(area))?;
    Ok(file)
}

pub(crate) fn sync_desktop_windows(windows: &[HWND]) {
    show_desktop::sync(windows);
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

pub(crate) fn set_topmost(window: &Window, topmost: bool) -> Result<()> {
    let hwnd = handle(window)?;
    let target = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    // SAFETY: this live HWND is borrowed from the current UI thread and the other arguments are values.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(target),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )?;
    }
    Ok(())
}

pub(crate) fn remove_frame(window: &Window) -> Result<()> {
    let hwnd = handle(window)?;
    // SAFETY: the widget owns this live HWND, and the new styles preserve all
    // unrelated GPUI style bits.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let style = style & !((WS_BORDER.0 | WS_DLGFRAME.0) as isize);
        if style != GetWindowLongPtrW(hwnd, GWL_STYLE) {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
        }
        let exstyle = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let exstyle = exstyle & !(WS_EX_WINDOWEDGE.0 as isize);
        if exstyle != GetWindowLongPtrW(hwnd, GWL_EXSTYLE) {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, exstyle);
        }
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        )?;
    }
    Ok(())
}

pub(crate) fn resize_client(window: &Window, width: i32, height: i32) -> Result<()> {
    let hwnd = handle(window)?;
    let client = bounds(window)?;
    let frame = frame_bounds(window)?;
    let width = width.saturating_add(frame.w - client.w);
    let height = height.saturating_add(frame.h - client.h);
    // SAFETY: this live HWND is borrowed from the current UI thread and the other arguments are values.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
    }
    Ok(())
}

pub(crate) fn set_enabled(window: &Window, enabled: bool) -> Result<()> {
    let hwnd = handle(window)?;
    // SAFETY: EnableWindow only changes the enabled state of this live HWND.
    unsafe {
        let _ = EnableWindow(hwnd, enabled);
    }
    Ok(())
}

pub fn bounds(window: &Window) -> Result<crate::displays::Area> {
    let hwnd = handle(window)?;
    handle_bounds(hwnd)
}

pub(crate) fn handle_bounds(hwnd: HWND) -> Result<crate::displays::Area> {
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

pub fn save(
    window: &Window,
    file: &Path,
    zoom: Option<u16>,
    snap_edges: Option<bool>,
    auto_select_screen: Option<bool>,
    save_position: bool,
) -> Result<()> {
    let bounds = if save_position {
        frame_bounds(window)?
    } else {
        let current = frame_bounds(window)?;
        read(file)
            .map(|saved| crate::displays::Area {
                x: saved.x,
                y: saved.y,
                ..current
            })
            .unwrap_or(current)
    };
    let data = if snap_edges.is_none() && auto_select_screen.is_none() {
        match zoom {
            Some(zoom) => format!("{},{},{}", bounds.x, bounds.y, zoom),
            None => format!("{},{}", bounds.x, bounds.y),
        }
    } else {
        let zoom = zoom.map(|zoom| zoom.to_string()).unwrap_or_default();
        let flag = |value: Option<bool>| match value {
            Some(true) => "1",
            Some(false) => "0",
            None => "",
        };
        format!(
            "{},{},{},{},{}",
            bounds.x,
            bounds.y,
            zoom,
            flag(snap_edges),
            flag(auto_select_screen)
        )
    };
    if fs::read_to_string(file).ok().as_ref() != Some(&data) {
        fs::create_dir_all(file.parent().context("missing settings directory")?)?;
        fs::write(file, data)?;
    }
    Ok(())
}

fn positioned(existing: Option<&str>, x: i32, y: i32) -> String {
    let suffix = existing.and_then(|data| {
        let mut parts = data.trim().splitn(3, ',');
        parts.next()?;
        parts.next()?;
        parts.next()
    });
    match suffix {
        Some(suffix) => format!("{x},{y},{suffix}"),
        None => format!("{x},{y}"),
    }
}

pub(crate) fn save_position(path: &Path, x: i32, y: i32) -> Result<()> {
    let file = position_file(path)?;
    let existing = fs::read_to_string(&file).ok();
    let data = positioned(existing.as_deref(), x, y);
    if existing.as_deref().map(str::trim) != Some(data.as_str()) {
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
        let flags = decode("10,-20,,0,1").expect("flag state");
        assert_eq!(
            (flags.zoom, flags.snap_edges, flags.auto_select_screen),
            (None, Some(false), Some(true))
        );
        let both = decode("10,-20,125,1,0").expect("zoomed flag state");
        assert_eq!(
            (both.zoom, both.snap_edges, both.auto_select_screen),
            (Some(125), Some(true), Some(false))
        );
        assert_eq!(decode("10,-20,5").and_then(|saved| saved.zoom), None);
        assert_eq!(decode("10,-20,500").and_then(|saved| saved.zoom), Some(500));
        assert!(decode("bad").is_none());
    }

    #[test]
    fn position_update_preserves_saved_options() {
        assert_eq!(positioned(None, 10, 20), "10,20");
        assert_eq!(positioned(Some("1,2"), 10, 20), "10,20");
        assert_eq!(positioned(Some("1,2,150,1,0"), 10, 20), "10,20,150,1,0");
        assert_eq!(positioned(Some("1,2,"), 10, 20), "10,20,");
    }
}
