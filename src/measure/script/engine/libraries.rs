use super::{ChunkMode, Encodings, Function, Lua, Table, current, decode, encode};
use chrono::{
    DateTime, Local, Locale, Utc,
    format::{Item, StrftimeItems},
};
use mlua::{LuaString, MultiValue, Value};
use std::cell::Cell;
use std::rc::Rc;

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
    let locale = Rc::new(Cell::new(Locale::POSIX));
    let selected = Rc::clone(&locale);
    os.raw_set(
        "setlocale",
        lua.create_function(
            move |_, (name, category): (Option<String>, Option<String>)| {
                if !matches!(category.as_deref(), None | Some("time" | "all")) {
                    return Ok(None);
                }
                let next = match name.as_deref() {
                    None => selected.get(),
                    Some("") => crate::system_locale(),
                    Some("C" | "POSIX") => Locale::POSIX,
                    Some(raw) => {
                        let Ok(parsed) = Locale::try_from(raw.replace('-', "_").as_str()) else {
                            return Ok(None);
                        };
                        parsed
                    }
                };
                selected.set(next);
                Ok(Some(if next == Locale::POSIX {
                    "C".to_owned()
                } else {
                    next.to_string()
                }))
            },
        )?,
    )?;
    let date: Function = native.raw_get("date")?;
    os.raw_set(
        "date",
        lua.create_function(
            move |lua, (format, stamp): (Option<LuaString>, Option<i64>)| {
                let encoding = current(&encodings);
                let format = format
                    .map(|s| decode(&s.as_bytes(), encoding))
                    .transpose()?
                    .unwrap_or_else(|| "%c".to_owned());
                let stamp = stamp.unwrap_or_else(|| Utc::now().timestamp());
                if !(0..=32_535_215_999).contains(&stamp) {
                    return Ok(Value::Nil);
                }
                if matches!(format.as_str(), "*t" | "!*t") {
                    return date.call::<Value>((format, stamp));
                }
                let Some(utc) = DateTime::from_timestamp(stamp, 0) else {
                    return Ok(Value::Nil);
                };
                let (time, mask) = match format.strip_prefix('!') {
                    Some(mask) => (utc.fixed_offset(), mask),
                    None => (utc.with_timezone(&Local).fixed_offset(), format.as_str()),
                };
                let mask = crate::measure::time::translate(mask);
                if StrftimeItems::new(&mask).any(|item| matches!(item, Item::Error)) {
                    return Err(mlua::Error::runtime("invalid os.date format"));
                }
                let text = time.format_localized(&mask, locale.get()).to_string();
                Ok(Value::String(encode(lua, &text, encoding)?))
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
