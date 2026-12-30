use super::{ChunkMode, Encodings, Function, Lua, Table, current, decode, encode};
use chrono::Utc;
use mlua::{LuaString, MultiValue, Value};
use std::ffi::c_char;
use std::rc::Rc;

const EINVAL: i32 = 22;

#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
}

type InvalidParameterHandler =
    Option<unsafe extern "C" fn(*const u16, *const u16, *const u16, u32, usize)>;

unsafe extern "C" {
    fn _gmtime64_s(tm: *mut Tm, time: *const i64) -> i32;
    fn _localtime64_s(tm: *mut Tm, time: *const i64) -> i32;
    fn strftime(s: *mut c_char, max: usize, format: *const c_char, tm: *const Tm) -> usize;
    fn _set_thread_local_invalid_parameter_handler(
        handler: InvalidParameterHandler,
    ) -> InvalidParameterHandler;
    fn _errno() -> *mut i32;
}

struct InvalidParameterGuard(InvalidParameterHandler);

impl InvalidParameterGuard {
    fn silence() -> Self {
        let previous =
            unsafe { _set_thread_local_invalid_parameter_handler(Some(ignore_invalid_parameter)) };
        Self(previous)
    }
}

impl Drop for InvalidParameterGuard {
    fn drop(&mut self) {
        unsafe {
            _set_thread_local_invalid_parameter_handler(self.0);
        }
    }
}

unsafe extern "C" fn ignore_invalid_parameter(
    _: *const u16,
    _: *const u16,
    _: *const u16,
    _: u32,
    _: usize,
) {
}

fn protected_call(native: &Function, args: MultiValue) -> mlua::Result<MultiValue> {
    let result = native.call::<MultiValue>(args)?;
    if matches!(result.front(), Some(Value::Boolean(false)))
        && let Some(Value::Error(error)) = result.get(1)
        && super::super::is_limit_error(error)
    {
        return Err((**error).clone());
    }
    Ok(result)
}

pub(super) fn install(lua: &Lua, encodings: Encodings) -> mlua::Result<()> {
    let globals = lua.globals();
    let native_call: Function = globals.raw_get("pcall")?;
    let call = native_call.clone();
    globals.raw_set(
        "pcall",
        lua.create_function(move |_, args: MultiValue| protected_call(&call, args))?,
    )?;
    globals.raw_set(
        "xpcall",
        lua.create_function(move |lua, (target, handler): (Value, Value)| {
            let mut result = protected_call(&native_call, MultiValue::from_vec(vec![target]))?;
            if matches!(result.front(), Some(Value::Boolean(false))) {
                let error = result.pop_back().unwrap_or(Value::Nil);
                let mut handled =
                    protected_call(&native_call, MultiValue::from_vec(vec![handler, error]))?;
                let message = if matches!(handled.pop_front(), Some(Value::Boolean(true))) {
                    handled.pop_front().unwrap_or(Value::Nil)
                } else {
                    Value::String(lua.create_string("error in error handling")?)
                };
                result.push_back(message);
            }
            Ok(result)
        })?,
    )?;
    let native: Table = globals.raw_get("os")?;
    let os = lua.create_table()?;
    for key in ["time", "clock", "difftime"] {
        os.raw_set(key, native.raw_get::<Function>(key)?)?;
    }
    let environment = Rc::clone(&encodings);
    os.raw_set(
        "getenv",
        lua.create_function(move |lua, key: LuaString| {
            let encoding = current(&environment);
            let key = decode(&key.as_bytes(), encoding)?;
            crate::ini::environment_value(&key)
                .map(|value| encode(lua, &value, encoding))
                .transpose()
        })?,
    )?;
    os.raw_set(
        "setlocale",
        lua.create_function(|_, _: MultiValue| Ok(Value::Nil))?,
    )?;
    let date: Function = native.raw_get("date")?;
    os.raw_set(
        "date",
        lua.create_function(
            move |lua, (format, stamp): (Option<LuaString>, Option<Value>)| {
                let format = format
                    .map(|s| {
                        let bytes = s.as_bytes();
                        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
                        bytes[..end].to_vec()
                    })
                    .unwrap_or_else(|| b"%c".to_vec());
                let stamp = match stamp {
                    None | Some(Value::Nil) => Utc::now().timestamp(),
                    Some(value) => {
                        let kind = value.type_name();
                        let Some(number) = lua.coerce_number(value)? else {
                            return Err(mlua::Error::runtime(format!(
                                "bad argument #2 to 'date' (number expected, got {kind})"
                            )));
                        };
                        number as i64
                    }
                };
                let (utc, mask) = if format.first() == Some(&b'!') {
                    (true, &format[1..])
                } else {
                    (false, format.as_slice())
                };
                if mask == b"*t" {
                    let format = lua.create_string(if utc {
                        b"!*t".as_slice()
                    } else {
                        b"*t".as_slice()
                    })?;
                    return date.call::<Value>((format, stamp));
                }
                if mask.is_empty() {
                    return Ok(Value::String(lua.create_string(b"")?));
                }
                format_date(lua, mask, stamp, utc)
            },
        )?,
    )?;
    globals.raw_set("os", os)?;
    globals.raw_set(
        "loadstring",
        lua.create_function(|lua, (source, name): (LuaString, Option<String>)| {
            let bytes = source.as_bytes();
            if bytes.len() > 1024 * 1024 || bytes.first() == Some(&0x1b) {
                return Ok((None, Some("expected Lua text up to 1 MiB".to_owned())));
            }
            let chunk = lua
                .load(&*bytes)
                .set_mode(ChunkMode::Text)
                .set_name(name.unwrap_or_else(|| "loadstring".to_owned()));
            match chunk.into_function() {
                Ok(function) => Ok((Some(function), None)),
                Err(error @ mlua::Error::SyntaxError { .. }) => Ok((None, Some(error.to_string()))),
                Err(error) => Err(error),
            }
        })?,
    )?;
    Ok(())
}

fn format_date(lua: &Lua, format: &[u8], stamp: i64, utc: bool) -> mlua::Result<Value> {
    let mut tm = Tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
    };
    let result = unsafe {
        if utc {
            _gmtime64_s(&mut tm, &stamp)
        } else {
            _localtime64_s(&mut tm, &stamp)
        }
    };
    if result != 0 {
        return Ok(Value::Nil);
    }
    let mut format_c = Vec::with_capacity(format.len() + 1);
    format_c.extend_from_slice(format);
    format_c.push(0);
    let mut capacity = format
        .iter()
        .map(|&byte| if byte == b'%' { 30usize } else { 1 })
        .sum::<usize>()
        .saturating_add(64)
        .min(16 * 1024 * 1024);
    let _guard = InvalidParameterGuard::silence();
    for _ in 0..4 {
        let mut buffer = vec![0u8; capacity];
        unsafe {
            *_errno() = 0;
        }
        let length = unsafe {
            strftime(
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                format_c.as_ptr().cast(),
                &tm,
            )
        };
        let error = unsafe { *_errno() };
        if error == EINVAL {
            return Ok(Value::String(lua.create_string(b"")?));
        }
        if length > 0 {
            buffer.truncate(length);
            return Ok(Value::String(lua.create_string(&buffer)?));
        }
        capacity = capacity.saturating_mul(2).min(16 * 1024 * 1024);
    }
    Ok(Value::String(lua.create_string(b"")?))
}
