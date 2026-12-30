use std::{ffi::c_void, ptr, sync::Mutex};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
}

static STATE: Mutex<State> = Mutex::new(State {
    rm: 0,
    skin: 0,
    counter: 0,
    reloads: 0,
    label: String::new(),
    amount: 0.,
    prefix_amount: 0.,
    invalid_amount: 0.,
    replaced: String::new(),
    name: String::new(),
    version: 0,
    hwnd: 0,
    path: String::new(),
    other: String::new(),
    dynamic: String::new(),
    literal: String::new(),
    dynamic_amount: 0.,
    settings: Vec::new(),
    probe: String::new(),
    initial: String::new(),
    buffer: [0; 512],
});
static CUSTOM: Mutex<Vec<u16>> = Mutex::new(Vec::new());

struct State {
    rm: usize,
    skin: usize,
    counter: i32,
    reloads: i32,
    label: String,
    amount: f64,
    prefix_amount: f64,
    invalid_amount: f64,
    replaced: String,
    name: String,
    version: isize,
    hwnd: isize,
    path: String,
    other: String,
    dynamic: String,
    literal: String,
    dynamic_amount: f64,
    settings: Vec<u8>,
    probe: String,
    initial: String,
    buffer: [u16; 512],
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn wide_string(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let mut length = 0;
    while unsafe { *pointer.add(length) } != 0 {
        length += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
}

fn api(name: &[u8]) -> *mut c_void {
    unsafe {
        let module = GetModuleHandleW(wide("Rainmeter.dll").as_ptr());
        if module.is_null() {
            return ptr::null_mut();
        }
        GetProcAddress(module, name.as_ptr())
    }
}

fn refresh(state: &mut State) {
    let settings = state
        .settings
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let text = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        state.label,
        state.amount,
        state.replaced,
        state.name,
        state.version,
        state.hwnd,
        state.path,
        state.other,
        state.reloads,
        state.counter,
        settings,
        state.probe,
        state.dynamic,
        state.literal,
        state.dynamic_amount,
        state.prefix_amount,
        state.invalid_amount
    );
    let encoded: Vec<u16> = text.encode_utf16().collect();
    let count = encoded.len().min(state.buffer.len() - 1);
    state.buffer[..count].copy_from_slice(&encoded[..count]);
    state.buffer[count] = 0;
}

#[unsafe(no_mangle)]
pub extern "system" fn Initialize(data: *mut *mut c_void, rm: *mut c_void) {
    let mut state = STATE.lock().unwrap();
    unsafe {
        *data = 0x1234usize as *mut c_void;
        let get: extern "system" fn(*mut c_void, i32) -> *mut c_void =
            std::mem::transmute(api(b"RmGet\0"));
        let config = wide_string(get(rm, 3).cast());
        let hwnd = get(rm, 4) as isize;
        let scale = *get(rm, 5).cast::<f32>();
        let dpi = *get(rm, 6).cast::<f32>();
        let zoom = *get(rm, 7).cast::<f32>();
        let alpha = get(rm, 9) as usize;
        let through = get(rm, 10) as usize;
        let draggable = get(rm, 11) as usize;
        let z = get(rm, 12) as isize;
        state.initial = format!("{config},{hwnd},{scale},{dpi},{zoom},{alpha},{through},{draggable},{z}");
    }
    state.rm = rm as usize;
}

#[unsafe(no_mangle)]
pub extern "system" fn Reload(_data: *mut c_void, rm: *mut c_void, max: *mut f64) {
    unsafe {
        let read_string: extern "system" fn(*mut c_void, *const u16, *const u16, i32) -> *const u16 =
            std::mem::transmute(api(b"RmReadString\0"));
        let read_string_from_section: extern "system" fn(
            *mut c_void,
            *const u16,
            *const u16,
            *const u16,
            i32,
        ) -> *const u16 = std::mem::transmute(api(b"RmReadStringFromSection\0"));
        let read_formula: extern "system" fn(*mut c_void, *const u16, f64) -> f64 =
            std::mem::transmute(api(b"RmReadFormula\0"));
        let replace: extern "system" fn(*mut c_void, *const u16) -> *const u16 =
            std::mem::transmute(api(b"RmReplaceVariables\0"));
        let path_abs: extern "system" fn(*mut c_void, *const u16) -> *const u16 =
            std::mem::transmute(api(b"RmPathToAbsolute\0"));
        let get: extern "system" fn(*mut c_void, i32) -> *mut c_void =
            std::mem::transmute(api(b"RmGet\0"));
        let log_f: extern "C" fn(*mut c_void, i32, *const u16, ...) =
            std::mem::transmute(api(b"RmLogF\0"));

        let mut state = STATE.lock().unwrap();
        state.rm = rm as usize;
        state.reloads += 1;
        state.settings.clear();
        state.probe.clear();
        state.label = wide_string(read_string(
            rm,
            wide("Label").as_ptr(),
            wide("missing").as_ptr(),
            1,
        ));
        if state.label == "attached" {
            state.probe = state.initial.clone();
        }
        state.amount = read_formula(rm, wide("Amount").as_ptr(), -1.);
        state.prefix_amount = read_formula(rm, wide("PrefixAmount").as_ptr(), -1.);
        state.invalid_amount = read_formula(rm, wide("InvalidAmount").as_ptr(), -1.);
        state.replaced = wide_string(replace(rm, wide("[#Suffix]").as_ptr()));
        state.name = wide_string(get(rm, 0).cast());
        state.version = get(rm, 8) as isize;
        state.hwnd = get(rm, 4) as isize;
        state.path = wide_string(path_abs(rm, wide("sub\\file.txt").as_ptr()));
        state.other = wide_string(read_string_from_section(
            rm,
            wide("Other").as_ptr(),
            wide("Value").as_ptr(),
            wide("missing").as_ptr(),
            1,
        ));
        log_f(
            rm,
            4,
            wide("%s=%d").as_ptr(),
            b"formatted\0".as_ptr(),
            42i32,
        );
        let long = "x".repeat(400);
        let format = wide("%ls");
        let argument = wide(&long);
        log_f(rm, 4, format.as_ptr(), argument.as_ptr());
        *max = 100.;
        refresh(&mut state);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Update(_data: *mut c_void) -> f64 {
    let mut state = STATE.lock().unwrap();
    state.counter += 1;
    let counter = state.counter;
    let rm = state.rm as *mut c_void;
    let read_string: extern "system" fn(*mut c_void, *const u16, *const u16, i32) -> *const u16 =
        unsafe { std::mem::transmute(api(b"RmReadString\0")) };
    let read_formula: extern "system" fn(*mut c_void, *const u16, f64) -> f64 =
        unsafe { std::mem::transmute(api(b"RmReadFormula\0")) };
    state.dynamic = wide_string(unsafe {
        read_string(
            rm,
            wide("Dynamic").as_ptr(),
            wide("missing").as_ptr(),
            1,
        )
    });
    state.literal = wide_string(unsafe {
        read_string(
            rm,
            wide("Literal").as_ptr(),
            wide("missing").as_ptr(),
            0,
        )
    });
    state.dynamic_amount = read_formula(rm, wide("DynamicAmount").as_ptr(), -1.);
    let skin = unsafe {
        let get: extern "system" fn(*mut c_void, i32) -> *mut c_void =
            std::mem::transmute(api(b"RmGet\0"));
        get(rm, 1)
    };
    state.skin = skin as usize;
    refresh(&mut state);
    drop(state);
    if counter == 1 {
        unsafe {
            let execute: extern "system" fn(*mut c_void, *const u16) =
                std::mem::transmute(api(b"RmExecute\0"));
            execute(skin, wide("!SetVariable PluginBang ready").as_ptr());
        }
    }
    counter as f64
}

#[unsafe(no_mangle)]
pub extern "system" fn GetString(_data: *mut c_void) -> *const u16 {
    STATE.lock().unwrap().buffer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn ExecuteBang(_data: *mut c_void, command: *const u16) {
    if wide_string(command).eq_ignore_ascii_case("Ping") {
        let skin = STATE.lock().unwrap().skin as *mut c_void;
        if !skin.is_null() {
            unsafe {
                let execute: extern "system" fn(*mut c_void, *const u16) =
                    std::mem::transmute(api(b"RmExecute\0"));
                execute(skin, wide("!SetVariable PluginCommand pong").as_ptr());
            }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn HandleSkinSettingChange(
    data: *mut c_void,
    rm: *mut c_void,
    setting: u8,
) {
    let mut state = STATE.lock().unwrap();
    state.settings.push(setting);
    let mut probe = String::new();
    if data as usize != 0x1234 {
        probe.push_str("200,");
    }
    if rm as usize != state.rm {
        probe.push_str("201,");
    }
    let get: extern "system" fn(*mut c_void, i32) -> *mut c_void =
        unsafe { std::mem::transmute(api(b"RmGet\0")) };
    let zoom = unsafe { *(get(rm, 7) as *const f32) };
    if (zoom - 1.5).abs() > 0.001 {
        probe.push_str("202,");
    }
    let scale = unsafe { *get(rm, 5).cast::<f32>() };
    let dpi = unsafe { *get(rm, 6).cast::<f32>() };
    if (scale - 1.875).abs() > 0.001 || (dpi - 1.25).abs() > 0.001 {
        probe.push_str("207,");
    }
    if get(rm, 9) as usize != 123 {
        probe.push_str("203,");
    }
    if get(rm, 10) as usize != 1 {
        probe.push_str("204,");
    }
    if get(rm, 11) as usize != 0 {
        probe.push_str("205,");
    }
    if get(rm, 12) as isize != 2 {
        probe.push_str("206,");
    }
    state.probe = probe;
    refresh(&mut state);
}

#[unsafe(no_mangle)]
pub extern "system" fn CustomEcho(
    data: *mut c_void,
    argc: i32,
    argv: *const *const u16,
) -> *const u16 {
    if data as usize != 0x1234 {
        return ptr::null();
    }
    let mut args = Vec::new();
    if !argv.is_null() {
        for index in 0..argc.max(0) as usize {
            args.push(wide_string(unsafe { *argv.add(index) }));
        }
    }
    let text = format!("{argc}:{}", args.join("|"));
    let mut buffer = CUSTOM.lock().unwrap();
    *buffer = wide(&text);
    buffer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn CustomNull(
    _data: *mut c_void,
    _argc: i32,
    _argv: *const *const u16,
) -> *const u16 {
    ptr::null()
}

#[unsafe(no_mangle)]
pub extern "system" fn CustomBridge(
    _data: *mut c_void,
    argc: i32,
    argv: *const *const u16,
) -> *const u16 {
    if argc < 2 || argv.is_null() {
        return ptr::null();
    }
    let command = wide_string(unsafe { *argv });
    let data = wide_string(unsafe { *argv.add(1) });
    let bridge: extern "system" fn(*const u16, *const u16) -> *const u16 =
        unsafe { std::mem::transmute(api(b"PluginBridge\0")) };
    let result = wide_string(bridge(wide(&command).as_ptr(), wide(&data).as_ptr()));
    let mut buffer = CUSTOM.lock().unwrap();
    *buffer = wide(&result);
    buffer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn Finalize(_data: *mut c_void) {}
