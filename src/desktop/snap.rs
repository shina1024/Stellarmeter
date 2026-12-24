use crate::displays::{Area, Displays};
use anyhow::{Result, bail};
use std::sync::{Mutex, OnceLock};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetAsyncKeyState, IsWindowEnabled, VK_CONTROL, VK_SHIFT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, GetCursorPos, GetWindowRect, HCURSOR, HTCAPTION, HTCLIENT, IsWindow,
            SWP_NOMOVE, SetCursor, WINDOWPOS, WM_NCDESTROY, WM_SETCURSOR, WM_WINDOWPOSCHANGING,
        },
    },
};

const SUBCLASS_ID: usize = 0x5354_534E;
const WM_USER: u32 = 0x0400;
const GPUI_CURSOR_STYLE_CHANGED: u32 = WM_USER + 1;
static WINDOWS: OnceLock<Mutex<Vec<isize>>> = OnceLock::new();

fn registry() -> &'static Mutex<Vec<isize>> {
    WINDOWS.get_or_init(|| Mutex::new(Vec::new()))
}

fn register(hwnd: HWND) {
    if let Ok(mut windows) = registry().lock() {
        let value = hwnd.0 as isize;
        if !windows.contains(&value) {
            windows.push(value);
        }
    }
}

fn unregister(hwnd: HWND) {
    if let Ok(mut windows) = registry().lock() {
        windows.retain(|window| *window != hwnd.0 as isize);
    }
}

fn other_windows(hwnd: HWND) -> Vec<HWND> {
    let own = hwnd.0 as isize;
    registry()
        .lock()
        .map(|windows| {
            windows
                .iter()
                .copied()
                .filter(|window| *window != own)
                .map(|window| HWND(window as *mut _))
                .collect()
        })
        .unwrap_or_default()
}

struct State {
    snap_edges: bool,
    keep_on_screen: bool,
    selected: bool,
    displays: Displays,
    cursor_regions: Vec<CursorRegion>,
    scale_factor: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct CursorRegion {
    pub bounds: [f32; 4],
    pub priority: u32,
    pub cursor: isize,
}

pub(super) struct WindowSnap {
    hwnd: HWND,
    state: Box<State>,
}

impl WindowSnap {
    pub(super) fn new(
        hwnd: HWND,
        snap_edges: bool,
        keep_on_screen: bool,
        displays: Displays,
    ) -> Result<Self> {
        let mut state = Box::new(State {
            snap_edges,
            keep_on_screen,
            selected: false,
            displays,
            cursor_regions: Vec::new(),
            scale_factor: 1.,
        });
        let data = std::ptr::from_mut(state.as_mut()) as usize;
        register(hwnd);
        // SAFETY: hwnd is live on this UI thread and state remains at this heap address while WindowSnap lives.
        let installed = unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, data) };
        if !installed.as_bool() {
            unregister(hwnd);
            bail!("failed to install window snapping");
        }
        Ok(Self { hwnd, state })
    }

    pub(super) fn set_snap_edges(&mut self, enabled: bool) {
        self.state.snap_edges = enabled;
    }

    pub(super) fn set_keep_on_screen(&mut self, enabled: bool) {
        self.state.keep_on_screen = enabled;
    }

    pub(super) fn set_selected(&mut self, selected: bool) {
        self.state.selected = selected;
    }

    pub(super) fn set_displays(&mut self, displays: Displays) {
        self.state.displays = displays;
    }

    pub(super) fn set_cursor_regions(&mut self, regions: Vec<CursorRegion>, scale_factor: f32) {
        self.state.cursor_regions = regions;
        self.state.scale_factor = scale_factor;
    }
}

impl Drop for WindowSnap {
    fn drop(&mut self) {
        // SAFETY: hwnd belongs to this UI thread; removal is a no-op if the window was destroyed already.
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = RemoveWindowSubclass(self.hwnd, Some(subclass_proc), SUBCLASS_ID);
            }
        }
        unregister(self.hwnd);
    }
}

fn client_geometry(hwnd: HWND) -> Option<(Area, i32, i32)> {
    let mut frame = RECT::default();
    let mut client = RECT::default();
    let mut origin = POINT::default();
    // SAFETY: hwnd is live and all output buffers are writable local values.
    unsafe {
        GetWindowRect(hwnd, &mut frame).ok()?;
        GetClientRect(hwnd, &mut client).ok()?;
        if !ClientToScreen(hwnd, &mut origin).as_bool() {
            return None;
        }
    }
    let area = Area {
        x: origin.x,
        y: origin.y,
        w: client.right - client.left,
        h: client.bottom - client.top,
    };
    Some((area, origin.x - frame.left, origin.y - frame.top))
}

fn snap_to_window(area: &mut Area, other: Area, snap: i32) {
    let (x, y, w, h) = (other.x, other.y, other.w, other.h);
    let (our_w, our_h) = (area.w, area.h);
    if area.y < y + h && area.y + our_h > y {
        if area.x < snap + x && area.x > x - snap {
            area.x = x;
        }
        if area.x < snap + x + w && area.x > x + w - snap {
            area.x = x + w;
        }
        if area.x + our_w < snap + x && area.x + our_w > x - snap {
            area.x = x - our_w;
        }
        if area.x + our_w < snap + x + w && area.x + our_w > x + w - snap {
            area.x = x + w - our_w;
        }
    }
    if area.x < x + w && area.x + our_w > x {
        if area.y < snap + y && area.y > y - snap {
            area.y = y;
        }
        if area.y < snap + y + h && area.y > y + h - snap {
            area.y = y + h;
        }
        if area.y + our_h < snap + y && area.y + our_h > y - snap {
            area.y = y - our_h;
        }
        if area.y + our_h < snap + y + h && area.y + our_h > y + h - snap {
            area.y = y + h - our_h;
        }
    }
}

fn snap_to_work(area: &mut Area, work: Area, snap: i32) {
    let w = work.x + work.w - area.w;
    let h = work.y + work.h - area.h;
    if area.x < snap + work.x && area.x > work.x - snap {
        area.x = work.x;
    }
    if area.y < snap + work.y && area.y > work.y - snap {
        area.y = work.y;
    }
    if area.x < snap + w && area.x > -snap + w {
        area.x = w;
    }
    if area.y < snap + h && area.y > -snap + h {
        area.y = h;
    }
}

fn adjust(state: &State, hwnd: HWND, wp: &mut WINDOWPOS) {
    if wp.flags.0 & SWP_NOMOVE.0 != 0 {
        return;
    }
    let Some((current, dx, dy)) = client_geometry(hwnd) else {
        return;
    };
    let mut area = Area {
        x: wp.x.saturating_add(dx),
        y: wp.y.saturating_add(dy),
        w: current.w,
        h: current.h,
    };
    // SAFETY: GetAsyncKeyState reads global key state and takes a virtual-key code by value.
    let override_keys = unsafe {
        GetAsyncKeyState(VK_CONTROL.0 as i32) < 0 || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0
    };
    if state.snap_edges && !state.selected && !override_keys {
        // SAFETY: GetDpiForWindow reads the DPI of this live window.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let snap = if dpi == 0 {
            10
        } else {
            ((10 * dpi as i32 + 48) / 96).max(1)
        };
        let others = other_windows(hwnd);
        for other in others {
            if let Some((other_area, _, _)) = client_geometry(other) {
                snap_to_window(&mut area, other_area, snap);
            }
        }
        if let Some(work) = state.displays.work_area(area) {
            snap_to_work(&mut area, work, snap);
        }
    }
    if state.keep_on_screen && !state.selected {
        area = state.displays.constrain(area);
    }
    wp.x = area.x.saturating_sub(dx);
    wp.y = area.y.saturating_sub(dy);
}

fn cursor_at(regions: &[CursorRegion], x: f32, y: f32) -> Option<isize> {
    regions
        .iter()
        .filter(|region| {
            let [left, top, width, height] = region.bounds;
            left <= x && x < left + width && top <= y && y < top + height
        })
        .max_by_key(|region| region.priority)
        .map(|region| region.cursor)
}

fn apply_custom_cursor(state: &State, hwnd: HWND) -> bool {
    if state.selected {
        return false;
    }
    // SAFETY: IsWindowEnabled reads this live window's enabled state.
    if !unsafe { IsWindowEnabled(hwnd).as_bool() } || state.cursor_regions.is_empty() {
        return false;
    }
    let mut point = POINT::default();
    // SAFETY: GetCursorPos and ScreenToClient write to the initialized local POINT.
    let positioned = unsafe { GetCursorPos(&mut point) }.is_ok()
        && unsafe { ScreenToClient(hwnd, &mut point).as_bool() };
    if !positioned {
        return false;
    }
    let scale = if state.scale_factor.is_finite() && state.scale_factor > 0. {
        state.scale_factor
    } else {
        1.
    };
    let at = cursor_at(
        &state.cursor_regions,
        point.x as f32 / scale,
        point.y as f32 / scale,
    );
    if let Some(cursor) = at
        && cursor != 0
    {
        // SAFETY: cursor is a non-null handle loaded by LoadCursorFromFileW or LoadCursorW and kept valid for this process.
        unsafe {
            SetCursor(Some(HCURSOR(cursor as *mut _)));
        }
        return true;
    }
    false
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_SETCURSOR && lparam.0 != 0 && data != 0 {
        // SAFETY: data points to the live State owned by the WindowSnap that installed this subclass.
        let state = unsafe { &*(data as *const State) };
        let hit = (lparam.0 & 0xFFFF) as u32;
        if (hit == HTCLIENT || hit == HTCAPTION) && apply_custom_cursor(state, hwnd) {
            return LRESULT(1);
        }
    }
    if msg == GPUI_CURSOR_STYLE_CHANGED && lparam.0 != 0 && data != 0 {
        // SAFETY: data points to the live State owned by the WindowSnap that installed this subclass.
        let state = unsafe { &*(data as *const State) };
        if apply_custom_cursor(state, hwnd) {
            return LRESULT(0);
        }
    }
    if msg == WM_WINDOWPOSCHANGING && lparam.0 != 0 && data != 0 {
        // SAFETY: data points to the live State owned by the WindowSnap that installed this subclass.
        let state = unsafe { &*(data as *const State) };
        // SAFETY: Windows supplies a writable WINDOWPOS for WM_WINDOWPOSCHANGING.
        let wp = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
        adjust(state, hwnd, wp);
    } else if msg == WM_NCDESTROY {
        unregister(hwnd);
        // SAFETY: removing this subclass before forwarding destruction prevents later callbacks from using state.
        unsafe {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
        }
    }
    // SAFETY: forwards the message to the previous procedure for this live window.
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapping_aligns_adjacent_skin_edges_within_ten_pixels() {
        let other = Area {
            x: 300,
            y: 200,
            w: 120,
            h: 80,
        };
        let mut area = Area {
            x: 195,
            y: 230,
            w: 100,
            h: 60,
        };
        snap_to_window(&mut area, other, 10);
        assert_eq!((area.x, area.y), (200, 230));

        area = Area {
            x: 312,
            y: 146,
            w: 100,
            h: 60,
        };
        snap_to_window(&mut area, other, 10);
        assert_eq!((area.x, area.y), (320, 140));

        area.x = 170;
        area.y = 230;
        snap_to_window(&mut area, other, 10);
        assert_eq!(area.x, 170);
    }

    #[test]
    fn work_area_snapping_aligns_left_top_and_far_edges() {
        let work = Area {
            x: -1600,
            y: 0,
            w: 1600,
            h: 860,
        };
        let mut area = Area {
            x: -1592,
            y: 7,
            w: 200,
            h: 100,
        };
        snap_to_work(&mut area, work, 10);
        assert_eq!((area.x, area.y), (-1600, 0));

        area.x = -205;
        area.y = 755;
        snap_to_work(&mut area, work, 10);
        assert_eq!((area.x, area.y), (-200, 760));
    }

    #[test]
    fn cursor_regions_use_bounds_and_priority() {
        let regions = [
            CursorRegion {
                bounds: [0., 0., 100., 100.],
                priority: 0,
                cursor: 1,
            },
            CursorRegion {
                bounds: [20., 20., 40., 40.],
                priority: 2,
                cursor: 2,
            },
        ];
        assert_eq!(cursor_at(&regions, 10., 10.), Some(1));
        assert_eq!(cursor_at(&regions, 30., 30.), Some(2));
        assert_eq!(cursor_at(&regions, 100., 10.), None);

        let blocked = [
            CursorRegion {
                bounds: [0., 0., 100., 100.],
                priority: 0,
                cursor: 1,
            },
            CursorRegion {
                bounds: [20., 20., 40., 40.],
                priority: 2,
                cursor: 0,
            },
        ];
        assert_eq!(cursor_at(&blocked, 30., 30.), Some(0));
    }
}
