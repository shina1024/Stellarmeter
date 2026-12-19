use anyhow::{Context, Result, bail};
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    env, fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};
use windows::Win32::{
    Foundation::{COLORREF, HWND, RECT},
    Graphics::Dwm::{
        DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
        DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
    },
    Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect},
    UI::WindowsAndMessaging::*,
};

fn handle(window: &Window) -> Result<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(window)?.as_raw() else {
        bail!("Windows required")
    };
    Ok(HWND(raw.hwnd.get() as *mut _))
}

fn position_file(path: &Path) -> Result<PathBuf> {
    let mut hash = DefaultHasher::new();
    path.canonicalize()?.hash(&mut hash);
    Ok(
        PathBuf::from(env::var_os("LOCALAPPDATA").context("LOCALAPPDATA missing")?)
            .join("Stellarmeter")
            .join(format!("{:016x}.pos", hash.finish())),
    )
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
    desktop: bool,
    through: bool,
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
    if !desktop {
        flags |= SWP_NOZORDER;
    }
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
        if through || desktop {
            let original = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let mut bits = original | WS_EX_NOACTIVATE.0;
            if through {
                bits |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
            }
            SetWindowLongW(hwnd, GWL_EXSTYLE, bits as i32);
            anyhow::ensure!(
                GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & bits == bits,
                "failed to apply window styles"
            );
            if through {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            }
            flags |= SWP_FRAMECHANGED;
        }
        SetWindowPos(hwnd, Some(HWND_BOTTOM), x, y, 0, 0, flags)?;
    }
    Ok(file)
}

pub fn bounds(window: &Window) -> Result<crate::displays::Area> {
    let hwnd = handle(window)?;
    let mut bounds = RECT::default();
    // SAFETY: the handle is borrowed from this live window and bounds is writable.
    unsafe { GetWindowRect(hwnd, &mut bounds)? };
    Ok(bounds.into())
}

pub fn save(bounds: crate::displays::Area, file: &Path) -> Result<()> {
    let data = format!("{},{}", bounds.x, bounds.y);
    if fs::read_to_string(file).ok().as_ref() != Some(&data) {
        fs::create_dir_all(file.parent().context("missing settings directory")?)?;
        fs::write(file, data)?;
    }
    Ok(())
}
