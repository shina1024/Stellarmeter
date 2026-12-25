mod variables;

use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{LPARAM, RECT},
        Graphics::Gdi::{
            DISPLAY_DEVICE_ACTIVE, DISPLAY_DEVICE_ATTACHED, DISPLAY_DEVICE_MIRRORING_DRIVER,
            DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC,
            HMONITOR, MONITORINFOEXW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    },
    core::{BOOL, PCWSTR},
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
    pub device_number: usize,
    pub name: String,
    pub device_name: String,
    pub primary: bool,
    pub bounds: Area,
    pub work: Area,
    pub factor: f32,
}

#[derive(Clone, PartialEq)]
pub struct Device {
    pub number: usize,
    pub name: String,
    pub monitor_name: String,
}

#[derive(Clone, Default, PartialEq)]
pub struct Displays {
    monitors: Vec<Monitor>,
    devices: Vec<Device>,
}

impl From<Vec<Monitor>> for Displays {
    fn from(monitors: Vec<Monitor>) -> Self {
        let devices = monitors
            .iter()
            .map(|monitor| Device {
                number: monitor.device_number,
                name: monitor.device_name.clone(),
                monitor_name: monitor.name.clone(),
            })
            .collect();
        Self { monitors, devices }
    }
}

impl Displays {
    pub fn load() -> Result<Self> {
        let mut result = Self::default();
        let mut index = 0;
        loop {
            let mut info = display_device();
            // SAFETY: EnumDisplayDevicesW writes to the initialized local structure and a
            // null device name enumerates the top-level display adapters.
            let ok = unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut info, 0) };
            if !ok.as_bool() {
                break;
            }
            index += 1;
            if info.StateFlags.contains(DISPLAY_DEVICE_MIRRORING_DRIVER) {
                continue;
            }
            let name = utf16_field(&info.DeviceName);
            let monitor_name = child_monitor_name(&name);
            result.devices.push(Device {
                number: result.devices.len() + 1,
                name,
                monitor_name,
            });
        }
        let data = LPARAM(std::ptr::from_mut(&mut result) as isize);
        // SAFETY: enumeration is synchronous. The callback always receives the pointer to
        // this exclusively borrowed Displays value and never stores it after returning.
        unsafe {
            EnumDisplayMonitors(None, None, Some(collect), data).ok()?;
        }
        ensure!(!result.monitors.is_empty(), "no active monitors");
        result.monitors.sort_by_key(|d| d.number);
        Ok(result)
    }

    pub fn get(&self, number: Option<usize>) -> Option<&Monitor> {
        if let Some(n) = number {
            self.monitors.iter().find(|m| m.device_number == n)
        } else {
            self.monitors
                .iter()
                .find(|m| m.primary)
                .or_else(|| self.monitors.first())
        }
    }

    pub fn count(&self) -> usize {
        self.monitors.len()
    }

    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    pub fn virtual_screen(&self, physical: bool) -> Area {
        self.monitors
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
        self.monitors
            .iter()
            .max_by_key(|m| (m.bounds.overlap(window), m.primary))
    }

    pub fn current_number(&self, window: Area) -> Option<usize> {
        self.current(window).map(|monitor| monitor.device_number)
    }

    pub fn work_area(&self, window: Area) -> Option<Area> {
        self.monitors
            .iter()
            .filter(|monitor| monitor.bounds.overlap(window) > 0)
            .max_by_key(|monitor| (monitor.bounds.overlap(window), monitor.primary))
            .map(|monitor| monitor.work)
    }

    pub fn constrain(&self, mut area: Area) -> Area {
        let covered: i64 = self
            .monitors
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

fn display_device() -> DISPLAY_DEVICEW {
    DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    }
}

fn utf16_field(field: &[u16]) -> String {
    let end = field.iter().position(|c| *c == 0).unwrap_or(field.len());
    String::from_utf16_lossy(&field[..end])
}

fn child_monitor_name(device_name: &str) -> String {
    let name: Vec<u16> = device_name.encode_utf16().chain(Some(0)).collect();
    let mut index = 0;
    loop {
        let mut info = display_device();
        // SAFETY: name is null-terminated and EnumDisplayDevicesW writes to the initialized
        // local structure while enumerating the child monitor of this adapter.
        let ok = unsafe { EnumDisplayDevicesW(PCWSTR(name.as_ptr()), index, &mut info, 0) };
        if !ok.as_bool() {
            return String::new();
        }
        if info
            .StateFlags
            .contains(DISPLAY_DEVICE_ACTIVE | DISPLAY_DEVICE_ATTACHED)
        {
            return utf16_field(&info.DeviceString);
        }
        index += 1;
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
    let device_name = utf16_field(&info.szDevice);
    let display_number = monitors.monitors.len() + 1;
    let device_index = if let Some(index) = monitors
        .devices
        .iter()
        .position(|device| device.name.eq_ignore_ascii_case(&device_name))
    {
        index
    } else {
        monitors.devices.push(Device {
            number: monitors.devices.len() + 1,
            name: device_name.clone(),
            monitor_name: child_monitor_name(&device_name),
        });
        monitors.devices.len() - 1
    };
    let (device_number, monitor_name) = {
        let device = &mut monitors.devices[device_index];
        (device.number, device.monitor_name.clone())
    };
    monitors.monitors.push(Monitor {
        number: display_number,
        device_number,
        name: monitor_name,
        device_name,
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        bounds: info.monitorInfo.rcMonitor.into(),
        work: info.monitorInfo.rcWork.into(),
        factor: x.max(1) as f32 / 96.,
    });
    BOOL(1)
}
