use crate::ini::Ini;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
    sync::{LazyLock, Mutex, MutexGuard},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{
            EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
        },
    },
    core::BOOL,
};

const RAINMETER_SKIN_CLASS: &str = "RainmeterMeterWindow";

#[derive(Clone)]
pub(crate) struct ActiveConfig {
    pub name: String,
    pub file: String,
    pub hidden: bool,
    library: Option<PathBuf>,
}

impl ActiveConfig {
    pub fn current(ini: &Ini) -> Self {
        Self {
            name: ini.variable("currentconfig").unwrap_or_default().to_owned(),
            file: ini.variable("currentfile").unwrap_or_default().to_owned(),
            hidden: false,
            library: ini.library().map(Path::to_path_buf),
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
    library: Option<PathBuf>,
}

fn is_rainmeter_skin(hwnd: HWND) -> bool {
    let mut buffer = [0u16; 64];
    // SAFETY: buffer is writable and the window handle is live during enumeration.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    let len = len.min(buffer.len());
    buffer[..len]
        .iter()
        .copied()
        .eq(RAINMETER_SKIN_CLASS.encode_utf16())
}

fn window_title(hwnd: HWND) -> Option<String> {
    // SAFETY: the window handle is live during enumeration.
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return None;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    // SAFETY: buffer is writable for the requested length and the window handle is live.
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    (copied > 0).then(|| String::from_utf16_lossy(&buffer[..copied as usize]))
}

fn same_component(left: Component<'_>, right: Component<'_>) -> bool {
    left.as_os_str().to_string_lossy().to_lowercase()
        == right.as_os_str().to_string_lossy().to_lowercase()
}

fn strip_library(title: &str, library: &Path) -> Option<(String, String)> {
    let last = title.rfind(['\\', '/'])?;
    let file = title[last + 1..].to_owned();
    let mut directory = Path::new(&title[..last]).components();
    for part in library.components() {
        let candidate = directory.next()?;
        if !same_component(candidate, part) {
            return None;
        }
    }
    let mut config = Vec::new();
    for part in directory {
        let Component::Normal(name) = part else {
            return None;
        };
        config.push(name.to_string_lossy().into_owned());
    }
    Some((config.join("\\"), file))
}

fn external_config(hwnd: HWND, library: &Path) -> Option<ActiveConfig> {
    if !is_rainmeter_skin(hwnd) {
        return None;
    }
    let (name, file) = strip_library(&window_title(hwnd)?, library)?;
    Some(ActiveConfig {
        name,
        file,
        // SAFETY: the window handle is live during enumeration.
        hidden: !unsafe { IsWindowVisible(hwnd) }.as_bool(),
        library: None,
    })
}

unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> BOOL {
    // SAFETY: EnumWindows passes the live Enumeration from active_configs and a top-level HWND.
    let state = unsafe { &mut *(param.0 as *mut Enumeration) };
    if let Some(mut config) = state.pending.remove(&(hwnd.0 as isize)) {
        config.hidden = !unsafe { IsWindowVisible(hwnd) }.as_bool();
        state.ordered.push(config);
    } else if let Some(library) = state.library.as_deref()
        && let Some(config) = external_config(hwnd, library)
    {
        state.ordered.push(config);
    }
    BOOL::from(!state.pending.is_empty() || state.library.is_some())
}

pub(crate) fn active_configs(current: &ActiveConfig) -> Vec<ActiveConfig> {
    let mut state = Enumeration {
        pending: windows()
            .iter()
            .map(|(&hwnd, entry)| (hwnd, entry.config.clone()))
            .collect(),
        ordered: Vec::new(),
        library: current.library.clone(),
    };
    if !state.pending.is_empty() || state.library.is_some() {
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
