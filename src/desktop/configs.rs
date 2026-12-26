use crate::ini::Ini;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{EnumWindows, IsWindowVisible},
    },
    core::BOOL,
};

#[derive(Clone)]
pub(crate) struct ActiveConfig {
    pub name: String,
    pub file: String,
    pub hidden: bool,
}

impl ActiveConfig {
    pub fn current(ini: &Ini) -> Self {
        Self {
            name: ini.variable("currentconfig").unwrap_or_default().to_owned(),
            file: ini.variable("currentfile").unwrap_or_default().to_owned(),
            hidden: false,
        }
    }
}

struct RegisteredWindow {
    path: PathBuf,
    folder: PathBuf,
    config: ActiveConfig,
}

fn windows() -> MutexGuard<'static, HashMap<isize, RegisteredWindow>> {
    static WINDOWS: LazyLock<Mutex<HashMap<isize, RegisteredWindow>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    WINDOWS.lock().unwrap_or_else(|error| error.into_inner())
}

fn window_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

pub(crate) fn register_window(path: &Path, hwnd: HWND, ini: &Ini) {
    let entry = RegisteredWindow {
        path: window_key(path),
        folder: path.parent().unwrap_or(path).to_owned(),
        config: ActiveConfig::current(ini),
    };
    windows().insert(hwnd.0 as isize, entry);
}

pub(crate) fn unregister_window(hwnd: HWND) {
    windows().remove(&(hwnd.0 as isize));
}

pub(crate) fn window_for_config(config: &str) -> Option<HWND> {
    windows().iter().find_map(|(&hwnd, entry)| {
        crate::config::same_name(&entry.config.name, config).then_some(HWND(hwnd as *mut _))
    })
}

pub(crate) fn registered_skin(path: &Path) -> Option<(HWND, PathBuf)> {
    let key = window_key(path);
    windows().iter().find_map(|(&hwnd, entry)| {
        (entry.path == key || entry.path.parent() == Some(&key))
            .then(|| (HWND(hwnd as *mut _), entry.folder.clone()))
    })
}

pub(crate) fn window_for(path: &Path) -> Option<HWND> {
    registered_skin(path).map(|(hwnd, _)| hwnd)
}

struct Enumeration {
    pending: HashMap<isize, ActiveConfig>,
    ordered: Vec<ActiveConfig>,
}

unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
    // SAFETY: EnumWindows passes the live Enumeration from active_configs and a top-level HWND.
    let state = unsafe { &mut *(param.0 as *mut Enumeration) };
    if let Some(mut config) = state.pending.remove(&(hwnd.0 as isize)) {
        config.hidden = !unsafe { IsWindowVisible(hwnd) }.as_bool();
        state.ordered.push(config);
    }
    BOOL::from(!state.pending.is_empty())
}

pub(crate) fn active_configs(current: &ActiveConfig) -> Vec<ActiveConfig> {
    let mut state = Enumeration {
        pending: windows()
            .iter()
            .map(|(&hwnd, entry)| (hwnd, entry.config.clone()))
            .collect(),
        ordered: Vec::new(),
    };
    if !state.pending.is_empty() {
        // SAFETY: EnumWindows finishes all callbacks before state is accessed again or dropped.
        unsafe {
            let _ = EnumWindows(
                Some(collect),
                LPARAM(std::ptr::from_mut(&mut state) as isize),
            );
        }
    }
    if !current.file.is_empty()
        && !state
            .ordered
            .iter()
            .any(|c| crate::config::same_name(&c.name, &current.name))
    {
        state.ordered.push(current.clone());
    }
    state.ordered
}
