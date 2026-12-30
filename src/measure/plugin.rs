use super::plugin_abi::{
    ApiCallbacks, ApiContext, LOG_DEBUG, LOG_ERROR, LOG_NOTICE, LOG_WARNING, RMG_APIVERSION,
    RMG_MEASURENAME, RMG_SETTINGSFILE, RMG_SKIN, RMG_SKINCLICKTHROUGH, RMG_SKINDPISCALE,
    RMG_SKINDRAGGABLE, RMG_SKINNAME, RMG_SKINSCALE, RMG_SKINTRANSPARENCY, RMG_SKINWINDOWHANDLE,
    RMG_SKINZOOMSCALE, RMG_SKINZPOS,
};
use crate::{
    ini::{Ini, Options},
    measure::Readings,
    section::{self, CustomResolver},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
    ptr,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU32, AtomicUsize, Ordering},
    },
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
    },
    core::{PCSTR, PCWSTR},
};

static SHIM: OnceLock<Result<usize, String>> = OnceLock::new();
static SET_CURRENT: OnceLock<Option<SetCurrentFn>> = OnceLock::new();
static NEXT_INSTANCE: AtomicU32 = AtomicU32::new(0);
static BRIDGE_SHARED: OnceLock<Mutex<Vec<Weak<PluginShared>>>> = OnceLock::new();

thread_local! {
    static CURRENT_RESOLVER: Cell<Option<ptr::NonNull<dyn CustomResolver>>> = const { Cell::new(None) };
}

struct ResolverGuard(Option<ptr::NonNull<dyn CustomResolver>>);

impl Drop for ResolverGuard {
    fn drop(&mut self) {
        CURRENT_RESOLVER.with(|current| current.set(self.0));
    }
}

fn with_resolver<R>(resolver: Option<&dyn CustomResolver>, f: impl FnOnce() -> R) -> R {
    let resolver = resolver.map(|resolver| {
        // SAFETY: ResolverGuard restores the thread-local before the borrowed resolver is dropped.
        let resolver: &'static dyn CustomResolver = unsafe {
            std::mem::transmute::<&dyn CustomResolver, &'static dyn CustomResolver>(resolver)
        };
        // SAFETY: the non-null pointer comes from a live reference for this synchronous call.
        unsafe { ptr::NonNull::new_unchecked((resolver as *const dyn CustomResolver).cast_mut()) }
    });
    let previous = CURRENT_RESOLVER.with(|current| current.replace(resolver));
    let _guard = ResolverGuard(previous);
    f()
}

fn with_current_resolver<R>(f: impl FnOnce(Option<&dyn CustomResolver>) -> R) -> R {
    CURRENT_RESOLVER.with(|current| {
        // SAFETY: CURRENT_RESOLVER points to a resolver held by a live ResolverGuard.
        f(current.get().map(|resolver| unsafe { resolver.as_ref() }))
    })
}

type SetCurrentFn = unsafe extern "system" fn(*const ApiContext);
type SetBridgeFn = unsafe extern "system" fn(*mut c_void);
type NewInitializeFn = unsafe extern "system" fn(*mut *mut c_void, *mut c_void);
type NewReloadFn = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut f64);
type NewFinalizeFn = unsafe extern "system" fn(*mut c_void);
type NewUpdateFn = unsafe extern "system" fn(*mut c_void) -> f64;
type NewGetStringFn = unsafe extern "system" fn(*mut c_void) -> *const u16;
type NewExecuteFn = unsafe extern "system" fn(*mut c_void, *const u16);
type OldInitializeFn = unsafe extern "system" fn(HMODULE, *const u16, *const u16, u32) -> u32;
type OldFinalizeFn = unsafe extern "system" fn(HMODULE, u32);
type OldUpdateFn = unsafe extern "system" fn(u32) -> u32;
type OldUpdate2Fn = unsafe extern "system" fn(u32) -> f64;
type OldGetStringFn = unsafe extern "system" fn(u32, u32) -> *const u16;
type OldExecuteFn = unsafe extern "system" fn(*const u16, u32);
type CustomFunctionFn =
    unsafe extern "system" fn(*mut c_void, i32, *const *const u16) -> *const u16;
type HandleSkinSettingChangeFn = unsafe extern "system" fn(*mut c_void, *mut c_void, u8);

const RESERVED_FUNCTIONS: &[&str] = &[
    "Initialize",
    "Reload",
    "Update",
    "GetString",
    "ExecuteBang",
    "Finalize",
    "HandleSkinSettingChange",
    "Update2",
    "GetPluginAuthor",
    "GetPluginVersion",
];

#[derive(Clone, Copy)]
enum CustomTarget {
    New { module: usize, data: usize },
    Old { module: usize, id: u32 },
}

pub(crate) enum CustomFunctionResult {
    Value(String),
    Missing,
    Invalid,
}

#[derive(Clone, Copy)]
pub(crate) struct WindowSettings {
    pub zoom: f32,
    pub dpi_scale: f32,
    pub transparency: u8,
    pub click_through: bool,
    pub draggable: bool,
    pub z_pos: i32,
}

#[derive(Clone, Copy)]
struct SettingChangeTarget {
    data: usize,
    handler: HandleSkinSettingChangeFn,
}

#[derive(Clone)]
pub(crate) struct PluginHandle {
    shared: Arc<PluginShared>,
    setting_change: Option<SettingChangeTarget>,
}

thread_local! {
    static STRING_BUFFER: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) };
    static FLOAT_BUFFER: Cell<f32> = const { Cell::new(1.0) };
}

#[cfg(test)]
static TEST_PLUGIN_DIR: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

#[cfg(test)]
pub(crate) fn set_test_plugin_dir(path: PathBuf) {
    let slot = TEST_PLUGIN_DIR.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap_or_else(|error| error.into_inner()) = Some(path);
}

#[cfg(test)]
fn add_test_plugin_dir(dirs: &mut Vec<PathBuf>) {
    if let Some(path) = TEST_PLUGIN_DIR
        .get()
        .and_then(|value| value.lock().ok()?.clone())
    {
        dirs.insert(0, path);
    }
}

struct PluginShared {
    measure_name: Box<[u16]>,
    skin_name: Box<[u16]>,
    settings_file: Box<[u16]>,
    skin_dir: PathBuf,
    section_name: String,
    pending: Mutex<VecDeque<String>>,
    data: Mutex<SharedData>,
    custom: Mutex<Option<CustomTarget>>,
    context: AtomicUsize,
}

struct SharedData {
    options: Options,
    ini: Ini,
    values: Readings,
    section_name: String,
    window: WindowSettings,
}

enum Instance {
    New {
        module: HMODULE,
        data: *mut c_void,
        reload: NewReloadFn,
        update: Option<NewUpdateFn>,
        get_string: Option<NewGetStringFn>,
        execute: Option<NewExecuteFn>,
        finalize: Option<NewFinalizeFn>,
        handle_skin_setting_change: Option<HandleSkinSettingChangeFn>,
    },
    Old {
        module: HMODULE,
        id: u32,
        update: Option<OldUpdateFn>,
        update2: Option<OldUpdate2Fn>,
        get_string: Option<OldGetStringFn>,
        execute: Option<OldExecuteFn>,
        finalize: Option<OldFinalizeFn>,
        handle_skin_setting_change: Option<HandleSkinSettingChangeFn>,
    },
}

pub struct Plugin {
    dll_path: PathBuf,
    options: Options,
    section_name: String,
    loaded: Option<Instance>,
    shared: Option<Arc<PluginShared>>,
    context: Option<Box<ApiContext>>,
    max_value: f64,
}

impl Plugin {
    pub fn parse(opts: &Options, section_name: &str) -> Result<Option<Self>> {
        let raw = opts.get("plugin").context("missing Plugin")?;
        let Some(dll_path) = resolve_plugin(raw)? else {
            return Ok(None);
        };
        Ok(Some(Self {
            dll_path,
            options: opts.clone(),
            section_name: section_name.to_owned(),
            loaded: None,
            shared: None,
            context: None,
            max_value: 0.,
        }))
    }

    pub fn initialize(
        &mut self,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<()> {
        with_resolver(custom, || self.ensure_loaded(ini, values))
    }

    pub(crate) fn handle(&self) -> Option<PluginHandle> {
        let shared = self.shared.as_ref()?;
        let setting_change = self.loaded.as_ref().and_then(|instance| match instance {
            Instance::New {
                data,
                handle_skin_setting_change,
                ..
            } => handle_skin_setting_change.map(|handler| SettingChangeTarget {
                data: (*data) as usize,
                handler,
            }),
            Instance::Old {
                id,
                handle_skin_setting_change,
                ..
            } => handle_skin_setting_change.map(|handler| SettingChangeTarget {
                data: *id as usize,
                handler,
            }),
        });
        Some(PluginHandle {
            shared: Arc::clone(shared),
            setting_change,
        })
    }

    pub fn inherit(
        &mut self,
        previous: &mut Self,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) {
        with_resolver(custom, || {
            if self.dll_path != previous.dll_path {
                return;
            }
            self.loaded = previous.loaded.take();
            self.shared = previous.shared.take();
            self.context = previous.context.take();
            self.max_value = previous.max_value;
            self.refresh_shared(ini, values);
            let Some(Instance::New { data, reload, .. }) = self.loaded.as_ref() else {
                return;
            };
            let mut max_value = self.max_value;
            let rm = self.rm();
            set_current(self.context.as_deref());
            // SAFETY: the plugin instance and context are live for this Reload call.
            unsafe {
                reload(*data, rm, &mut max_value);
            }
            set_current(None);
            self.max_value = max_value;
        })
    }

    pub fn read(
        &mut self,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<(f64, f64, Option<String>)> {
        with_resolver(custom, || {
            self.ensure_loaded(ini, values)?;
            self.refresh_shared(ini, values);
            set_current(self.context.as_deref());
            let (value, text) = match self.loaded.as_ref().context("plugin not loaded")? {
                Instance::New {
                    data,
                    update,
                    get_string,
                    ..
                } => {
                    // SAFETY: data is the plugin instance returned by Initialize and is live until Finalize.
                    let value = update.map_or(0., |update| unsafe { update(*data) });
                    // SAFETY: GetString returns a NUL-terminated string owned by the plugin for this call.
                    let text =
                        get_string.and_then(|get_string| unsafe { wide_opt(get_string(*data)) });
                    (value, text)
                }
                Instance::Old {
                    id,
                    update,
                    update2,
                    get_string,
                    ..
                } => {
                    // SAFETY: the instance id is live until Finalize.
                    let value = if let Some(update) = update {
                        unsafe { update(*id) as f64 }
                    } else if let Some(update2) = update2 {
                        unsafe { update2(*id) }
                    } else {
                        0.
                    };
                    // SAFETY: GetString returns a NUL-terminated string owned by the plugin for this call.
                    let text =
                        get_string.and_then(|get_string| unsafe { wide_opt(get_string(*id, 0)) });
                    (value, text)
                }
            };
            set_current(None);
            let max = if self.max_value == 0. {
                1.
            } else {
                self.max_value
            };
            Ok((value, max, text))
        })
    }

    pub fn execute(
        &mut self,
        action: &str,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<()> {
        with_resolver(custom, || {
            self.ensure_loaded(ini, values)?;
            self.refresh_shared(ini, values);
            set_current(self.context.as_deref());
            let result = match self.loaded.as_ref().context("plugin not loaded")? {
                Instance::New {
                    data,
                    execute: Some(execute),
                    ..
                } => {
                    let command = wide(action);
                    // SAFETY: data is live and command is NUL-terminated for this call.
                    unsafe {
                        execute(*data, command.as_ptr());
                    }
                    Ok(())
                }
                Instance::Old {
                    id,
                    execute: Some(execute),
                    ..
                } => {
                    let command = wide(action);
                    // SAFETY: the instance id is live and command is NUL-terminated for this call.
                    unsafe {
                        execute(command.as_ptr(), *id);
                    }
                    Ok(())
                }
                _ => {
                    crate::debug::push_log(
                        "Warning",
                        self.section_name.clone(),
                        "!CommandMeasure: Not supported",
                    );
                    eprintln!(
                        "!CommandMeasure: [{}] plugin does not support commands",
                        self.section_name
                    );
                    Ok(())
                }
            };
            set_current(None);
            result
        })
    }

    pub fn take_commands(&self) -> Vec<String> {
        let Some(shared) = &self.shared else {
            return Vec::new();
        };
        let mut pending = shared
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        pending.drain(..).collect()
    }

    fn ensure_loaded(&mut self, ini: &Ini, values: &Readings) -> Result<()> {
        if self.loaded.is_some() {
            return Ok(());
        }
        ensure_shim_loaded()?;
        let module = load_library(&self.dll_path)?;
        let reload: Option<NewReloadFn> = load_fn(module, b"Reload\0");
        let update: Option<NewUpdateFn> = load_fn(module, b"Update\0");
        let get_string: Option<NewGetStringFn> = load_fn(module, b"GetString\0");
        let execute: Option<NewExecuteFn> = load_fn(module, b"ExecuteBang\0");
        let finalize: Option<NewFinalizeFn> = load_fn(module, b"Finalize\0");
        let initialize: Option<NewInitializeFn> = load_fn(module, b"Initialize\0");
        let handle_skin_setting_change: Option<HandleSkinSettingChangeFn> =
            load_fn(module, b"HandleSkinSettingChange\0");

        let shared = Arc::new(self.make_shared(ini, values));
        register_shared(&shared);
        let mut context = Box::new(ApiContext {
            callbacks: &API_CALLBACKS,
            host: Arc::as_ptr(&shared).cast_mut().cast(),
        });
        let context_ptr = (&mut *context) as *mut ApiContext;
        shared
            .context
            .store(context_ptr as usize, Ordering::Release);
        let rm = context_ptr.cast::<c_void>();
        set_current(Some(context.as_ref()));

        let (instance, max_value) = if let Some(reload) = reload {
            let mut data = ptr::null_mut();
            if let Some(initialize) = initialize {
                // SAFETY: Initialize receives a valid output slot and a live plugin context.
                unsafe {
                    initialize(&mut data, rm);
                }
            }
            let mut max_value = 0.;
            // SAFETY: Reload receives the initialized plugin data and a valid max value slot.
            unsafe {
                reload(data, rm, &mut max_value);
            }
            (
                Instance::New {
                    module,
                    data,
                    reload,
                    update,
                    get_string,
                    execute,
                    finalize,
                    handle_skin_setting_change,
                },
                max_value,
            )
        } else {
            let old_update: Option<OldUpdateFn> = load_fn(module, b"Update\0");
            let old_update2: Option<OldUpdate2Fn> = load_fn(module, b"Update2\0");
            let old_initialize: Option<OldInitializeFn> = load_fn(module, b"Initialize\0");
            let old_get_string: Option<OldGetStringFn> = load_fn(module, b"GetString\0");
            let old_execute: Option<OldExecuteFn> = load_fn(module, b"ExecuteBang\0");
            let old_finalize: Option<OldFinalizeFn> = load_fn(module, b"Finalize\0");
            let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            let mut max_value = 0.;
            if let Some(initialize) = old_initialize {
                let skin = wide(ini.variable("currentpath").unwrap_or_default());
                let name = wide(&self.section_name);
                // SAFETY: Initialize receives live NUL-terminated strings and a fresh instance id.
                max_value = unsafe { initialize(module, skin.as_ptr(), name.as_ptr(), id) } as f64;
            }
            (
                Instance::Old {
                    module,
                    id,
                    update: old_update,
                    update2: old_update2,
                    get_string: old_get_string,
                    execute: old_execute,
                    finalize: old_finalize,
                    handle_skin_setting_change,
                },
                max_value,
            )
        };
        set_current(None);
        self.max_value = max_value;
        let custom = match &instance {
            Instance::New { module, data, .. } => CustomTarget::New {
                module: module.0 as usize,
                data: (*data) as usize,
            },
            Instance::Old { module, id, .. } => CustomTarget::Old {
                module: module.0 as usize,
                id: *id,
            },
        };
        *shared
            .custom
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(custom);
        self.shared = Some(shared);
        self.context = Some(context);
        self.loaded = Some(instance);
        Ok(())
    }

    fn make_shared(&self, ini: &Ini, values: &Readings) -> PluginShared {
        let current = ini.variable("currentpath").unwrap_or_default();
        let rainmeter = ini.section("rainmeter").ok();
        let click_through = rainmeter
            .and_then(|options| options.get("clickthrough"))
            .is_some_and(|value| value == "1");
        let draggable = rainmeter
            .and_then(|options| options.get("draggable"))
            .is_none_or(|value| value != "0");
        let z_pos = rainmeter
            .and_then(|options| options.get("zpos"))
            .and_then(|value| value.trim().parse().ok())
            .unwrap_or(0);
        PluginShared {
            measure_name: wide_box(&self.section_name),
            skin_name: wide_box(ini.variable("currentconfig").unwrap_or_default()),
            settings_file: wide_box(
                &crate::config::data_file()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            ),
            skin_dir: PathBuf::from(current),
            section_name: self.section_name.clone(),
            pending: Mutex::new(VecDeque::new()),
            data: Mutex::new(SharedData {
                options: self.options.clone(),
                ini: ini.clone(),
                values: values.clone(),
                section_name: self.section_name.clone(),
                window: ini.window_settings.unwrap_or(WindowSettings {
                    zoom: ini.zoom,
                    dpi_scale: 1.,
                    transparency: 255,
                    click_through,
                    draggable,
                    z_pos,
                }),
            }),
            custom: Mutex::new(None),
            context: AtomicUsize::new(0),
        }
    }

    fn refresh_shared(&self, ini: &Ini, values: &Readings) {
        let Some(shared) = &self.shared else {
            return;
        };
        let mut data = shared
            .data
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        data.options = self.options.clone();
        data.ini = ini.clone();
        data.values = values.clone();
        data.section_name = self.section_name.clone();
        data.window.zoom = ini.zoom;
    }

    fn rm(&self) -> *mut c_void {
        self.context.as_deref().map_or(ptr::null_mut(), |context| {
            (context as *const ApiContext).cast_mut().cast()
        })
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        let Some(instance) = self.loaded.take() else {
            return;
        };
        if let Some(shared) = &self.shared {
            *shared
                .custom
                .lock()
                .unwrap_or_else(|error| error.into_inner()) = None;
        }
        set_current(self.context.as_deref());
        match instance {
            Instance::New {
                module,
                data,
                finalize,
                ..
            } => {
                if let Some(finalize) = finalize {
                    // SAFETY: data belongs to this plugin instance and Finalize is called once.
                    unsafe {
                        finalize(data);
                    }
                }
                // SAFETY: module was loaded by this instance and is released after Finalize.
                unsafe {
                    let _ = FreeLibrary(module);
                }
            }
            Instance::Old {
                module,
                id,
                finalize,
                ..
            } => {
                if let Some(finalize) = finalize {
                    // SAFETY: module and id belong to this plugin instance.
                    unsafe {
                        finalize(module, id);
                    }
                }
                // SAFETY: module was loaded by this instance and is released after Finalize.
                unsafe {
                    let _ = FreeLibrary(module);
                }
            }
        }
        set_current(None);
    }
}

impl PluginHandle {
    pub(crate) fn section_name(&self) -> &str {
        &self.shared.section_name
    }

    pub(crate) fn handle_skin_setting_change(&self, setting: u8, window: WindowSettings) {
        {
            let mut data = self
                .shared
                .data
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            data.window = window;
        }
        let Some(target) = self.setting_change else {
            return;
        };
        let context = self.shared.context.load(Ordering::Acquire) as *const ApiContext;
        set_current_ptr(context);
        // SAFETY: the plugin instance, handler, and live API context remain valid for this call.
        unsafe {
            (target.handler)(
                target.data as *mut c_void,
                context.cast_mut().cast::<c_void>(),
                setting,
            );
        }
        set_current_ptr(ptr::null());
    }

    pub(crate) fn custom_function(&self, function: &str, args: &[String]) -> CustomFunctionResult {
        if RESERVED_FUNCTIONS
            .iter()
            .any(|name| name.eq_ignore_ascii_case(function))
        {
            return CustomFunctionResult::Missing;
        }
        let target = *self
            .shared
            .custom
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(target) = target else {
            return CustomFunctionResult::Missing;
        };
        let mut name = function.as_bytes().to_vec();
        name.push(0);
        let module = HMODULE(match target {
            CustomTarget::New { module, .. } | CustomTarget::Old { module, .. } => {
                module as *mut c_void
            }
        });
        let Some(function): Option<CustomFunctionFn> = load_fn(module, &name) else {
            return CustomFunctionResult::Missing;
        };
        let wide_args: Vec<Vec<u16>> = args.iter().map(|arg| wide(arg)).collect();
        let pointers: Vec<*const u16> = wide_args.iter().map(Vec::as_ptr).collect();
        let argv = if pointers.is_empty() {
            ptr::null()
        } else {
            pointers.as_ptr()
        };
        let argc = i32::try_from(args.len()).unwrap_or(i32::MAX);
        let context = self.shared.context.load(Ordering::Acquire) as *const ApiContext;
        set_current_ptr(context);
        // SAFETY: the target instance and module are live, argv stays valid for this call,
        // and each argument is NUL-terminated.
        let result = unsafe {
            match target {
                CustomTarget::New { data, .. } => function(data as *mut c_void, argc, argv),
                CustomTarget::Old { id, .. } => function(id as usize as *mut c_void, argc, argv),
            }
        };
        set_current_ptr(ptr::null());
        if result.is_null() {
            CustomFunctionResult::Invalid
        } else {
            // SAFETY: the plugin returns a NUL-terminated string for this call.
            CustomFunctionResult::Value(unsafe { wide_to_string(result) })
        }
    }
}

fn resolve_plugin(raw: &str) -> Result<Option<PathBuf>> {
    let raw = raw.trim();
    let file = raw
        .rsplit(['\\', '/'])
        .next()
        .filter(|name| !name.is_empty())
        .with_context(|| format!("unsupported plugin {raw}"))?;
    let file = if Path::new(file).extension().is_some() {
        file.to_owned()
    } else {
        format!("{file}.dll")
    };
    ensure!(
        Path::new(&file)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_))),
        "invalid plugin name {file}"
    );
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("STELLARMETER_PLUGIN_DIR").map(PathBuf::from)
        && dir.is_absolute()
        && crate::config::local_path(&dir)
    {
        dirs.push(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.join("Plugins"));
        dirs.push(dir.join("Defaults").join("Plugins"));
    }
    if let Some(settings) = crate::config::settings() {
        dirs.push(settings.join("Plugins"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join("Rainmeter").join("Plugins"));
    }
    #[cfg(test)]
    add_test_plugin_dir(&mut dirs);
    for dir in dirs {
        let path = dir.join(&file);
        if path.is_file() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

fn ensure_shim_loaded() -> Result<HMODULE> {
    let result = SHIM.get_or_init(|| {
        let path = shim_path().map_err(|error| format!("{error:#}"))?;
        let module = load_library(&path).map_err(|error| format!("{error:#}"))?;
        let set_current: Option<SetCurrentFn> = load_fn(module, b"StellarmeterSetCurrent\0");
        let _ = SET_CURRENT.set(set_current);
        let set_bridge: Option<SetBridgeFn> = load_fn(module, b"StellarmeterSetBridge\0");
        if let Some(set_bridge) = set_bridge {
            // SAFETY: the shim stores this callback for later PluginBridge calls.
            unsafe {
                set_bridge(cb_plugin_bridge as *const () as *mut c_void);
            }
        }
        Ok(module.0 as usize)
    });
    match result {
        Ok(module) => Ok(HMODULE(*module as *mut c_void)),
        Err(error) => bail!("Rainmeter plugin shim: {error}"),
    }
}

fn shim_path() -> Result<PathBuf> {
    static BYTES: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/Rainmeter.dll"));
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in BYTES {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let directory = base
        .join("Stellarmeter")
        .join("plugin-host")
        .join(format!("{hash:016x}"));
    fs::create_dir_all(&directory)?;
    let path = directory.join("Rainmeter.dll");
    if fs::read(&path).map_or(true, |existing| existing != BYTES) {
        let temporary = directory.join(format!("Rainmeter-{}.dll.tmp", std::process::id()));
        fs::write(&temporary, BYTES)?;
        if fs::rename(&temporary, &path).is_err() {
            let _ = fs::remove_file(&temporary);
            if fs::read(&path).map_or(true, |existing| existing != BYTES) {
                bail!("cannot install Rainmeter.dll shim");
            }
        }
    }
    Ok(path)
}

fn load_library(path: &Path) -> Result<HMODULE> {
    let display = path.to_string_lossy().into_owned();
    let path = wide(&display);
    // SAFETY: path is NUL-terminated UTF-16 and LoadLibraryW loads a DLL into this process.
    unsafe { LoadLibraryW(PCWSTR(path.as_ptr())) }
        .with_context(|| format!("unable to load plugin {display}"))
}

fn load_fn<T: Copy>(module: HMODULE, name: &[u8]) -> Option<T> {
    // SAFETY: name is NUL-terminated and module is a live loaded DLL.
    let proc = unsafe { GetProcAddress(module, PCSTR(name.as_ptr())) }?;
    debug_assert_eq!(std::mem::size_of::<T>(), std::mem::size_of_val(&proc));
    // SAFETY: every requested T is a function pointer with the platform pointer size.
    Some(unsafe { std::mem::transmute_copy(&proc) })
}

fn set_current(context: Option<&ApiContext>) {
    let pointer = context.map_or(ptr::null(), |context| context as *const ApiContext);
    set_current_ptr(pointer);
}

fn set_current_ptr(pointer: *const ApiContext) {
    if let Some(set_current) = SET_CURRENT.get().and_then(|value| *value) {
        // SAFETY: pointer is either null or points to the live plugin context.
        unsafe {
            set_current(pointer);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_box(text: &str) -> Box<[u16]> {
    wide(text).into_boxed_slice()
}

fn wide_buffer(text: &str) -> *const u16 {
    STRING_BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        buffer.clear();
        buffer.extend(text.encode_utf16());
        buffer.push(0);
        buffer.as_ptr()
    })
}

unsafe fn wide_to_string(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0;
    // SAFETY: plugin API strings are NUL-terminated.
    while unsafe { *pointer.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: the loop established that length elements are readable before the terminator.
    let slice = unsafe { std::slice::from_raw_parts(pointer, length) };
    String::from_utf16_lossy(slice)
}

unsafe fn wide_opt(pointer: *const u16) -> Option<String> {
    if pointer.is_null() {
        None
    } else {
        // SAFETY: the caller guarantees a NUL-terminated string when the pointer is non-null.
        Some(unsafe { wide_to_string(pointer) })
    }
}

unsafe fn shared<'a>(host: *mut c_void) -> Option<&'a PluginShared> {
    // SAFETY: host is the Arc::as_ptr address kept alive by the owning Plugin.
    unsafe { host.cast::<PluginShared>().as_ref() }
}

fn register_shared(shared: &Arc<PluginShared>) {
    let mut list = BRIDGE_SHARED
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    list.retain(|weak| weak.strong_count() > 0);
    list.push(Arc::downgrade(shared));
}

fn bridge_shareds(host: *mut c_void) -> Vec<Arc<PluginShared>> {
    let mut result = Vec::new();
    if let Some(registry) = BRIDGE_SHARED.get() {
        let mut list = registry.lock().unwrap_or_else(|error| error.into_inner());
        list.retain(|weak| {
            if let Some(shared) = weak.upgrade() {
                result.push(shared);
                true
            } else {
                false
            }
        });
    }
    if !host.is_null()
        && let Some(index) = result
            .iter()
            .position(|shared| Arc::as_ptr(shared) as *mut c_void == host)
    {
        result.swap(0, index);
    }
    result
}

fn bridge_skin_path(shared: &PluginShared) -> PathBuf {
    let file = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .ini
        .variable("currentfile")
        .unwrap_or_default()
        .to_owned();
    if file.is_empty() {
        shared.skin_dir.clone()
    } else {
        shared.skin_dir.join(file)
    }
}

fn bridge_config(shared: &PluginShared) -> String {
    shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .ini
        .variable("currentconfig")
        .unwrap_or_default()
        .to_owned()
}

fn same_path(left: &Path, right: &Path) -> bool {
    let absolute = |path: &Path| {
        std::path::absolute(path)
            .unwrap_or_else(|_| path.to_owned())
            .to_string_lossy()
            .into_owned()
    };
    absolute(left).eq_ignore_ascii_case(&absolute(right))
}

fn bridge_tokens(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut started = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ch if ch.is_whitespace() && !quoted => {
                if started {
                    tokens.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            _ => {
                current.push(ch);
                started = true;
            }
        }
    }
    if started {
        tokens.push(current);
    }
    tokens
}

fn bridge_get_config(data: &str, host: *mut c_void) -> String {
    let raw = data.trim();
    let raw = raw
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(raw);
    if raw.is_empty() {
        return String::new();
    }
    let requested = Path::new(raw);
    if let Some((_, folder)) = crate::desktop::registered_skin(requested) {
        return format!("\"{}\"", folder.display());
    }
    for shared in bridge_shareds(host) {
        let skin_path = bridge_skin_path(&shared);
        if same_path(&skin_path, requested) || same_path(&shared.skin_dir, requested) {
            let folder = shared.skin_dir.display().to_string();
            let folder = folder.trim_end_matches(['\\', '/']);
            return format!("\"{folder}\"");
        }
    }
    String::new()
}

fn bridge_get_window(data: &str) -> String {
    let tokens = bridge_tokens(data);
    let Some(config) = tokens.first() else {
        return "error".into();
    };
    crate::desktop::window_for_config(config)
        .map(|hwnd| (hwnd.0 as usize).to_string())
        .unwrap_or_else(|| "error".into())
}

fn bridge_get_variable(data: &str, host: *mut c_void) -> String {
    let tokens = bridge_tokens(data);
    if tokens.len() < 2 {
        return String::new();
    }
    let config = &tokens[0];
    let variable = tokens[1].to_ascii_lowercase();
    for shared in bridge_shareds(host) {
        if bridge_config(&shared).eq_ignore_ascii_case(config) {
            return shared
                .data
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .ini
                .variable(&variable)
                .unwrap_or_default()
                .to_owned();
        }
    }
    String::new()
}

fn bridge_set_variable(data: &str, host: *mut c_void) -> String {
    let tokens = bridge_tokens(data);
    if tokens.len() != 3 {
        return "error".into();
    }
    let config = &tokens[0];
    let variable = tokens[1].to_ascii_lowercase();
    let value = &tokens[2];
    let value_token = if value.contains('"') {
        format!("\"\"\"{value}\"\"\"")
    } else {
        format!("\"{value}\"")
    };
    let mut found = false;
    let mut queued = false;
    for shared in bridge_shareds(host) {
        if !bridge_config(&shared).eq_ignore_ascii_case(config) {
            continue;
        }
        found = true;
        shared
            .data
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .ini
            .section_mut("variables")
            .insert(variable.clone(), value.clone());
        if !queued {
            shared
                .pending
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .push_back(format!("!SetVariable {variable} {value_token}"));
            queued = true;
        }
    }
    if found {
        "success".into()
    } else {
        "error".into()
    }
}

fn bridge_command(command: &str, data: &str, host: *mut c_void) -> String {
    if command.trim().is_empty() {
        return "noop".into();
    }
    match command.trim().to_ascii_lowercase().as_str() {
        "getconfig" => bridge_get_config(data, host),
        "getwindow" => bridge_get_window(data),
        "getvariable" => bridge_get_variable(data, host),
        "setvariable" => bridge_set_variable(data, host),
        _ => "noop".into(),
    }
}

unsafe extern "system" fn cb_plugin_bridge(
    host: *mut c_void,
    command: *const u16,
    data: *const u16,
) -> *const u16 {
    // SAFETY: both strings are NUL-terminated or null.
    let command = unsafe { wide_to_string(command) };
    // SAFETY: data is a NUL-terminated string or null.
    let data = unsafe { wide_to_string(data) };
    wide_buffer(&bridge_command(&command, &data, host))
}

fn expand_value(value: &str, section_name: &str, ini: &Ini, values: &Readings) -> String {
    let expanded = ini
        .expand(value, section_name)
        .unwrap_or_else(|_| value.to_owned());
    with_current_resolver(|custom| {
        section::expand_input_with(section_name, &expanded, values, ini, None, custom)
    })
}

fn read_option(
    data: &SharedData,
    section_name: &str,
    option: &str,
    replace_measures: bool,
) -> Option<String> {
    let options = data.ini.resolve_raw(section_name, true).ok()?;
    let value = options.get(option)?;
    Some(if replace_measures {
        with_current_resolver(|custom| {
            section::expand_input_with(section_name, value, &data.values, &data.ini, None, custom)
        })
    } else {
        value.clone()
    })
}

unsafe extern "system" fn cb_read_string(
    host: *mut c_void,
    option: *const u16,
    default: *const u16,
    replace: i32,
) -> *const u16 {
    // SAFETY: all string pointers come from the plugin and are NUL-terminated.
    let option = unsafe { wide_to_string(option) }.to_ascii_lowercase();
    // SAFETY: default is a NUL-terminated plugin string or null.
    let default = unsafe { wide_to_string(default) };
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return wide_buffer(&default);
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let value = read_option(&data, &data.section_name, &option, replace != 0)
        .unwrap_or_else(|| default.clone());
    drop(data);
    wide_buffer(&value)
}

unsafe extern "system" fn cb_read_string_from_section(
    host: *mut c_void,
    section_name: *const u16,
    option: *const u16,
    default: *const u16,
    replace: i32,
) -> *const u16 {
    // SAFETY: all string pointers come from the plugin and are NUL-terminated.
    let section_name = unsafe { wide_to_string(section_name) };
    // SAFETY: option is a NUL-terminated plugin string or null.
    let option = unsafe { wide_to_string(option) }.to_ascii_lowercase();
    // SAFETY: default is a NUL-terminated plugin string or null.
    let default = unsafe { wide_to_string(default) };
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return wide_buffer(&default);
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let value =
        read_option(&data, &section_name, &option, replace != 0).unwrap_or_else(|| default.clone());
    drop(data);
    wide_buffer(&value)
}

unsafe extern "system" fn cb_read_formula(
    host: *mut c_void,
    option: *const u16,
    default: f64,
) -> f64 {
    // SAFETY: option is a NUL-terminated plugin string or null.
    let option = unsafe { wide_to_string(option) }.to_ascii_lowercase();
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return default;
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    read_option(&data, &data.section_name, &option, false)
        .map_or(default, |value| super::string::read_float(&value, default))
}

unsafe extern "system" fn cb_read_formula_from_section(
    host: *mut c_void,
    section_name: *const u16,
    option: *const u16,
    default: f64,
) -> f64 {
    // SAFETY: string pointers come from the plugin and are NUL-terminated.
    let section_name = unsafe { wide_to_string(section_name) };
    // SAFETY: option is a NUL-terminated plugin string or null.
    let option = unsafe { wide_to_string(option) }.to_ascii_lowercase();
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return default;
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    read_option(&data, &section_name, &option, false)
        .map_or(default, |value| super::string::read_float(&value, default))
}

unsafe extern "system" fn cb_replace_variables(host: *mut c_void, text: *const u16) -> *const u16 {
    // SAFETY: text is a NUL-terminated plugin string or null.
    let text = unsafe { wide_to_string(text) };
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return wide_buffer(&text);
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let value = expand_value(&text, &data.section_name, &data.ini, &data.values);
    drop(data);
    wide_buffer(&value)
}

unsafe extern "system" fn cb_path_to_absolute(host: *mut c_void, path: *const u16) -> *const u16 {
    // SAFETY: path is a NUL-terminated plugin string or null.
    let path = unsafe { wide_to_string(path) };
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return wide_buffer(&path);
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    let base = data.ini.variable("currentpath").unwrap_or_default();
    let value = if base.is_empty() {
        path
    } else {
        Path::new(base).join(path).to_string_lossy().into_owned()
    };
    drop(data);
    wide_buffer(&value)
}

unsafe extern "system" fn cb_execute(host: *mut c_void, command: *const u16) {
    // SAFETY: command is a NUL-terminated plugin string or null.
    let command = unsafe { wide_to_string(command) };
    if command.is_empty() {
        return;
    }
    // SAFETY: host points to the live PluginShared.
    if let Some(shared) = unsafe { shared(host) } {
        shared
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .push_back(command);
    }
}

unsafe extern "system" fn cb_get(host: *mut c_void, kind: i32) -> *mut c_void {
    // SAFETY: host points to the live PluginShared.
    let Some(shared) = (unsafe { shared(host) }) else {
        return ptr::null_mut();
    };
    let data = shared
        .data
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    match kind {
        RMG_MEASURENAME => shared.measure_name.as_ptr().cast_mut().cast(),
        RMG_SKIN => shared.context.load(Ordering::Acquire) as *mut c_void,
        RMG_SETTINGSFILE => shared.settings_file.as_ptr().cast_mut().cast(),
        RMG_SKINNAME => shared.skin_name.as_ptr().cast_mut().cast(),
        RMG_SKINWINDOWHANDLE => crate::desktop::window_for(&shared.skin_dir)
            .map_or(ptr::null_mut(), |hwnd| hwnd.0.cast()),
        RMG_SKINSCALE => float_pointer(data.window.zoom * data.window.dpi_scale),
        RMG_SKINDPISCALE => float_pointer(data.window.dpi_scale),
        RMG_SKINZOOMSCALE => float_pointer(data.window.zoom),
        RMG_APIVERSION => 3usize as *mut c_void,
        RMG_SKINTRANSPARENCY => data.window.transparency as usize as *mut c_void,
        RMG_SKINCLICKTHROUGH => usize::from(data.window.click_through) as *mut c_void,
        RMG_SKINDRAGGABLE => usize::from(data.window.draggable) as *mut c_void,
        RMG_SKINZPOS => data.window.z_pos as isize as *mut c_void,
        _ => ptr::null_mut(),
    }
}

fn float_pointer(value: f32) -> *mut c_void {
    FLOAT_BUFFER.with(|buffer| {
        buffer.set(value);
        buffer.as_ptr().cast()
    })
}

unsafe extern "system" fn cb_log(host: *mut c_void, level: i32, message: *const u16) {
    // SAFETY: message is a NUL-terminated plugin string or null.
    let message = unsafe { wide_to_string(message) };
    // SAFETY: host points to the live PluginShared.
    let source = unsafe { shared(host) }
        .map(|shared| {
            shared
                .data
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .section_name
                .clone()
        })
        .unwrap_or_else(|| "Plugin".to_owned());
    crate::debug::push_log(log_level(level), source, message);
}

unsafe extern "system" fn cb_log_simple(level: i32, message: *const u16) {
    // SAFETY: message is a NUL-terminated plugin string or null.
    let message = unsafe { wide_to_string(message) };
    crate::debug::push_log(log_level(level), "Plugin", message);
}

fn log_level(level: i32) -> &'static str {
    match level {
        LOG_ERROR => "Error",
        LOG_WARNING => "Warning",
        LOG_NOTICE => "Notice",
        LOG_DEBUG => "Debug",
        _ => "Notice",
    }
}

static API_CALLBACKS: ApiCallbacks = ApiCallbacks {
    read_string: cb_read_string,
    read_string_from_section: cb_read_string_from_section,
    read_formula: cb_read_formula,
    read_formula_from_section: cb_read_formula_from_section,
    replace_variables: cb_replace_variables,
    path_to_absolute: cb_path_to_absolute,
    execute: cb_execute,
    get: cb_get,
    log: cb_log,
    log_simple: cb_log_simple,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::{Clock, Measures, ScriptCommand};
    use chrono::{Local, Locale};
    use tempfile::tempdir;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn load(contents: &str) -> Result<(tempfile::TempDir, Ini)> {
        let directory = tempdir()?;
        let skin = directory.path().join("Skins").join("Test");
        fs::create_dir_all(&skin)?;
        let path = skin.join("Test.ini");
        fs::write(&path, contents)?;
        let ini = Ini::load(&path, None)?;
        set_test_plugin_dir(PathBuf::from(env!("OUT_DIR")));
        Ok((directory, ini))
    }

    fn clock() -> Clock {
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        }
    }

    #[test]
    fn widget_plugin_initialization_observes_the_registered_window_once() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (directory, _) = load(
            "[Before]\nMeasure=Calc\nFormula=12\n\
             [Api]\nMeasure=Plugin\nPlugin=plugin_api.dll\nLabel=attached\n\
             [After]\nMeasure=String\nString=[Api:CustomEcho(ready)]\n\
             [Label]\nMeter=String\nW=200\nH=60\nText=[Api:CustomEcho(ready)]",
        )?;
        let path = directory.path().join(r"Skins\Test\Test.ini");
        let mut widget = crate::Widget::load(
            path.clone(),
            crate::cli::Flags {
                permissions: stellarmeter_policy::Permissions {
                    allow_plugins: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )?;
        widget.skin.ini.set_zoom_factor(1.5);
        widget.skin.ini.window_settings = Some(WindowSettings {
            zoom: 1.5,
            dpi_scale: 1.25,
            transparency: 123,
            click_through: true,
            draggable: false,
            z_pos: -1,
        });
        let hwnd = windows::Win32::Foundation::HWND(0x1234usize as *mut c_void);
        crate::desktop::register_window(&path, hwnd, &widget.skin.ini);
        let result = widget.finish_loading();
        crate::desktop::unregister_window(hwnd);
        assert!(result?);
        assert_eq!(widget.window_dimensions(), (200., 60.));
        assert!(!widget.finish_loading()?);
        widget.skin.tick(clock())?;
        let values = &widget.skin.measures.values;
        let text = values["api"].text.as_deref().unwrap();
        assert_eq!(text.split('|').nth(5), Some("4660"), "{text}");
        assert_eq!(text.split('|').nth(8), Some("1"), "{text}");
        assert_eq!(
            text.split('|').nth(11),
            Some("Test,4660,1.875,1.25,1.5,123,1,0,-1"),
            "{text}"
        );
        assert_eq!(values["before"].value, 12.);
        assert_eq!(values["after"].text.as_deref(), Some("1:ready"));
        assert_eq!(widget.skin.layers[0].text, "1:ready");
        Ok(())
    }

    #[test]
    fn external_plugin_api_lifecycle_commands_and_dynamic_reload() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, mut ini) = load(
            "[Rainmeter]\n\
             Update=100\n\
             [Variables]\n\
             Suffix=world\n\
             [Other]\n\
             Value=other-value\n\
             [Api]\n\
             Measure=Plugin\n\
             Plugin=plugin_api.dll\n\
             Label=hello\n\
             Amount=((2+3)*4)\n\
             PrefixAmount=2abc\n\
             InvalidAmount=abc\n\
             DynamicVariables=1\n",
        )?;
        let mut measures = Measures::parse(&ini)?;
        let interrupted = measures
            .update(&ini, clock(), None)?
            .context("plugin command was not queued")?;
        assert!(interrupted.commands.iter().any(|command| matches!(
            command,
            ScriptCommand::Raw(raw) if raw == "!SetVariable PluginBang ready"
        )));
        let reading = &measures.values["api"];
        assert_eq!(reading.value, 1.);
        assert_eq!(reading.max, 100.);
        let text = reading.text.as_deref().context("plugin text")?;
        assert!(text.contains("hello|20|world|api|3|"), "{text}");
        assert!(text.contains("sub\\file.txt|other-value|1|1"), "{text}");
        assert_eq!(text.split('|').nth(15), Some("2"), "{text}");
        assert_eq!(text.split('|').nth(16), Some("0"), "{text}");
        let messages = crate::debug::test_log_messages();
        assert!(
            messages.iter().any(|message| message == "formatted=42"),
            "{messages:?}"
        );
        assert!(
            messages
                .iter()
                .any(|message| message.len() == 400 && message.bytes().all(|byte| byte == b'x'))
        );

        let commands = measures
            .plugin_command(&ini, "Api", "Ping")?
            .context("plugin command was not handled")?;
        assert!(commands.iter().any(|command| matches!(
            command,
            ScriptCommand::Raw(raw) if raw == "!SetVariable PluginCommand pong"
        )));

        ini.section_mut("api")
            .insert("label".into(), "updated".into());
        measures.update(&ini, clock(), None)?;
        let reading = &measures.values["api"];
        assert_eq!(reading.value, 2.);
        let text = reading.text.as_deref().context("plugin text")?;
        assert!(text.contains("updated|20|world|api|3|"), "{text}");
        assert!(text.contains("sub\\file.txt|other-value|2|2"), "{text}");
        Ok(())
    }

    #[test]
    fn external_plugin_api_rereads_variables_without_dynamic_variables() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, mut ini) = load(
            "[Rainmeter]\nUpdate=100\n\
             [Variables]\n\
             Dynamic=first\n\
             Literal=first\n\
             DynamicAmount=2\n\
             [Api]\n\
             Measure=Plugin\n\
             Plugin=plugin_api.dll\n\
             Dynamic=#Dynamic#\n\
             Literal=#Literal#\n\
             DynamicAmount=#DynamicAmount#\n",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(&ini, clock(), None)?;
        let text = measures.values["api"]
            .text
            .as_deref()
            .context("plugin text")?;
        assert_eq!(text.split('|').nth(12), Some("first"), "{text}");
        assert_eq!(text.split('|').nth(13), Some("first"), "{text}");
        assert_eq!(text.split('|').nth(14), Some("2"), "{text}");

        ini.section_mut("variables")
            .insert("dynamic".into(), "second".into());
        ini.section_mut("variables")
            .insert("literal".into(), "second".into());
        ini.section_mut("variables")
            .insert("dynamicamount".into(), "7".into());
        measures.update(&ini, clock(), None)?;
        let text = measures.values["api"]
            .text
            .as_deref()
            .context("plugin text")?;
        assert_eq!(text.split('|').nth(12), Some("second"), "{text}");
        assert_eq!(text.split('|').nth(13), Some("second"), "{text}");
        assert_eq!(text.split('|').nth(14), Some("7"), "{text}");
        Ok(())
    }

    #[test]
    fn external_plugin_api_expands_custom_functions_in_update_reads() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, ini) = load(
            "[Rainmeter]\nUpdate=100\n\
             [Api]\n\
             Measure=Plugin\n\
             Plugin=plugin_api.dll\n\
             Dynamic=[&Api:CustomEcho(hi)]\n",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(&ini, clock(), None)?;
        let text = measures.values["api"]
            .text
            .as_deref()
            .context("plugin text")?;
        assert_eq!(text.split('|').nth(12), Some("1:hi"), "{text}");
        Ok(())
    }

    #[test]
    fn failed_plugin_load_is_local_and_can_recover_on_skin_reload() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (directory, mut ini) = load(
            "[Old]\nMeasure=Plugin\nPlugin=BadBinary\nDynamicVariables=1\nLabel=old-import\n\
             [Healthy]\nMeasure=Calc\nFormula=42\n",
        )?;
        fs::write(directory.path().join("BadBinary.dll"), b"not a DLL")?;
        fs::copy(
            PathBuf::from(env!("OUT_DIR")).join("plugin_old.dll"),
            directory.path().join("plugin_old.dll"),
        )?;
        set_test_plugin_dir(directory.path().to_owned());
        for plugin in ["BadBinary", "plugin_old", "BadBinary"] {
            ini.section_mut("old")
                .insert("plugin".into(), plugin.into());
            let mut measures = Measures::parse(&ini)?;
            measures.update(&ini, clock(), None)?;
            assert_eq!(measures.values["healthy"].value, 42.);
            if plugin == "BadBinary" {
                let error = measures.validate_plugins().unwrap_err();
                assert!(error.to_string().contains("BadBinary.dll"), "{error}");
                assert_eq!(measures.values["old"].value, 0.);
            } else {
                measures.validate_plugins()?;
                assert_eq!(measures.values["old"].text.as_deref(), Some("old-ok"));
            }
        }
        Ok(())
    }

    #[test]
    fn dynamic_plugin_name_is_fixed_until_skin_reload() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, mut ini) = load(
            "[Variables]\nSelected=plugin_old.dll\n\
             [Old]\nMeasure=Plugin\nPlugin=#Selected#\nDynamicVariables=1\nLabel=old-import",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(&ini, clock(), None)?;
        ini.section_mut("variables")
            .insert("selected".into(), "StellarmeterAbsent".into());
        ini.section_mut("old")
            .insert("maxvalue".into(), "72".into());
        measures.update(&ini, clock(), None)?;
        measures.validate_plugins()?;
        let reading = &measures.values["old"];
        assert_eq!(reading.value, 2.);
        assert_eq!(reading.max, 72.);
        assert_eq!(reading.text.as_deref(), Some("old-ok"));
        assert!(Measures::parse(&ini)?.validate_plugins().is_err());
        Ok(())
    }

    #[test]
    fn legacy_plugin_api_is_supported() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, ini) = load(
            "[Rainmeter]\n\
             Update=100\n\
             [Old]\n\
             Measure=Plugin\n\
             Plugin=plugin_old.dll\n\
             Label=old-import\n",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(&ini, clock(), None)?;
        let reading = &measures.values["old"];
        assert_eq!(reading.value, 1.);
        assert_eq!(reading.max, 50.);
        assert_eq!(reading.text.as_deref(), Some("old-ok"));
        Ok(())
    }

    #[test]
    fn plugin_setting_change_callbacks_receive_live_window_settings() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (_directory, ini) = load(
            "[Rainmeter]\n\
             Update=100\n\
             [Api]\n\
             Measure=Plugin\n\
             Plugin=plugin_api.dll\n\
             [Old]\n\
             Measure=Plugin\n\
             Plugin=plugin_old.dll\n\
             Label=old-import\n",
        )?;
        let mut measures = Measures::parse(&ini)?;
        measures.update(&ini, clock(), None)?;
        let window = crate::measure::WindowSettings {
            zoom: 1.5,
            dpi_scale: 1.25,
            transparency: 123,
            click_through: true,
            draggable: false,
            z_pos: 2,
        };
        for setting in [
            crate::measure::RMG_SETTING_SCALE,
            crate::measure::RMG_SETTING_TRANSPARENCY,
            crate::measure::RMG_SETTING_CLICK_THROUGH,
            crate::measure::RMG_SETTING_DRAGGABLE,
            crate::measure::RMG_SETTING_ZPOSITION,
        ] {
            measures.notify_skin_setting_change(setting, window);
        }
        measures.update(&ini, clock(), None)?;
        let api = measures.values["api"]
            .text
            .as_deref()
            .context("plugin text")?;
        assert_eq!(api.split('|').nth(10), Some("0,1,2,3,4"), "{api}");
        let old = measures.values["old"]
            .text
            .as_deref()
            .context("legacy plugin text")?;
        assert_eq!(old, "old-ok:0,1,2,3,4");
        Ok(())
    }

    #[test]
    fn custom_section_functions_work_in_meter_text_and_bangs() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let directory = tempdir()?;
        let skin_dir = directory.path().join("Skins").join("Test");
        fs::create_dir_all(&skin_dir)?;
        let path = skin_dir.join("Test.ini");
        fs::write(
            &path,
            "[Rainmeter]\n\
             Update=100\n\
             [Api]\n\
             Measure=Plugin\n\
             Plugin=plugin_api.dll\n\
             [Old]\n\
             Measure=Plugin\n\
             Plugin=plugin_old.dll\n\
             Label=old-import\n\
             [Label]\n\
             Meter=String\n\
             Text=Echo=[Api:CustomEcho(hello, \"two words\")] Old=[Old:OldCustom(value)] Missing=[Api:Missing()] Null=[Api:CustomNull()] Blocked=[Api:Update()]\n",
        )?;
        set_test_plugin_dir(PathBuf::from(env!("OUT_DIR")));
        let mut skin = crate::skin::Skin::load_with(
            &path,
            stellarmeter_policy::Permissions {
                allow_plugins: true,
                ..Default::default()
            },
        )?;
        skin.tick(clock())?;
        let label = skin
            .layers
            .iter()
            .find(|layer| layer.section.name.eq_ignore_ascii_case("label"))
            .context("label layer")?;
        assert_eq!(
            label.text,
            "Echo=2:hello|two words Old=old-custom:value Missing=[Api:Missing()] Null=[Api:CustomNull()] Blocked=[Api:Update()]"
        );
        let messages = crate::debug::test_log_messages();
        for expected in [
            "Cannot find function: Missing",
            "Invalid return type in function: CustomNull",
            "Cannot find function: Update",
        ] {
            assert!(
                messages.iter().any(|message| message == expected),
                "{expected}: {messages:?}"
            );
        }
        skin.execute(
            "[!SetVariable Echoed [Api:CustomEcho(bang, 1)]]",
            "label",
            clock(),
        )?;
        assert_eq!(skin.ini.variable("echoed"), Some("2:bang|1"));
        Ok(())
    }

    #[test]
    fn bridge_finds_open_skins_without_plugin_measures() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let (directory, _) = load("[Label]\nMeter=String\nText=peer")?;
        let dir = directory.path().join(r"Skins\Test");
        let path = dir.join("Test.ini");
        let hwnd = windows::Win32::Foundation::HWND(0x5678usize as *mut c_void);
        crate::desktop::register_window(&path, hwnd, &Ini::load(&path, None)?);
        let host = std::ptr::null_mut();
        let handle = bridge_command("GetWindow", "test", host);
        let folder = bridge_command("GetConfig", &path.display().to_string(), host);
        crate::desktop::unregister_window(hwnd);
        assert_eq!(handle, "22136");
        assert_eq!(folder, format!("\"{}\"", dir.display()));
        assert_eq!(bridge_command("GetWindow", "Test", host), "error");
        assert_eq!(
            bridge_command("GetConfig", &path.display().to_string(), host),
            ""
        );
        Ok(())
    }

    #[test]
    fn plugin_bridge_queries_and_updates_skins() -> Result<()> {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        let directory = tempdir()?;
        let skin_dir = directory.path().join("Skins").join("Test");
        fs::create_dir_all(&skin_dir)?;
        let path = skin_dir.join("Test.ini");
        let ini_path = path.display().to_string();
        let folder = skin_dir.display().to_string();
        fs::write(
            &path,
            format!(
                "[Rainmeter]\n\
                 Update=100\n\
                 [Variables]\n\
                 Probe=initial\n\
                 [Api]\n\
                 Measure=Plugin\n\
                 Plugin=plugin_api.dll\n\
                 [Label]\n\
                 Meter=String\n\
                 Text=Config=[Api:CustomBridge(GetConfig, \"{ini_path}\")] Window=[Api:CustomBridge(GetWindow, Test)] Var=[Api:CustomBridge(GetVariable, Test Probe)] Set=[Api:CustomBridge(SetVariable, \"Test Probe updated\")] After=[Api:CustomBridge(GetVariable, Test Probe)] Noop=[Api:CustomBridge(Unknown, x)]\n"
            ),
        )?;
        set_test_plugin_dir(PathBuf::from(env!("OUT_DIR")));
        crate::desktop::register_window(
            &path,
            windows::Win32::Foundation::HWND(0x1234usize as *mut c_void),
            &Ini::load(&path, None)?,
        );
        let mut skin = crate::skin::Skin::load_with(
            &path,
            stellarmeter_policy::Permissions {
                allow_plugins: true,
                ..Default::default()
            },
        )?;
        skin.tick(clock())?;
        let label = skin
            .layers
            .iter()
            .find(|layer| layer.section.name.eq_ignore_ascii_case("label"))
            .context("label layer")?;
        assert_eq!(
            label.text,
            format!(
                "Config=\"{folder}\" Window=4660 Var=initial Set=success After=updated Noop=noop"
            )
        );
        assert_eq!(skin.ini.variable("probe"), Some("updated"));
        crate::desktop::unregister_window(windows::Win32::Foundation::HWND(
            0x1234usize as *mut c_void,
        ));
        assert!(crate::desktop::window_for(&path).is_none());
        assert!(crate::desktop::window_for(&skin_dir).is_none());
        Ok(())
    }
}
