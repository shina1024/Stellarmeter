use anyhow::{Result, ensure};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, HBRUSH, HDC, HGDIOBJ,
            PAINTSTRUCT,
        },
        UI::{
            Controls::WC_STATICW,
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, ReleaseCapture, SetFocus, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON,
                VK_RBUTTON, VK_XBUTTON1, VK_XBUTTON2,
            },
            WindowsAndMessaging::{
                CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
                GWLP_WNDPROC, GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW,
                HCURSOR, HTCLIENT, HWND_TOPMOST, IDC_APPSTARTING, IDC_ARROW, IDC_CROSS, IDC_HAND,
                IDC_HELP, IDC_IBEAM, IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE,
                IDC_SIZEWE, IDC_UPARROW, IDC_WAIT, LWA_ALPHA, LoadCursorW, MA_ACTIVATE,
                SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
                SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
                SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW,
                SetWindowPos, ShowWindow, WM_CONTEXTMENU, WM_ERASEBKGND, WM_KEYDOWN,
                WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDBLCLK, WM_MBUTTONDOWN,
                WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_NCDESTROY,
                WM_NCHITTEST, WM_PAINT, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP,
                WM_SETCURSOR, WM_XBUTTONDBLCLK, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDPROC,
                WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
            },
        },
    },
    core::PCWSTR,
};

const BUTTON_LEFT: u8 = 1 << 0;
const BUTTON_RIGHT: u8 = 1 << 1;
const BUTTON_MIDDLE: u8 = 1 << 2;
const BUTTON_X1: u8 = 1 << 3;
const BUTTON_X2: u8 = 1 << 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

impl CaptureButton {
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Middle => "middle",
            Self::X1 => "x1",
            Self::X2 => "x2",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureResult {
    Click {
        button: CaptureButton,
        x: i32,
        y: i32,
    },
    Cancelled,
}

struct State {
    old_proc: WNDPROC,
    brush: HBRUSH,
    cursor: HCURSOR,
    result: Rc<RefCell<Option<CaptureResult>>>,
    held: u8,
    finished: bool,
}

pub struct MouseCapture {
    hwnd: HWND,
    state: Box<State>,
    result: Rc<RefCell<Option<CaptureResult>>>,
}

fn colorref(color: u32) -> COLORREF {
    let r = (color >> 24) & 0xff;
    let g = (color >> 16) & 0xff;
    let b = (color >> 8) & 0xff;
    COLORREF(r | (g << 8) | (b << 16))
}

fn alpha(color: u32) -> u8 {
    (color & 0xff) as u8
}

fn cursor_id(name: &str) -> Option<PCWSTR> {
    Some(match name.trim().to_ascii_uppercase().as_str() {
        "ARROW" => IDC_ARROW,
        "HAND" => IDC_HAND,
        "TEXT" => IDC_IBEAM,
        "HELP" => IDC_HELP,
        "BUSY" => IDC_APPSTARTING,
        "CROSS" => IDC_CROSS,
        "PEN" => PCWSTR(32631 as _),
        "NO" => IDC_NO,
        "SIZE_ALL" => IDC_SIZEALL,
        "SIZE_NESW" => IDC_SIZENESW,
        "SIZE_NS" => IDC_SIZENS,
        "SIZE_NWSE" => IDC_SIZENWSE,
        "SIZE_WE" => IDC_SIZEWE,
        "UPARROW" => IDC_UPARROW,
        "WAIT" => IDC_WAIT,
        _ => return None,
    })
}

fn cursor_path(name: &str, base: &Path) -> Option<PathBuf> {
    let name = name.trim().trim_matches('"');
    if name.is_empty() {
        return None;
    }
    let path = Path::new(name);
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        base.join(path)
    };
    path.is_file().then_some(path)
}

fn load_cursor(name: &str, base: &Path) -> Result<HCURSOR> {
    if let Some(id) = cursor_id(name) {
        // SAFETY: id is a system cursor resource identifier and the returned handle is shared.
        return Ok(unsafe { LoadCursorW(None, id)? });
    }
    if let Some(handle) =
        cursor_path(name, base).and_then(|path| crate::input::load_cursor_file(&path))
    {
        return Ok(HCURSOR(handle as *mut _));
    }
    eprintln!("CaptureOverlayCursorName: unknown cursor {name:?}, using ARROW");
    // SAFETY: IDC_ARROW is a system cursor resource identifier and the returned handle is shared.
    Ok(unsafe { LoadCursorW(None, IDC_ARROW)? })
}

fn held_buttons() -> u8 {
    let mut held = 0;
    for (key, bit) in [
        (VK_LBUTTON, BUTTON_LEFT),
        (VK_RBUTTON, BUTTON_RIGHT),
        (VK_MBUTTON, BUTTON_MIDDLE),
        (VK_XBUTTON1, BUTTON_X1),
        (VK_XBUTTON2, BUTTON_X2),
    ] {
        // SAFETY: GetAsyncKeyState reads global key state and takes a virtual-key code by value.
        if unsafe { GetAsyncKeyState(key.0 as i32) } < 0 {
            held |= bit;
        }
    }
    held
}

fn mouse_button_names(held: u8) -> Vec<&'static str> {
    [
        (BUTTON_LEFT, "left"),
        (BUTTON_MIDDLE, "middle"),
        (BUTTON_RIGHT, "right"),
        (BUTTON_X1, "x1"),
        (BUTTON_X2, "x2"),
    ]
    .into_iter()
    .filter_map(|(bit, name)| (held & bit != 0).then_some(name))
    .collect()
}

pub(crate) fn held_mouse_buttons() -> Vec<&'static str> {
    mouse_button_names(held_buttons())
}

impl MouseCapture {
    pub fn new(color: u32, cursor_name: &str, base: &Path) -> Result<Self> {
        // SAFETY: GetSystemMetrics takes no pointers and returns global desktop metrics.
        let x = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let y = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let width = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) };
        ensure!(
            width > 0 && height > 0,
            "capture overlay has an empty virtual screen"
        );
        let cursor = load_cursor(cursor_name, base)?;
        // SAFETY: CreateSolidBrush takes a COLORREF value and returns a new GDI brush.
        let brush = unsafe { CreateSolidBrush(colorref(color)) };
        ensure!(!brush.0.is_null(), "could not create capture overlay brush");
        let result = Rc::new(RefCell::new(None));
        let state = Box::new(State {
            old_proc: None,
            brush,
            cursor,
            result: Rc::clone(&result),
            held: held_buttons(),
            finished: false,
        });
        // SAFETY: The static class is registered, all handles are null, and the state pointer is not retained by CreateWindowExW.
        let hwnd = match unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                WC_STATICW,
                PCWSTR::null(),
                WS_POPUP,
                x,
                y,
                width,
                height,
                None,
                None,
                None,
                None,
            )
        } {
            Ok(hwnd) => hwnd,
            Err(error) => {
                // SAFETY: brush was created above and is not owned by a window.
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(brush.0));
                }
                return Err(error.into());
            }
        };
        let mut capture = Self {
            hwnd,
            state,
            result,
        };
        if let Err(error) = capture.configure(color) {
            drop(capture);
            return Err(error);
        }
        Ok(capture)
    }

    fn configure(&mut self, color: u32) -> Result<()> {
        // SAFETY: hwnd is the live overlay window on this UI thread.
        let old = unsafe { GetWindowLongPtrW(self.hwnd, GWLP_WNDPROC) };
        ensure!(old != 0, "could not subclass capture overlay");
        // SAFETY: GWLP_WNDPROC returns a non-null window procedure pointer.
        self.state.old_proc = unsafe { std::mem::transmute::<isize, WNDPROC>(old) };
        let state = std::ptr::from_mut(self.state.as_mut()) as isize;
        // SAFETY: The state Box is owned by self and remains at this address until the window is destroyed.
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, state);
            SetWindowLongPtrW(
                self.hwnd,
                GWLP_WNDPROC,
                wndproc as *const () as usize as isize,
            );
        }
        // SAFETY: hwnd is live and the alpha/color values are plain integers.
        unsafe {
            SetLayeredWindowAttributes(self.hwnd, COLORREF(0), alpha(color).max(1), LWA_ALPHA)?;
            let _ = ReleaseCapture();
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
            SetCursor(Some(self.state.cursor));
        }
        Ok(())
    }

    pub fn result(&self) -> &Rc<RefCell<Option<CaptureResult>>> {
        &self.result
    }
}

impl Drop for MouseCapture {
    fn drop(&mut self) {
        // SAFETY: self owns this window and brush; the window procedure keeps state alive until destruction completes.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
            let _ = DeleteObject(HGDIOBJ(self.state.brush.0));
        }
    }
}

fn finish(state: &mut State, hwnd: HWND, result: CaptureResult) {
    if state.finished {
        return;
    }
    state.finished = true;
    *state.result.borrow_mut() = Some(result);
    // SAFETY: hwnd is the live overlay window; hiding it prevents further clicks from being consumed.
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn button_up(state: &mut State, hwnd: HWND, button: CaptureButton, bit: u8) {
    if state.finished {
        return;
    }
    if state.held & bit != 0 {
        state.held &= !bit;
        return;
    }
    let mut point = POINT::default();
    // SAFETY: GetCursorPos writes the cursor position into the initialized local POINT.
    if unsafe { GetCursorPos(&mut point) }.is_err() {
        return;
    }
    finish(
        state,
        hwnd,
        CaptureResult::Click {
            button,
            x: point.x,
            y: point.y,
        },
    );
}

fn fill(hwnd: HWND, hdc: HDC, brush: HBRUSH) {
    let mut rect = RECT::default();
    // SAFETY: hwnd is live and rect is a writable local output buffer.
    if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
        // SAFETY: hdc is a valid paint/erase DC and brush is owned by this overlay.
        unsafe {
            FillRect(hdc, &rect, brush);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: GWLP_USERDATA is set to the Box<State> owned by MouseCapture before this procedure is installed.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    if pointer.is_null() {
        // SAFETY: The window is live and the arguments came directly from Windows.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: pointer refers to the live Box<State> owned by the MouseCapture that owns hwnd.
    let state = unsafe { &mut *pointer };
    match msg {
        WM_ERASEBKGND => {
            fill(hwnd, HDC(wparam.0 as *mut _), state.brush);
            LRESULT(1)
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            // SAFETY: hwnd is live and paint is a writable local output buffer.
            let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
            fill(hwnd, hdc, state.brush);
            // SAFETY: hdc came from BeginPaint for this hwnd and paint.
            unsafe {
                let _ = EndPaint(hwnd, &paint);
            }
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_ACTIVATE as isize),
        WM_SETCURSOR => {
            // SAFETY: state.cursor is a shared system cursor loaded for this overlay.
            unsafe {
                SetCursor(Some(state.cursor));
            }
            LRESULT(1)
        }
        WM_KEYDOWN if (wparam.0 & 0xffff) as u16 == VK_ESCAPE.0 => {
            finish(state, hwnd, CaptureResult::Cancelled);
            LRESULT(0)
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_LBUTTONDBLCLK
        | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK | WM_XBUTTONDBLCLK | WM_MOUSEWHEEL
        | WM_MOUSEHWHEEL | WM_CONTEXTMENU => LRESULT(0),
        WM_LBUTTONUP => {
            button_up(state, hwnd, CaptureButton::Left, BUTTON_LEFT);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            button_up(state, hwnd, CaptureButton::Right, BUTTON_RIGHT);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            button_up(state, hwnd, CaptureButton::Middle, BUTTON_MIDDLE);
            LRESULT(0)
        }
        WM_XBUTTONUP => {
            let button = if ((wparam.0 >> 16) & 0xffff) == 1 {
                (CaptureButton::X1, BUTTON_X1)
            } else {
                (CaptureButton::X2, BUTTON_X2)
            };
            button_up(state, hwnd, button.0, button.1);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            let old = state.old_proc;
            // SAFETY: Clear the state pointer before the owning MouseCapture drops the Box.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            match old {
                // SAFETY: old was the previous procedure for this live window.
                Some(old) => unsafe { CallWindowProcW(Some(old), hwnd, msg, wparam, lparam) },
                // SAFETY: The window is live and the arguments came directly from Windows.
                None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        _ => match state.old_proc {
            // SAFETY: old_proc was the previous procedure for this live window.
            Some(_) => unsafe { CallWindowProcW(state.old_proc, hwnd, msg, wparam, lparam) },
            // SAFETY: The window is live and the arguments came directly from Windows.
            None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_and_alpha_match_rainmeter_rgba_order() {
        assert_eq!(colorref(0x11223344), COLORREF(0x00332211));
        assert_eq!(alpha(0x11223344), 0x44);
        assert_eq!(cursor_id("CROSS"), Some(IDC_CROSS));
        assert_eq!(cursor_id("pen"), Some(PCWSTR(32631 as _)));
        assert_eq!(cursor_id("unknown"), None);

        let dir = std::env::temp_dir().join(format!(
            "stellarmeter-capture-cursor-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("custom.cur");
        std::fs::write(&file, b"cursor").unwrap();
        assert_eq!(cursor_path("custom.cur", &dir), Some(file));
        assert_eq!(cursor_path("missing.cur", &dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn mouse_button_names_follow_rainmeter_drag_order() {
        assert!(mouse_button_names(0).is_empty());
        assert_eq!(
            mouse_button_names(BUTTON_LEFT | BUTTON_MIDDLE | BUTTON_RIGHT | BUTTON_X1 | BUTTON_X2),
            vec!["left", "middle", "right", "x1", "x2"]
        );
        assert_eq!(
            mouse_button_names(BUTTON_X2 | BUTTON_RIGHT),
            vec!["right", "x2"]
        );
    }
}
