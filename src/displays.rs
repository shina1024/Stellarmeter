mod variables;

use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    },
    core::BOOL,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Self {
            x: r.left,
            y: r.top,
            w: r.right - r.left,
            h: r.bottom - r.top,
        }
    }
}

impl Area {
    pub fn logical(self, factor: f32) -> Self {
        let scale = |v: i32| (v as f32 / factor).round() as i32;
        Self {
            x: scale(self.x),
            y: scale(self.y),
            w: scale(self.w),
            h: scale(self.h),
        }
    }

    fn overlap(self, other: Self) -> i64 {
        let span = |a: i32, len: i32, b: i32, width: i32| {
            (i64::from(a.saturating_add(len).min(b.saturating_add(width))) - i64::from(a.max(b)))
                .max(0)
        };
        span(self.x, self.w, other.x, other.w) * span(self.y, self.h, other.y, other.h)
    }

    fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: (self.x + self.w).max(other.x + other.w) - x,
            h: (self.y + self.h).max(other.y + other.h) - y,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Monitor {
    pub number: usize,
    pub name: String,
    pub primary: bool,
    pub bounds: Area,
    pub work: Area,
    pub factor: f32,
}

#[derive(Clone, Default, PartialEq)]
pub struct Displays(Vec<Monitor>);

impl Displays {
    pub fn load() -> Result<Self> {
        let mut result = Self::default();
        let data = LPARAM(std::ptr::from_mut(&mut result) as isize);
        // SAFETY: enumeration is synchronous. The callback always receives the pointer to
        // this exclusively borrowed Displays value and never stores it after returning.
        unsafe {
            EnumDisplayMonitors(None, None, Some(collect), data).ok()?;
        }
        ensure!(!result.0.is_empty(), "no active monitors");
        result.0.sort_by_key(|d| d.number);
        Ok(result)
    }

    pub fn get(&self, number: Option<usize>) -> Option<&Monitor> {
        if let Some(n) = number {
            self.0.iter().find(|m| m.number == n)
        } else {
            self.0.iter().find(|m| m.primary).or_else(|| self.0.first())
        }
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    pub fn virtual_screen(&self, physical: bool) -> Area {
        self.0
            .iter()
            .map(|d| {
                if physical {
                    d.bounds
                } else {
                    d.bounds.logical(d.factor)
                }
            })
            .reduce(Area::union)
            .unwrap_or_default()
    }

    fn current(&self, window: Area) -> Option<&Monitor> {
        self.0
            .iter()
            .max_by_key(|m| (m.bounds.overlap(window), m.primary))
    }

    pub fn current_number(&self, window: Area) -> Option<usize> {
        self.current(window).map(|monitor| monitor.number)
    }

    pub fn work_area(&self, window: Area) -> Option<Area> {
        self.0
            .iter()
            .filter(|monitor| monitor.bounds.overlap(window) > 0)
            .max_by_key(|monitor| (monitor.bounds.overlap(window), monitor.primary))
            .map(|monitor| monitor.work)
    }

    pub fn constrain(&self, mut area: Area) -> Area {
        let covered: i64 = self
            .0
            .iter()
            .map(|monitor| monitor.bounds.overlap(area))
            .sum();
        if covered >= i64::from(area.w) * i64::from(area.h) {
            return area;
        }
        if let Some(monitor) = self.current(area) {
            let bounds = monitor.bounds;
            let clamp = |value: i32, origin: i32, extent: i32, size: i32| {
                value.clamp(origin, origin.saturating_add((extent - size).max(0)))
            };
            area.x = clamp(area.x, bounds.x, bounds.w, area.w);
            area.y = clamp(area.y, bounds.y, bounds.h, area.h);
        }
        area
    }
}

unsafe extern "system" fn collect(handle: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut x, mut y) = (96, 96);
    // SAFETY: Windows supplies the monitor handle, both API calls write initialized
    // local buffers, and data is the live Displays pointer supplied by load().
    let monitors = unsafe {
        if !GetMonitorInfoW(handle, std::ptr::from_mut(&mut info).cast()).as_bool() {
            return BOOL(1);
        }
        if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
            x = 96;
        }
        &mut *(data.0 as *mut Displays)
    };
    let end = info
        .szDevice
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(&info.szDevice[..end]);
    let number = name
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .unwrap_or(monitors.0.len() + 1);
    monitors.0.push(Monitor {
        number,
        name,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        bounds: info.monitorInfo.rcMonitor.into(),
        work: info.monitorInfo.rcWork.into(),
        factor: x.max(1) as f32 / 96.,
    });
    BOOL(1)
}
