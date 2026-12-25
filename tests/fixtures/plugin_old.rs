use std::{
    ffi::c_void,
    ptr,
    sync::{
        Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

static COUNTER: AtomicU32 = AtomicU32::new(0);
static ID: AtomicU32 = AtomicU32::new(0);
static CUSTOM: Mutex<Vec<u16>> = Mutex::new(Vec::new());
static SETTINGS: Mutex<String> = Mutex::new(String::new());
static TEXT: Mutex<Vec<u16>> = Mutex::new(Vec::new());

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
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

#[unsafe(no_mangle)]
pub extern "system" fn Initialize(
    _module: *mut c_void,
    _skin: *const u16,
    _name: *const u16,
    id: u32,
) -> u32 {
    ID.store(id, Ordering::Relaxed);
    SETTINGS.lock().unwrap().clear();
    unsafe {
        let read_config: extern "system" fn(*const u16, *const u16, *const u16) -> *const u16 =
            std::mem::transmute(api(b"ReadConfigString\0"));
        let value = wide_string(read_config(
            wide("Old").as_ptr(),
            wide("Label").as_ptr(),
            wide("missing").as_ptr(),
        ));
        assert_eq!(value, "old-import");
    }
    50
}

#[unsafe(no_mangle)]
pub extern "system" fn Update(_id: u32) -> u32 {
    COUNTER.fetch_add(1, Ordering::Relaxed) + 1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetString(_id: u32, _index: u32) -> *const u16 {
    static EMPTY: [u16; 7] = [
        b'o' as u16,
        b'l' as u16,
        b'd' as u16,
        b'-' as u16,
        b'o' as u16,
        b'k' as u16,
        0,
    ];
    let settings = SETTINGS.lock().unwrap().clone();
    if settings.is_empty() {
        return EMPTY.as_ptr();
    }
    let mut buffer = TEXT.lock().unwrap();
    *buffer = wide(&format!("old-ok:{settings}"));
    buffer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn ExecuteBang(_command: *const u16, _id: u32) {}

#[unsafe(no_mangle)]
pub extern "system" fn HandleSkinSettingChange(
    data: *mut c_void,
    _rm: *mut c_void,
    setting: u8,
) {
    let mut settings = SETTINGS.lock().unwrap();
    if !settings.is_empty() {
        settings.push(',');
    }
    if data as usize as u32 == ID.load(Ordering::Relaxed) {
        settings.push_str(&setting.to_string());
    } else {
        settings.push('x');
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn OldCustom(
    data: *mut c_void,
    argc: i32,
    argv: *const *const u16,
) -> *const u16 {
    if data as usize as u32 != ID.load(Ordering::Relaxed) {
        return ptr::null();
    }
    let arg = if argc > 0 && !argv.is_null() {
        wide_string(unsafe { *argv })
    } else {
        String::new()
    };
    let text = format!("old-custom:{arg}");
    let mut buffer = CUSTOM.lock().unwrap();
    *buffer = wide(&text);
    buffer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "system" fn Finalize(_module: *mut c_void, _id: u32) {}
