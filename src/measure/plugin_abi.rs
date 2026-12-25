use core::ffi::c_void;

pub const RMG_MEASURENAME: i32 = 0;
pub const RMG_SKIN: i32 = 1;
pub const RMG_SETTINGSFILE: i32 = 2;
pub const RMG_SKINNAME: i32 = 3;
pub const RMG_SKINWINDOWHANDLE: i32 = 4;
pub const RMG_SKINSCALE: i32 = 5;
pub const RMG_SKINDPISCALE: i32 = 6;
pub const RMG_SKINZOOMSCALE: i32 = 7;
pub const RMG_APIVERSION: i32 = 8;
pub const RMG_SKINTRANSPARENCY: i32 = 9;
pub const RMG_SKINCLICKTHROUGH: i32 = 10;
pub const RMG_SKINDRAGGABLE: i32 = 11;
pub const RMG_SKINZPOS: i32 = 12;

pub const LOG_ERROR: i32 = 1;
pub const LOG_WARNING: i32 = 2;
pub const LOG_NOTICE: i32 = 3;
pub const LOG_DEBUG: i32 = 4;

pub const RMG_SETTING_SCALE: u8 = 0;
pub const RMG_SETTING_TRANSPARENCY: u8 = 1;
pub const RMG_SETTING_CLICK_THROUGH: u8 = 2;
pub const RMG_SETTING_DRAGGABLE: u8 = 3;
pub const RMG_SETTING_ZPOSITION: u8 = 4;

pub type ReadStringFn =
    unsafe extern "system" fn(*mut c_void, *const u16, *const u16, i32) -> *const u16;
pub type ReadFormulaFn = unsafe extern "system" fn(*mut c_void, *const u16, f64) -> f64;
pub type ReplaceVariablesFn = unsafe extern "system" fn(*mut c_void, *const u16) -> *const u16;
pub type PathToAbsoluteFn = unsafe extern "system" fn(*mut c_void, *const u16) -> *const u16;
pub type ExecuteFn = unsafe extern "system" fn(*mut c_void, *const u16);
pub type GetFn = unsafe extern "system" fn(*mut c_void, i32) -> *mut c_void;
pub type LogFn = unsafe extern "system" fn(*mut c_void, i32, *const u16);
pub type LogSimpleFn = unsafe extern "system" fn(i32, *const u16);
pub type ReadStringFromSectionFn =
    unsafe extern "system" fn(*mut c_void, *const u16, *const u16, *const u16, i32) -> *const u16;
pub type ReadFormulaFromSectionFn =
    unsafe extern "system" fn(*mut c_void, *const u16, *const u16, f64) -> f64;

#[repr(C)]
pub struct ApiCallbacks {
    pub read_string: ReadStringFn,
    pub read_string_from_section: ReadStringFromSectionFn,
    pub read_formula: ReadFormulaFn,
    pub read_formula_from_section: ReadFormulaFromSectionFn,
    pub replace_variables: ReplaceVariablesFn,
    pub path_to_absolute: PathToAbsoluteFn,
    pub execute: ExecuteFn,
    pub get: GetFn,
    pub log: LogFn,
    pub log_simple: LogSimpleFn,
}

#[repr(C)]
pub struct ApiContext {
    pub callbacks: *const ApiCallbacks,
    pub host: *mut c_void,
}
