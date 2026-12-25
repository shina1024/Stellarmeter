use anyhow::{Context as _, Result};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::Controls::WC_STATICW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, EnumWindows, FindWindowExW, GW_HWNDPREV, GWL_EXSTYLE, GetClassNameW,
            GetShellWindow, GetWindow, GetWindowLongW, GetWindowThreadProcessId, HWND_BOTTOM,
            HWND_TOPMOST, IsWindowVisible, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOOWNERZORDER, SWP_NOSENDCHANGING, SWP_NOSIZE, SetWindowPos, WS_DISABLED,
            WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        },
    },
    core::{BOOL, PCWSTR, w},
};

const ANCHOR_TITLE: PCWSTR = w!("StellarmeterDesktopAnchor");
const HELPER_TITLE: PCWSTR = w!("StellarmeterDesktopHelper");

const ZPOS_FLAGS: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(
    SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOOWNERZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOSENDCHANGING.0,
);

#[derive(Clone, Copy)]
struct Helpers {
    helper: isize,
}

impl Helpers {
    fn helper(self) -> HWND {
        HWND(self.helper as *mut _)
    }
}

static HELPERS: OnceLock<Option<Helpers>> = OnceLock::new();
static SHOW_DESKTOP: AtomicBool = AtomicBool::new(false);

fn create_hidden(title: PCWSTR) -> Result<HWND> {
    // SAFETY: WC_STATICW is a built-in window class, and a top-level disabled popup does not
    // retain caller-owned state. The window remains hidden because WS_VISIBLE is not set.
    Ok(unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            WC_STATICW,
            title,
            WS_POPUP | WS_DISABLED,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }?)
}

fn helpers() -> Option<Helpers> {
    *HELPERS.get_or_init(|| {
        let anchor = create_hidden(ANCHOR_TITLE).ok()?;
        let helper = create_hidden(HELPER_TITLE).ok()?;
        // SAFETY: both windows belong to this process and are hidden; changing their Z-order
        // neither activates them nor exposes them.
        unsafe {
            SetWindowPos(anchor, Some(HWND_BOTTOM), 0, 0, 0, 0, ZPOS_FLAGS).ok()?;
            SetWindowPos(helper, Some(HWND_BOTTOM), 0, 0, 0, 0, ZPOS_FLAGS).ok()?;
        }
        Some(Helpers {
            helper: helper.0 as isize,
        })
    })
}

fn class_is(hwnd: HWND, expected: &str) -> bool {
    let mut buffer = [0u16; 64];
    // SAFETY: buffer is writable and hwnd is a live top-level window.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    let len = len.min(buffer.len());
    expected.encode_utf16().eq(buffer[..len].iter().copied())
}

fn same_process(a: HWND, b: HWND) -> bool {
    let mut a_pid = 0u32;
    let mut b_pid = 0u32;
    // SAFETY: both handles are live top-level windows and both output pointers are local.
    unsafe {
        GetWindowThreadProcessId(a, Some(std::ptr::from_mut(&mut a_pid)));
        GetWindowThreadProcessId(b, Some(std::ptr::from_mut(&mut b_pid)));
    }
    a_pid != 0 && a_pid == b_pid
}

fn desktop_host() -> Option<HWND> {
    // SAFETY: GetShellWindow takes no pointers and returns the current shell's top-level window.
    let shell = unsafe { GetShellWindow() };
    if shell.0.is_null() || !class_is(shell, "Progman") {
        return None;
    }
    // SAFETY: shell is live and both search strings are static.
    if unsafe { FindWindowExW(Some(shell), None, w!("SHELLDLL_DefView"), PCWSTR::null()) }.is_ok() {
        return Some(shell);
    }
    let mut worker = None;
    loop {
        // SAFETY: FindWindowExW walks top-level windows and returns a borrowed handle.
        let Ok(next) = (unsafe { FindWindowExW(None, worker, w!("WorkerW"), PCWSTR::null()) })
        else {
            return None;
        };
        if next.0.is_null() {
            return None;
        }
        worker = Some(next);
        // SAFETY: next is a live top-level window.
        if !unsafe { IsWindowVisible(next) }.as_bool() || !same_process(shell, next) {
            continue;
        }
        // SAFETY: next is live and the class string is static.
        if unsafe { FindWindowExW(Some(next), None, w!("SHELLDLL_DefView"), PCWSTR::null()) }
            .is_ok()
        {
            return Some(next);
        }
    }
}

fn showing(host: HWND) -> bool {
    // SAFETY: host is live; FindWindowExW searches top-level windows below host in Z-order.
    // Our anchor stays at the bottom, so finding any anchor below the desktop host means the
    // shell has raised the desktop host for Show Desktop.
    unsafe { FindWindowExW(None, Some(host), WC_STATICW, ANCHOR_TITLE) }.is_ok()
}

fn prepare_topmost(helpers: Helpers, host: HWND) -> Result<()> {
    let helper = helpers.helper();
    // SAFETY: helper is a live hidden top-level window; changing its Z-order does not activate it.
    unsafe {
        SetWindowPos(helper, Some(HWND_TOPMOST), 0, 0, 0, 0, ZPOS_FLAGS)?;
        let mut next = GetWindow(host, GW_HWNDPREV).ok();
        while let Some(hwnd) = next {
            if !hwnd.0.is_null() {
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if style & WS_EX_TOPMOST.0 != 0 {
                    SetWindowPos(helper, Some(hwnd), 0, 0, 0, 0, ZPOS_FLAGS)?;
                    break;
                }
            }
            next = GetWindow(hwnd, GW_HWNDPREV).ok();
        }
    }
    Ok(())
}

fn prepare_bottom(helpers: Helpers) -> Result<()> {
    // SAFETY: helper is a live hidden top-level window; changing its Z-order does not activate it.
    unsafe { SetWindowPos(helpers.helper(), Some(HWND_BOTTOM), 0, 0, 0, 0, ZPOS_FLAGS) }
        .context("failed to lower desktop helper")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SyncState {
    pub active: bool,
    pub changed: bool,
}

pub(crate) fn update() -> SyncState {
    let Some(helpers) = helpers() else {
        return SyncState {
            active: false,
            changed: false,
        };
    };
    let host = desktop_host();
    let active = host.is_some_and(showing);
    let changed = SHOW_DESKTOP.swap(active, Ordering::Relaxed) != active;
    if changed {
        let result = if active {
            host.map_or(Ok(()), |host| prepare_topmost(helpers, host))
        } else {
            prepare_bottom(helpers)
        };
        if let Err(error) = result {
            eprintln!("Desktop Z-order: {error:#}");
        }
    }
    SyncState { active, changed }
}

fn place_above(hwnd: HWND, helpers: Helpers) -> Result<()> {
    // SAFETY: hwnd is a live window owned by this process; helper is our hidden top-level window.
    // Inserting after the topmost helper places hwnd above the desktop host while keeping it
    // below other topmost windows such as the taskbar.
    unsafe { SetWindowPos(hwnd, Some(helpers.helper()), 0, 0, 0, 0, ZPOS_FLAGS) }
        .context("failed to raise desktop window")
}

fn place_bottom(hwnd: HWND) -> Result<()> {
    // SAFETY: hwnd is a live window owned by this process.
    unsafe { SetWindowPos(hwnd, Some(HWND_BOTTOM), 0, 0, 0, 0, ZPOS_FLAGS) }
        .context("failed to lower desktop window")
}

pub(crate) fn place(hwnd: HWND, on_desktop: bool) -> Result<()> {
    if !on_desktop {
        return Ok(());
    }
    let state = update();
    if state.active {
        let helpers = helpers().context("desktop helper unavailable")?;
        let host = desktop_host().context("desktop host unavailable")?;
        prepare_topmost(helpers, host)?;
        place_above(hwnd, helpers)
    } else {
        place_bottom(hwnd)
    }
}

struct OrderContext<'a> {
    tracked: &'a [HWND],
    ordered: Vec<HWND>,
}

unsafe extern "system" fn collect_order(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam points to the OrderContext owned by top_to_bottom for this synchronous call.
    let context = unsafe { &mut *(lparam.0 as *mut OrderContext) };
    if context.tracked.contains(&hwnd) {
        context.ordered.push(hwnd);
    }
    BOOL(1)
}

fn top_to_bottom(tracked: &[HWND]) -> Vec<HWND> {
    if tracked.is_empty() {
        return Vec::new();
    }
    let mut context = OrderContext {
        tracked,
        ordered: Vec::new(),
    };
    // SAFETY: EnumWindows invokes the callback synchronously while context stays alive.
    unsafe {
        let _ = EnumWindows(
            Some(collect_order),
            LPARAM(std::ptr::from_mut(&mut context) as isize),
        );
    }
    context.ordered
}

pub(crate) fn sync(desktop: &[HWND]) {
    let state = update();
    if !state.changed {
        return;
    }
    let Some(helpers) = helpers() else {
        return;
    };
    let ordered = top_to_bottom(desktop);
    if state.active {
        // Insert bottom-most first so the original top-to-bottom order is preserved below helper.
        for hwnd in ordered.into_iter().rev() {
            if let Err(error) = place_above(hwnd, helpers) {
                eprintln!("Desktop Z-order: {error:#}");
            }
        }
    } else {
        for hwnd in ordered {
            if let Err(error) = place_bottom(hwnd) {
                eprintln!("Desktop Z-order: {error:#}");
            }
        }
    }
}
