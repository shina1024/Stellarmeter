mod pattern;

use mlua::{Lua, MultiValue, Table, Value, Variadic};
use unicode_properties::{GeneralCategoryGroup, UnicodeGeneralCategory};

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let string: Table = lua.globals().raw_get("string")?;
    string.raw_set("uclen", lua.create_function(uclen)?)?;
    string.raw_set("ucsub", lua.create_function(ucsub)?)?;
    string.raw_set("ucreverse", lua.create_function(ucreverse)?)?;
    string.raw_set("uclower", lua.create_function(uclower)?)?;
    string.raw_set("ucupper", lua.create_function(ucupper)?)?;
    string.raw_set("ucbyte", lua.create_function(ucbyte)?)?;
    string.raw_set("ucchar", lua.create_function(ucchar)?)?;
    pattern::register(lua, &string)?;
    Ok(())
}

fn bytes(lua: &Lua, value: Option<&Value>) -> mlua::Result<Vec<u8>> {
    let Some(value) = value else {
        return Err(mlua::Error::runtime("string expected"));
    };
    let Some(value) = lua.coerce_string(value.clone())? else {
        return Err(mlua::Error::runtime("string expected"));
    };
    Ok(value.as_bytes().to_vec())
}

fn optional_integer(lua: &Lua, value: Option<&Value>, default: i64) -> mlua::Result<i64> {
    let Some(value) = value.filter(|value| !matches!(value, Value::Nil)) else {
        return Ok(default);
    };
    let Some(value) = integer(lua, value)? else {
        return Err(mlua::Error::runtime("number expected"));
    };
    Ok(value)
}

fn required_integer(lua: &Lua, value: Option<&Value>) -> mlua::Result<i64> {
    let Some(value) = value else {
        return Err(mlua::Error::runtime("number expected"));
    };
    let Some(value) = integer(lua, value)? else {
        return Err(mlua::Error::runtime("number expected"));
    };
    Ok(value)
}

fn integer(lua: &Lua, value: &Value) -> mlua::Result<Option<i64>> {
    if let Value::Integer(value) = value {
        return Ok(Some(*value));
    }
    let Some(number) = lua.coerce_number(value.clone())? else {
        return Ok(None);
    };
    let number = number.trunc();
    if number.is_finite() && number >= i64::MIN as f64 && number < -(i64::MIN as f64) {
        Ok(Some(number as i64))
    } else {
        Ok(None)
    }
}

pub(super) fn truthy(value: Option<&Value>) -> bool {
    !matches!(value, None | Some(Value::Nil) | Some(Value::Boolean(false)))
}

fn byte_relative(position: i64, len: i64) -> i64 {
    if position >= 0 {
        position
    } else if i128::from(position).unsigned_abs() > len as u128 {
        0
    } else {
        len + position + 1
    }
}

fn chars(bytes: &[u8]) -> mlua::Result<Vec<(usize, usize, char)>> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| mlua::Error::runtime("invalid UTF-8 code"))?;
    Ok(text
        .char_indices()
        .map(|(start, ch)| (start, start + ch.len_utf8(), ch))
        .collect())
}

fn char_range(position: i64, end: i64, len: usize) -> (usize, usize) {
    let len = len as i64;
    let start = if position > 0 {
        (position - 1).min(len)
    } else if position == 0 {
        0
    } else {
        (len + position).max(0)
    };
    let end = if end > 0 {
        end.min(len)
    } else if end == 0 {
        0
    } else {
        (len + end + 1).max(0)
    };
    (start as usize, end as usize)
}

fn uclen(lua: &Lua, args: Variadic<Value>) -> mlua::Result<MultiValue> {
    let bytes = bytes(lua, args.first())?;
    let len = bytes.len() as i64;
    let start = byte_relative(optional_integer(lua, args.get(1), 1)?, len);
    let end = byte_relative(optional_integer(lua, args.get(2), len)?, len);
    if start < 1 || start - 1 > len || end > len {
        return Err(mlua::Error::runtime("position out of bounds"));
    }
    let start = (start - 1) as usize;
    let end = end as usize;
    if end <= start {
        return Ok(MultiValue::from_vec(vec![Value::Integer(0)]));
    }
    let slice = &bytes[start..end];
    let lax = truthy(args.get(3));
    if lax {
        let mut count = 0i64;
        let mut index = 0;
        while index < slice.len() {
            index += 1;
            while index < slice.len() && (slice[index] & 0xc0) == 0x80 {
                index += 1;
            }
            count += 1;
        }
        return Ok(MultiValue::from_vec(vec![Value::Integer(count)]));
    }
    let mut count = 0i64;
    let mut offset = 0;
    while offset < slice.len() {
        match std::str::from_utf8(&slice[offset..]) {
            Ok(valid) => {
                count += valid.chars().count() as i64;
                break;
            }
            Err(error) if error.valid_up_to() == 0 => {
                return Ok(MultiValue::from_vec(vec![
                    Value::Nil,
                    Value::Integer((start + offset + 1) as i64),
                ]));
            }
            Err(error) => {
                let valid = std::str::from_utf8(&slice[offset..offset + error.valid_up_to()])
                    .expect("valid_up_to always ends on a UTF-8 boundary");
                count += valid.chars().count() as i64;
                offset += error.valid_up_to();
            }
        }
    }
    Ok(MultiValue::from_vec(vec![Value::Integer(count)]))
}

fn ucsub(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Value> {
    let bytes = bytes(lua, args.first())?;
    let chars = chars(&bytes)?;
    let position = required_integer(lua, args.get(1))?;
    let end = optional_integer(lua, args.get(2), -1)?;
    let (start, end) = char_range(position, end, chars.len());
    if start >= end {
        return Ok(Value::String(lua.create_string("")?));
    }
    let byte_start = chars[start].0;
    let byte_end = chars.get(end).map_or(bytes.len(), |char| char.0);
    Ok(Value::String(
        lua.create_string(&bytes[byte_start..byte_end])?,
    ))
}

fn ucreverse(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Value> {
    let bytes = bytes(lua, args.first())?;
    let lax = truthy(args.get(1));
    if lax {
        let mut result = Vec::with_capacity(bytes.len());
        let mut end = bytes.len();
        while end > 0 {
            let mut start = end - 1;
            while start > 0 && (bytes[start] & 0xc0) == 0x80 {
                start -= 1;
            }
            result.extend_from_slice(&bytes[start..end]);
            end = start;
        }
        return Ok(Value::String(lua.create_string(&result)?));
    }
    let chars = chars(&bytes)?;
    let mut result = Vec::with_capacity(bytes.len());
    let mut end = bytes.len();
    for (start, _, ch) in chars.into_iter().rev() {
        if ch.general_category_group() != GeneralCategoryGroup::Mark {
            result.extend_from_slice(&bytes[start..end]);
            end = start;
        }
    }
    Ok(Value::String(lua.create_string(&result)?))
}

fn case_convert(lua: &Lua, args: Variadic<Value>, upper: bool) -> mlua::Result<Value> {
    let Some(value) = args.first() else {
        return Err(mlua::Error::runtime("number/string expected"));
    };
    let convert = |ch: char| {
        if upper {
            simple_upper(ch)
        } else {
            simple_lower(ch)
        }
    };
    match value {
        Value::Integer(_) | Value::Number(_) => {
            let Some(code) = integer(lua, value)? else {
                return Err(mlua::Error::runtime("number/string expected"));
            };
            let Some(ch) = u32::try_from(code).ok().and_then(char::from_u32) else {
                return Ok(Value::Integer(code));
            };
            let mapped = convert(ch);
            Ok(Value::Integer(mapped as i64))
        }
        Value::String(_) => {
            let bytes = bytes(lua, Some(value))?;
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| mlua::Error::runtime("invalid UTF-8 code"))?;
            let text: String = text.chars().map(convert).collect();
            Ok(Value::String(lua.create_string(text)?))
        }
        _ => Err(mlua::Error::runtime("number/string expected")),
    }
}

fn simple_lower(ch: char) -> char {
    ch.to_lowercase().next().unwrap_or(ch)
}

fn simple_upper(ch: char) -> char {
    let mut mapped = ch.to_uppercase();
    let first = mapped.next().unwrap_or(ch);
    if mapped.next().is_none() {
        return first;
    }
    match ch as u32 {
        0x1f80..=0x1f87 | 0x1f90..=0x1f97 | 0x1fa0..=0x1fa7 => {
            char::from_u32(ch as u32 + 8).unwrap_or(ch)
        }
        0x1fb3 | 0x1fc3 | 0x1ff3 => char::from_u32(ch as u32 + 9).unwrap_or(ch),
        _ => ch,
    }
}

fn uclower(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Value> {
    case_convert(lua, args, false)
}

fn ucupper(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Value> {
    case_convert(lua, args, true)
}

fn ucbyte(lua: &Lua, args: Variadic<Value>) -> mlua::Result<MultiValue> {
    let bytes = bytes(lua, args.first())?;
    let chars = chars(&bytes)?;
    let position = optional_integer(lua, args.get(1), 1)?;
    let end = optional_integer(lua, args.get(2), position)?;
    let (start, end) = char_range(position, end, chars.len());
    Ok(MultiValue::from_vec(
        chars[start..end]
            .iter()
            .map(|(_, _, ch)| Value::Integer(*ch as u32 as i64))
            .collect(),
    ))
}

fn encode(code: u32, output: &mut Vec<u8>) {
    if code < 0x80 {
        output.push(code as u8);
        return;
    }
    let mut value = code;
    let mut buffer = [0u8; 4];
    let mut count = 0usize;
    let mut mask = 0x3f;
    loop {
        buffer[3 - count] = 0x80 | (value & 0x3f) as u8;
        count += 1;
        value >>= 6;
        mask >>= 1;
        if value <= mask {
            break;
        }
    }
    buffer[3 - count] = ((!mask << 1) | value) as u8;
    output.extend_from_slice(&buffer[3 - count..]);
}

fn ucchar(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Value> {
    let mut result = Vec::with_capacity(args.len());
    for value in args.iter() {
        let code = required_integer(lua, Some(value))?;
        if !(0..=0x10ffff).contains(&code) {
            return Err(mlua::Error::runtime("value out of range"));
        }
        encode(code as u32, &mut result);
    }
    Ok(Value::String(lua.create_string(&result)?))
}
