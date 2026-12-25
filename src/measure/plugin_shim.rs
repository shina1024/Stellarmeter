include!("plugin_abi.rs");

use core::{
    cell::Cell,
    ffi::VaList,
    ptr,
    sync::atomic::{AtomicPtr, Ordering},
};

#[link(name = "ucrt")]
unsafe extern "C" {
    fn __stdio_common_vswprintf(
        options: u64,
        buffer: *mut u16,
        buffer_count: usize,
        format: *const u16,
        locale: *mut c_void,
        args: VaList<'_>,
    ) -> i32;
    fn __stdio_common_vsnwprintf_s(
        options: u64,
        buffer: *mut u16,
        buffer_count: usize,
        max_count: usize,
        format: *const u16,
        locale: *mut c_void,
        args: VaList<'_>,
    ) -> i32;
}

thread_local! {
    static CURRENT: Cell<*const ApiContext> = const { Cell::new(ptr::null()) };
}

static EMPTY: [u16; 1] = [0];
static NOOP: [u16; 5] = [b'n' as u16, b'o' as u16, b'o' as u16, b'p' as u16, 0];
static BRIDGE: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

type BridgeFn = unsafe extern "system" fn(*mut c_void, *const u16, *const u16) -> *const u16;

unsafe fn context(rm: *mut c_void) -> Option<&'static ApiContext> {
    unsafe { rm.cast::<ApiContext>().as_ref() }
}

unsafe fn callbacks(rm: *mut c_void) -> Option<&'static ApiCallbacks> {
    unsafe { context(rm)?.callbacks.as_ref() }
}

fn current() -> Option<&'static ApiContext> {
    CURRENT.with(|value| unsafe { value.get().as_ref() })
}

#[unsafe(no_mangle)]
pub extern "system" fn StellarmeterSetCurrent(rm: *const ApiContext) {
    CURRENT.with(|value| value.set(rm));
}

#[unsafe(no_mangle)]
pub extern "system" fn StellarmeterSetBridge(callback: *mut c_void) {
    BRIDGE.store(callback, Ordering::Release);
}

#[unsafe(no_mangle)]
pub extern "system" fn RmReadString(
    rm: *mut c_void,
    option: *const u16,
    def: *const u16,
    replace: i32,
) -> *const u16 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return def;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return def;
    };
    unsafe { (cb.read_string)(ctx.host, option, def, replace) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmReadStringFromSection(
    rm: *mut c_void,
    section: *const u16,
    option: *const u16,
    def: *const u16,
    replace: i32,
) -> *const u16 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return def;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return def;
    };
    unsafe { (cb.read_string_from_section)(ctx.host, section, option, def, replace) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmReadFormula(
    rm: *mut c_void,
    option: *const u16,
    def: f64,
) -> f64 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return def;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return def;
    };
    unsafe { (cb.read_formula)(ctx.host, option, def) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmReadFormulaFromSection(
    rm: *mut c_void,
    section: *const u16,
    option: *const u16,
    def: f64,
) -> f64 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return def;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return def;
    };
    unsafe { (cb.read_formula_from_section)(ctx.host, section, option, def) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmReplaceVariables(rm: *mut c_void, text: *const u16) -> *const u16 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return text;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return text;
    };
    unsafe { (cb.replace_variables)(ctx.host, text) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmPathToAbsolute(rm: *mut c_void, path: *const u16) -> *const u16 {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return path;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return path;
    };
    unsafe { (cb.path_to_absolute)(ctx.host, path) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmExecute(skin: *mut c_void, command: *const u16) {
    let Some(ctx) = (unsafe { context(skin) }) else {
        return;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return;
    };
    unsafe { (cb.execute)(ctx.host, command) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmGet(rm: *mut c_void, kind: i32) -> *mut c_void {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return ptr::null_mut();
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return ptr::null_mut();
    };
    unsafe { (cb.get)(ctx.host, kind) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RmLog(rm: *mut c_void, level: i32, message: *const u16) {
    let Some(ctx) = (unsafe { context(rm) }) else {
        return;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return;
    };
    unsafe { (cb.log)(ctx.host, level, message) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn RmLogF(
    rm: *mut c_void,
    level: i32,
    format: *const u16,
    args: ...
) {
    if format.is_null() {
        return;
    }
    let length = unsafe {
        __stdio_common_vswprintf(
            1 << 1,
            ptr::null_mut(),
            0,
            format,
            ptr::null_mut(),
            args.clone(),
        )
    };
    let Ok(length) = usize::try_from(length) else {
        return;
    };
    let mut buffer = vec![0u16; length.saturating_add(1)];
    let written = unsafe {
        __stdio_common_vsnwprintf_s(
            0,
            buffer.as_mut_ptr(),
            buffer.len(),
            length,
            format,
            ptr::null_mut(),
            args,
        )
    };
    if written < 0 {
        return;
    }
    RmLog(rm, level, buffer.as_ptr());
}

#[unsafe(no_mangle)]
pub extern "system" fn LSLog(level: i32, _unused: *const u16, message: *const u16) -> i32 {
    let Some(ctx) = current() else {
        return 0;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return 0;
    };
    unsafe { (cb.log_simple)(level, message) };
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn ReadConfigString(
    section: *const u16,
    option: *const u16,
    def: *const u16,
) -> *const u16 {
    let Some(ctx) = current() else {
        return def;
    };
    let Some(cb) = (unsafe { ctx.callbacks.as_ref() }) else {
        return def;
    };
    unsafe { (cb.read_string_from_section)(ctx.host, section, option, def, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn PluginBridge(command: *const u16, data: *const u16) -> *const u16 {
    let callback = BRIDGE.load(Ordering::Acquire);
    if callback.is_null() {
        return NOOP.as_ptr();
    }
    // SAFETY: the host registers a function with the BridgeFn signature.
    let callback: BridgeFn = unsafe { core::mem::transmute(callback) };
    let host = current().map_or(ptr::null_mut(), |context| context.host);
    // SAFETY: host and both strings are supplied by the calling plugin.
    let result = unsafe { callback(host, command, data) };
    if result.is_null() {
        NOOP.as_ptr()
    } else {
        result
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn RainmeterMain(_cmd: *mut u16) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SkinInstallerMain(_cmd: *mut u16) -> i32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLanguageString(_id: u32) -> *const u16 {
    EMPTY.as_ptr()
}
