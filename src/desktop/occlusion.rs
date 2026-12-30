use crate::skin::Visibility;
use std::mem::size_of;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                COMPLEXREGION, CombineRgn, CreateRectRgn, CreateRectRgnIndirect, DeleteObject,
                EqualRgn, GetWindowRgnBox, HRGN, RGN_COPY, RGN_DIFF,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetSystemMetrics,
            GetWindowLongW, GetWindowRect, IsIconic, IsWindowVisible, IsZoomed,
            LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, LWA_COLORKEY, SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_EX_LAYERED,
            WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
        },
    },
    core::BOOL,
};

#[derive(Clone, Copy)]
struct Candidate {
    rect: RECT,
    opaque: bool,
    tracked: Option<usize>,
}

struct Context<'a> {
    tracked: &'a [HWND],
    candidates: Vec<Candidate>,
    thumbnails: bool,
}

pub fn classify(tracked: &[HWND]) -> Vec<Visibility> {
    if tracked.is_empty() {
        return Vec::new();
    }
    let mut states: Vec<Visibility> = tracked
        .iter()
        .map(|&hwnd| {
            if !unsafe { IsWindowVisible(hwnd).as_bool() } || unsafe { IsIconic(hwnd).as_bool() } {
                Visibility::Hidden
            } else if cloaked(hwnd) {
                Visibility::Occluded
            } else {
                Visibility::Unknown
            }
        })
        .collect();
    let mut context = Context {
        tracked,
        candidates: Vec::new(),
        thumbnails: false,
    };
    // SAFETY: EnumWindows invokes the callback synchronously while context stays alive.
    unsafe {
        let _ = EnumWindows(
            Some(collect),
            LPARAM(std::ptr::from_mut(&mut context) as isize),
        );
    }
    if context.thumbnails {
        for state in &mut states {
            if *state == Visibility::Unknown {
                *state = Visibility::Visible;
            }
        }
    }
    classify_candidates(&mut states, &context.candidates, virtual_screen());
    states
}

fn classify_candidates(states: &mut [Visibility], candidates: &[Candidate], screen: RECT) {
    if !states.contains(&Visibility::Unknown) {
        return;
    }
    let mut region = Region::new(screen);
    let mut current = Region::new(RECT::default());
    for candidate in candidates {
        let Some(index) = candidate.tracked else {
            if candidate.opaque {
                region.subtract(candidate.rect);
            }
            continue;
        };
        if states[index] != Visibility::Unknown {
            if candidate.opaque {
                region.subtract(candidate.rect);
            }
            continue;
        }
        current.copy_from(&region);
        if candidate.opaque {
            region.subtract(candidate.rect);
        } else {
            current.subtract(candidate.rect);
        }
        states[index] = if current.equals(&region) {
            Visibility::Occluded
        } else {
            Visibility::Visible
        };
    }
    for state in states.iter_mut() {
        if *state == Visibility::Unknown {
            *state = Visibility::Visible;
        }
    }
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam points to the Context owned by classify for this synchronous call.
    let context = unsafe { &mut *(lparam.0 as *mut Context) };
    // SAFETY: the window handle is supplied by EnumWindows and all outputs are local.
    let visible = unsafe { IsWindowVisible(hwnd).as_bool() };
    let iconic = unsafe { IsIconic(hwnd).as_bool() };
    let cloaked = cloaked(hwnd);
    let tracked = context.tracked.iter().position(|&tracked| tracked == hwnd);
    let class = class_name(hwnd);
    let thumbnail = visible
        && (class_eq(&class, "MultitaskingViewFrame") || class_eq(&class, "TaskListThumbnailWnd"));
    if thumbnail {
        context.thumbnails = true;
    }
    let mut rect = RECT::default();
    let opaque = visible
        && !iconic
        && !cloaked
        && fully_opaque(hwnd)
        && match occluding_rect(hwnd) {
            Some(bounds) => {
                rect = bounds;
                true
            }
            None => false,
        };
    if !opaque && tracked.is_some() {
        // SAFETY: rect is writable and the window handle is live during enumeration.
        let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
    }
    context.candidates.push(Candidate {
        rect,
        opaque,
        tracked,
    });
    BOOL(1)
}

fn cloaked(hwnd: HWND) -> bool {
    let mut value = 0u32;
    // SAFETY: value is writable for the duration of the call and DWM copies one DWORD.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            std::ptr::from_mut(&mut value).cast(),
            size_of::<u32>() as u32,
        )
    }
    .is_ok()
        && value != 0
}

fn class_name(hwnd: HWND) -> ([u16; 64], usize) {
    let mut buffer = [0u16; 64];
    // SAFETY: buffer is writable and the window handle is live during enumeration.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    (buffer, len.min(buffer.len()))
}

fn class_eq(class: &([u16; 64], usize), expected: &str) -> bool {
    let expected: Vec<u16> = expected.encode_utf16().collect();
    class.0[..class.1] == expected[..]
}

fn occluding_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    if unsafe { IsZoomed(hwnd).as_bool() } {
        // SAFETY: rect is writable and the window handle is live during enumeration.
        let extended = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                std::ptr::from_mut(&mut rect).cast(),
                size_of::<RECT>() as u32,
            )
        };
        if extended.is_ok() && rect.left < rect.right && rect.top < rect.bottom {
            return Some(rect);
        }
    }
    // SAFETY: rect is writable and the window handle is live during enumeration.
    if unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok()
        && rect.left < rect.right
        && rect.top < rect.bottom
    {
        Some(rect)
    } else {
        None
    }
}

fn style_allows_opacity(style: u32) -> bool {
    style & (WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0) == 0
}

fn fully_opaque(hwnd: HWND) -> bool {
    // SAFETY: hwnd is a live top-level window enumerated on this thread.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if !style_allows_opacity(style) {
        return false;
    }
    if style & WS_EX_LAYERED.0 != 0 {
        let mut color_key = COLORREF::default();
        let mut alpha = 0u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        // SAFETY: all output pointers reference initialized local variables.
        if unsafe {
            GetLayeredWindowAttributes(
                hwnd,
                Some(std::ptr::from_mut(&mut color_key)),
                Some(std::ptr::from_mut(&mut alpha)),
                Some(std::ptr::from_mut(&mut flags)),
            )
        }
        .is_err()
        {
            return false;
        }
        if flags.contains(LWA_COLORKEY) || (flags.contains(LWA_ALPHA) && alpha < 255) {
            return false;
        }
    }
    let mut bounds = RECT::default();
    // SAFETY: bounds is writable and the window is live.
    let kind = unsafe { GetWindowRgnBox(hwnd, &mut bounds) };
    kind != COMPLEXREGION
}

fn virtual_screen() -> RECT {
    // SAFETY: GetSystemMetrics takes no pointers and returns global desktop metrics.
    let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
    let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
    let w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
    let h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
    RECT {
        left: x,
        top: y,
        right: x.saturating_add(w),
        bottom: y.saturating_add(h),
    }
}

struct Region(HRGN);

impl Region {
    fn new(rect: RECT) -> Self {
        // SAFETY: the rectangle bounds are plain integers.
        Self(unsafe { CreateRectRgn(rect.left, rect.top, rect.right, rect.bottom) })
    }

    fn copy_from(&mut self, other: &Self) {
        if self.0.0.is_null() || other.0.0.is_null() {
            return;
        }
        // SAFETY: both handles are live GDI regions owned by this wrapper.
        unsafe {
            let _ = CombineRgn(Some(self.0), Some(other.0), None, RGN_COPY);
        }
    }

    fn subtract(&mut self, rect: RECT) {
        if self.0.0.is_null() {
            return;
        }
        // SAFETY: rect is a local value and the temporary region is deleted after use.
        unsafe {
            let clip = CreateRectRgnIndirect(&rect);
            let _ = CombineRgn(Some(self.0), Some(self.0), Some(clip), RGN_DIFF);
            let _ = DeleteObject(clip.into());
        }
    }

    fn equals(&self, other: &Self) -> bool {
        if self.0.0.is_null() || other.0.0.is_null() {
            return false;
        }
        // SAFETY: both handles are live GDI regions.
        unsafe { EqualRgn(self.0, other.0).as_bool() }
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: this region was created by GDI and is owned by this wrapper.
            unsafe {
                let _ = DeleteObject(self.0.into());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn candidate(rect: RECT, opaque: bool, tracked: Option<usize>) -> Candidate {
        Candidate {
            rect,
            opaque,
            tracked,
        }
    }

    #[test]
    fn opaque_windows_occlude_only_fully_covered_tracked_windows() {
        let screen = rect(0, 0, 1000, 1000);
        let mut states = [Visibility::Unknown; 3];
        let candidates = [
            candidate(rect(0, 0, 150, 100), true, None),
            candidate(rect(0, 0, 100, 100), true, Some(0)),
            candidate(rect(100, 0, 200, 100), true, Some(1)),
            candidate(rect(200, 0, 300, 100), true, Some(2)),
        ];
        classify_candidates(&mut states, &candidates, screen);
        assert_eq!(
            states,
            [
                Visibility::Occluded,
                Visibility::Visible,
                Visibility::Visible
            ]
        );
    }

    #[test]
    fn transparent_windows_do_not_occlude_and_tracked_windows_occlude_lower_ones() {
        let screen = rect(0, 0, 1000, 1000);
        let mut states = [Visibility::Unknown, Visibility::Unknown];
        let candidates = [
            candidate(rect(0, 0, 200, 100), false, None),
            candidate(rect(0, 0, 200, 100), true, Some(0)),
            candidate(rect(0, 0, 100, 100), true, Some(1)),
        ];
        classify_candidates(&mut states, &candidates, screen);
        assert_eq!(states, [Visibility::Visible, Visibility::Occluded]);
    }

    #[test]
    fn known_states_stay_unchanged_and_missing_windows_default_to_visible() {
        let screen = rect(0, 0, 1000, 1000);
        let mut states = [
            Visibility::Hidden,
            Visibility::Occluded,
            Visibility::Unknown,
        ];
        let candidates = [candidate(rect(0, 0, 100, 100), true, None)];
        classify_candidates(&mut states, &candidates, screen);
        assert_eq!(
            states,
            [
                Visibility::Hidden,
                Visibility::Occluded,
                Visibility::Visible
            ]
        );
    }

    #[test]
    fn transparent_and_tool_windows_never_count_as_opaque() {
        assert!(!style_allows_opacity(WS_EX_TRANSPARENT.0));
        assert!(!style_allows_opacity(WS_EX_TOOLWINDOW.0));
        assert!(!style_allows_opacity(
            WS_EX_TRANSPARENT.0 | WS_EX_TOOLWINDOW.0
        ));
        assert!(style_allows_opacity(0));
    }
}
