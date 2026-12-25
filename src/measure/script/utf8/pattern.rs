use super::{bytes, optional_integer, truthy};
use mlua::{Function, Lua, MultiValue, Table, Value, Variadic};
use std::cell::Cell;
use std::rc::Rc;
use unicode_properties::{GeneralCategory, GeneralCategoryGroup, UnicodeGeneralCategory};

const ESC: char = '%';
const MAX_CAPTURES: usize = 32;
const MAX_DEPTH: usize = 200;
const SPECIALS: &str = "^$*+?.([%-";

#[derive(Clone, Copy)]
enum Capture {
    Unfinished(usize),
    Position(usize),
    Finished(usize, usize),
}

struct Matcher<'a> {
    source: &'a [char],
    pattern: &'a [char],
    captures: Vec<Capture>,
    depth: usize,
}

pub(super) fn register(lua: &Lua, string: &Table) -> mlua::Result<()> {
    string.raw_set("ucfind", lua.create_function(ucfind)?)?;
    string.raw_set("ucmatch", lua.create_function(ucmatch)?)?;
    string.raw_set("ucgmatch", lua.create_function(ucgmatch)?)?;
    string.raw_set("ucgsub", lua.create_function(ucgsub)?)?;
    Ok(())
}

fn text(lua: &Lua, value: Option<&Value>) -> mlua::Result<Vec<char>> {
    let bytes = bytes(lua, value)?;
    let text =
        std::str::from_utf8(&bytes).map_err(|_| mlua::Error::runtime("invalid UTF-8 code"))?;
    Ok(text.chars().collect())
}

fn string_value(lua: &Lua, chars: &[char]) -> mlua::Result<Value> {
    let text: String = chars.iter().collect();
    Ok(Value::String(lua.create_string(text)?))
}

fn decode_string(text: &mlua::LuaString) -> mlua::Result<Vec<char>> {
    let bytes = text.as_bytes();
    let text =
        std::str::from_utf8(&bytes).map_err(|_| mlua::Error::runtime("invalid UTF-8 code"))?;
    Ok(text.chars().collect())
}

fn initial_position(index: i64, len: usize) -> Option<usize> {
    if index > 0 {
        let start = index - 1;
        (start <= len as i64).then_some(start as usize)
    } else {
        Some(len.saturating_sub(index.unsigned_abs() as usize))
    }
}

fn has_specials(pattern: &[char]) -> bool {
    pattern.iter().any(|ch| SPECIALS.contains(*ch))
}

fn find_plain(source: &[char], pattern: &[char], start: usize) -> Option<usize> {
    if pattern.is_empty() {
        return Some(start);
    }
    source
        .get(start..)?
        .windows(pattern.len())
        .position(|window| window == pattern)
        .map(|offset| start + offset)
}

fn capture_values(
    lua: &Lua,
    source: &[char],
    captures: &[Capture],
    whole: Option<(usize, usize)>,
) -> mlua::Result<Vec<Value>> {
    if captures.is_empty() {
        return whole
            .map(|(start, end)| string_value(lua, &source[start..end]))
            .transpose()
            .map(|value| value.into_iter().collect());
    }
    captures
        .iter()
        .map(|capture| match *capture {
            Capture::Position(position) => Ok(Value::Integer((position + 1) as i64)),
            Capture::Finished(start, end) => string_value(lua, &source[start..end]),
            Capture::Unfinished(_) => Err(mlua::Error::runtime("unfinished capture")),
        })
        .collect()
}

fn one_capture_value(
    lua: &Lua,
    source: &[char],
    captures: &[Capture],
    index: usize,
    whole: (usize, usize),
) -> mlua::Result<Value> {
    if index >= captures.len() {
        if index == 0 {
            return string_value(lua, &source[whole.0..whole.1]);
        }
        return Err(mlua::Error::runtime("invalid capture index"));
    }
    match captures[index] {
        Capture::Position(position) => Ok(Value::Integer((position + 1) as i64)),
        Capture::Finished(start, end) => string_value(lua, &source[start..end]),
        Capture::Unfinished(_) => Err(mlua::Error::runtime("unfinished capture")),
    }
}

fn find_aux(lua: &Lua, args: Variadic<Value>, find: bool) -> mlua::Result<MultiValue> {
    let source = text(lua, args.first())?;
    let pattern = text(lua, args.get(1))?;
    let mut index = optional_integer(lua, args.get(2), 1)?;
    if index == 0 {
        index = 1;
    }
    let Some(mut position) = initial_position(index, source.len()) else {
        return Ok(MultiValue::from_vec(vec![Value::Nil]));
    };
    let plain = find && (truthy(args.get(3)) || !has_specials(&pattern));
    if plain {
        if let Some(found) = find_plain(&source, &pattern, position) {
            return Ok(MultiValue::from_vec(vec![
                Value::Integer((found + 1) as i64),
                Value::Integer((found + pattern.len()) as i64),
            ]));
        }
        return Ok(MultiValue::from_vec(vec![Value::Nil]));
    }
    let anchor = pattern.first() == Some(&'^');
    let pattern = if anchor { &pattern[1..] } else { &pattern[..] };
    loop {
        let mut matcher = Matcher::new(&source, pattern);
        if let Some(end) = matcher.match_at(position, 0)? {
            let mut values = Vec::new();
            if find {
                values.push(Value::Integer((position + 1) as i64));
                values.push(Value::Integer(end as i64));
                values.extend(capture_values(lua, &source, &matcher.captures, None)?);
            } else {
                values.extend(capture_values(
                    lua,
                    &source,
                    &matcher.captures,
                    Some((position, end)),
                )?);
            }
            return Ok(MultiValue::from_vec(values));
        }
        if anchor || position == source.len() {
            break;
        }
        position += 1;
    }
    Ok(MultiValue::from_vec(vec![Value::Nil]))
}

fn ucfind(lua: &Lua, args: Variadic<Value>) -> mlua::Result<MultiValue> {
    find_aux(lua, args, true)
}

fn ucmatch(lua: &Lua, args: Variadic<Value>) -> mlua::Result<MultiValue> {
    find_aux(lua, args, false)
}

fn ucgmatch(lua: &Lua, args: Variadic<Value>) -> mlua::Result<Function> {
    let source = text(lua, args.first())?;
    let pattern = text(lua, args.get(1))?;
    let position = Rc::new(Cell::new(0usize));
    lua.create_function(move |lua, _: Variadic<Value>| {
        let mut current = position.get();
        while current <= source.len() {
            let mut matcher = Matcher::new(&source, &pattern);
            if let Some(end) = matcher.match_at(current, 0)? {
                position.set(if end == current { current + 1 } else { end });
                return Ok(MultiValue::from_vec(capture_values(
                    lua,
                    &source,
                    &matcher.captures,
                    Some((current, end)),
                )?));
            }
            if current == source.len() {
                break;
            }
            current += 1;
        }
        position.set(source.len() + 1);
        Ok(MultiValue::new())
    })
}

fn replacement_value(lua: &Lua, value: Value, original: &[char]) -> mlua::Result<Vec<char>> {
    if matches!(value, Value::Nil | Value::Boolean(false)) {
        return Ok(original.to_vec());
    }
    let Some(text) = lua.coerce_string(value.clone())? else {
        return Err(mlua::Error::runtime(format!(
            "invalid replacement value (a {})",
            value.type_name()
        )));
    };
    decode_string(&text)
}

fn expand_replacement(
    lua: &Lua,
    source: &[char],
    captures: &[Capture],
    whole: (usize, usize),
    replacement: &[char],
) -> mlua::Result<Vec<char>> {
    let mut output = Vec::new();
    let mut index = 0;
    while index < replacement.len() {
        let ch = replacement[index];
        index += 1;
        if ch != ESC {
            output.push(ch);
            continue;
        }
        let Some(&escaped) = replacement.get(index) else {
            return Err(mlua::Error::runtime(
                "invalid use of '%' in replacement string",
            ));
        };
        index += 1;
        match escaped {
            '%' => output.push('%'),
            '0' => output.extend_from_slice(&source[whole.0..whole.1]),
            '1'..='9' => {
                let capture = (escaped as u32 - '1' as u32) as usize;
                let value = one_capture_value(lua, source, captures, capture, whole)?;
                let Some(text) = lua.coerce_string(value)? else {
                    return Err(mlua::Error::runtime(
                        "invalid replacement value (a boolean)",
                    ));
                };
                output.extend(decode_string(&text)?);
            }
            _ => {
                return Err(mlua::Error::runtime(
                    "invalid use of '%' in replacement string",
                ));
            }
        }
    }
    Ok(output)
}

fn apply_replacement(
    lua: &Lua,
    source: &[char],
    captures: &[Capture],
    whole: (usize, usize),
    replacement: &Value,
) -> mlua::Result<Vec<char>> {
    match replacement {
        Value::String(_) | Value::Integer(_) | Value::Number(_) => {
            let Some(text) = lua.coerce_string(replacement.clone())? else {
                return Err(mlua::Error::runtime("string/function/table expected"));
            };
            let replacement = decode_string(&text)?;
            expand_replacement(lua, source, captures, whole, &replacement)
        }
        Value::Function(function) => {
            let arguments = capture_values(lua, source, captures, Some(whole))?;
            let value = function.call::<Value>(MultiValue::from_vec(arguments))?;
            replacement_value(lua, value, &source[whole.0..whole.1])
        }
        Value::Table(table) => {
            let key = one_capture_value(lua, source, captures, 0, whole)?;
            let value = table.get::<Value>(key)?;
            replacement_value(lua, value, &source[whole.0..whole.1])
        }
        _ => Err(mlua::Error::runtime("string/function/table expected")),
    }
}

fn ucgsub(lua: &Lua, args: Variadic<Value>) -> mlua::Result<MultiValue> {
    let source = text(lua, args.first())?;
    let pattern = text(lua, args.get(1))?;
    let replacement = args
        .get(2)
        .cloned()
        .ok_or_else(|| mlua::Error::runtime("string/function/table expected"))?;
    if !matches!(
        replacement,
        Value::String(_)
            | Value::Integer(_)
            | Value::Number(_)
            | Value::Function(_)
            | Value::Table(_)
    ) {
        return Err(mlua::Error::runtime("string/function/table expected"));
    }
    let max = optional_integer(lua, args.get(3), source.len() as i64 + 1)?;
    let anchor = pattern.first() == Some(&'^');
    let pattern = if anchor { &pattern[1..] } else { &pattern[..] };
    let mut output = Vec::new();
    let mut position = 0usize;
    let mut count = 0i64;
    while count < max {
        let mut matcher = Matcher::new(&source, pattern);
        let matched = matcher.match_at(position, 0)?;
        if let Some(end) = matched {
            count += 1;
            output.extend(apply_replacement(
                lua,
                &source,
                &matcher.captures,
                (position, end),
                &replacement,
            )?);
            if end > position {
                position = end;
            } else if position < source.len() {
                output.push(source[position]);
                position += 1;
            } else {
                break;
            }
        } else if position < source.len() {
            output.push(source[position]);
            position += 1;
        } else {
            break;
        }
        if anchor {
            break;
        }
    }
    output.extend_from_slice(&source[position..]);
    Ok(MultiValue::from_vec(vec![
        string_value(lua, &output)?,
        Value::Integer(count),
    ]))
}

fn is_punctuation(ch: char) -> bool {
    matches!(
        ch.general_category(),
        GeneralCategory::ConnectorPunctuation
            | GeneralCategory::DashPunctuation
            | GeneralCategory::OpenPunctuation
            | GeneralCategory::ClosePunctuation
            | GeneralCategory::InitialPunctuation
            | GeneralCategory::FinalPunctuation
            | GeneralCategory::OtherPunctuation
            | GeneralCategory::ModifierSymbol
            | GeneralCategory::CurrencySymbol
            | GeneralCategory::MathSymbol
    )
}

fn is_control(ch: char) -> bool {
    matches!(
        ch.general_category(),
        GeneralCategory::Control | GeneralCategory::Format
    )
}

fn is_digit(ch: char) -> bool {
    ch.general_category() == GeneralCategory::DecimalNumber
}

fn is_number(ch: char) -> bool {
    ch.general_category_group() == GeneralCategoryGroup::Number
}

fn is_mark(ch: char) -> bool {
    ch.general_category_group() == GeneralCategoryGroup::Mark
}

fn is_graph(ch: char) -> bool {
    !ch.is_whitespace()
        && !matches!(
            ch.general_category(),
            GeneralCategory::Control
                | GeneralCategory::Format
                | GeneralCategory::Surrogate
                | GeneralCategory::PrivateUse
                | GeneralCategory::Unassigned
        )
}

fn is_xdigit(ch: char) -> bool {
    ch.is_ascii_hexdigit()
        || matches!(
            ch,
            '\u{FF10}'..='\u{FF19}' | '\u{FF21}'..='\u{FF26}' | '\u{FF41}'..='\u{FF46}'
        )
}

fn match_class(ch: char, class: char) -> bool {
    let lower = class.to_lowercase().next().unwrap_or(class);
    let result = match lower {
        'a' => ch.is_alphabetic(),
        'c' => is_control(ch),
        'd' => is_digit(ch),
        'l' => ch.is_lowercase(),
        'p' => is_punctuation(ch),
        's' => ch.is_whitespace(),
        't' => is_mark(ch),
        'u' => ch.is_uppercase(),
        'x' => is_xdigit(ch),
        'g' => is_graph(ch),
        'w' => ch.is_alphabetic() || is_number(ch),
        'z' => ch == '\0',
        _ => return class == ch,
    };
    if class.is_lowercase() {
        result
    } else {
        !result
    }
}

impl<'a> Matcher<'a> {
    fn new(source: &'a [char], pattern: &'a [char]) -> Self {
        Self {
            source,
            pattern,
            captures: Vec::new(),
            depth: MAX_DEPTH,
        }
    }

    fn class_end(&self, mut position: usize) -> mlua::Result<usize> {
        match self.pattern[position] {
            ESC => {
                if position + 1 >= self.pattern.len() {
                    return Err(mlua::Error::runtime("malformed pattern (ends with '%')"));
                }
                Ok(position + 2)
            }
            '[' => {
                position += 1;
                if self.pattern.get(position) == Some(&'^') {
                    position += 1;
                }
                loop {
                    if position >= self.pattern.len() {
                        return Err(mlua::Error::runtime("malformed pattern (missing ']')"));
                    }
                    let ch = self.pattern[position];
                    position += 1;
                    if ch == ESC && position < self.pattern.len() {
                        position += 1;
                    }
                    if position < self.pattern.len() && self.pattern[position] == ']' {
                        return Ok(position + 1);
                    }
                }
            }
            _ => Ok(position + 1),
        }
    }

    fn match_bracket_class(&self, ch: char, start: usize, closing: usize) -> bool {
        let mut signature = true;
        let mut position = start + 1;
        if self.pattern.get(position) == Some(&'^') {
            signature = false;
            position += 1;
        }
        while position < closing {
            let current = self.pattern[position];
            position += 1;
            if current == ESC {
                let class = self.pattern[position];
                position += 1;
                if match_class(ch, class) {
                    return signature;
                }
            } else if position + 1 < closing && self.pattern[position] == '-' {
                let end = self.pattern[position + 1];
                position += 2;
                if current <= ch && ch <= end {
                    return signature;
                }
            } else if current == ch {
                return signature;
            }
        }
        !signature
    }

    fn single_match(&self, source: usize, pattern: usize, end: usize) -> bool {
        let Some(&ch) = self.source.get(source) else {
            return false;
        };
        match self.pattern[pattern] {
            '.' => true,
            ESC => match_class(ch, self.pattern[pattern + 1]),
            '[' => self.match_bracket_class(ch, pattern, end - 1),
            expected => expected == ch,
        }
    }

    fn max_expand(
        &mut self,
        start: usize,
        pattern: usize,
        end: usize,
    ) -> mlua::Result<Option<usize>> {
        let mut matched = start;
        while self.single_match(matched, pattern, end) {
            matched += 1;
        }
        loop {
            if let Some(result) = self.match_at(matched, end + 1)? {
                return Ok(Some(result));
            }
            if start == matched {
                return Ok(None);
            }
            matched -= 1;
        }
    }

    fn min_expand(
        &mut self,
        mut start: usize,
        pattern: usize,
        end: usize,
    ) -> mlua::Result<Option<usize>> {
        loop {
            if let Some(result) = self.match_at(start, end + 1)? {
                return Ok(Some(result));
            }
            if self.single_match(start, pattern, end) {
                start += 1;
            } else {
                return Ok(None);
            }
        }
    }

    fn start_capture(
        &mut self,
        start: usize,
        pattern: usize,
        capture: Capture,
    ) -> mlua::Result<Option<usize>> {
        if self.captures.len() >= MAX_CAPTURES {
            return Err(mlua::Error::runtime("too many captures"));
        }
        self.captures.push(capture);
        let result = self.match_at(start, pattern)?;
        if result.is_none() {
            self.captures.pop();
        }
        Ok(result)
    }

    fn end_capture(&mut self, start: usize, pattern: usize) -> mlua::Result<Option<usize>> {
        let Some(index) = self
            .captures
            .iter()
            .rposition(|capture| matches!(capture, Capture::Unfinished(_)))
        else {
            return Err(mlua::Error::runtime("invalid pattern capture"));
        };
        let Capture::Unfinished(capture_start) = self.captures[index] else {
            unreachable!()
        };
        self.captures[index] = Capture::Finished(capture_start, start);
        let result = self.match_at(start, pattern)?;
        if result.is_none() {
            self.captures[index] = Capture::Unfinished(capture_start);
        }
        Ok(result)
    }

    fn match_capture(&self, start: usize, digit: char) -> mlua::Result<Option<usize>> {
        let Some(index) = digit.to_digit(10).and_then(|digit| digit.checked_sub(1)) else {
            return Err(mlua::Error::runtime(format!(
                "invalid capture index %{digit}"
            )));
        };
        let Some(capture) = self.captures.get(index as usize).copied() else {
            return Err(mlua::Error::runtime(format!(
                "invalid capture index %{digit}"
            )));
        };
        match capture {
            Capture::Unfinished(_) => Err(mlua::Error::runtime(format!(
                "invalid capture index %{digit}"
            ))),
            Capture::Position(_) => Ok(None),
            Capture::Finished(capture_start, capture_end) => {
                let len = capture_end - capture_start;
                if start + len <= self.source.len()
                    && self.source[start..start + len] == self.source[capture_start..capture_end]
                {
                    Ok(Some(start + len))
                } else {
                    Ok(None)
                }
            }
        }
    }

    fn match_balance(
        &self,
        start: usize,
        mut pattern: usize,
    ) -> mlua::Result<Option<(usize, usize)>> {
        let Some(&begin) = self.pattern.get(pattern) else {
            return Err(mlua::Error::runtime(
                "malformed pattern (missing arguments to '%b')",
            ));
        };
        pattern += 1;
        let Some(&end) = self.pattern.get(pattern) else {
            return Err(mlua::Error::runtime(
                "malformed pattern (missing arguments to '%b')",
            ));
        };
        pattern += 1;
        if self.source.get(start) != Some(&begin) {
            return Ok(None);
        }
        let mut current = start + 1;
        let mut depth = 1usize;
        while current < self.source.len() {
            let ch = self.source[current];
            current += 1;
            if ch == end {
                depth -= 1;
                if depth == 0 {
                    return Ok(Some((current, pattern)));
                }
            } else if ch == begin {
                depth += 1;
            }
        }
        Ok(None)
    }

    fn match_at(&mut self, start: usize, pattern: usize) -> mlua::Result<Option<usize>> {
        if self.depth == 0 {
            return Err(mlua::Error::runtime("pattern too complex"));
        }
        self.depth -= 1;
        let result = self.match_inner(start, pattern);
        self.depth += 1;
        result
    }

    fn match_inner(
        &mut self,
        mut source: usize,
        mut pattern: usize,
    ) -> mlua::Result<Option<usize>> {
        loop {
            if pattern == self.pattern.len() {
                return Ok(Some(source));
            }
            let ch = self.pattern[pattern];
            match ch {
                '(' => {
                    if self.pattern.get(pattern + 1) == Some(&')') {
                        return self.start_capture(source, pattern + 2, Capture::Position(source));
                    }
                    return self.start_capture(source, pattern + 1, Capture::Unfinished(source));
                }
                ')' => return self.end_capture(source, pattern + 1),
                '$' if pattern + 1 == self.pattern.len() => {
                    return Ok((source == self.source.len()).then_some(source));
                }
                ESC => {
                    let previous = pattern;
                    let escaped = self.pattern.get(pattern + 1).copied();
                    match escaped {
                        Some('b') => {
                            let Some((end, next_pattern)) =
                                self.match_balance(source, pattern + 2)?
                            else {
                                return Ok(None);
                            };
                            source = end;
                            pattern = next_pattern;
                            continue;
                        }
                        Some('f') => {
                            if self.pattern.get(pattern + 2) != Some(&'[') {
                                return Err(mlua::Error::runtime(
                                    "missing '[' after '%f' in pattern",
                                ));
                            }
                            let end = self.class_end(pattern + 2)?;
                            let previous_char = if source == 0 {
                                '\0'
                            } else {
                                self.source[source - 1]
                            };
                            let current_char = self.source.get(source).copied().unwrap_or('\0');
                            if !self.match_bracket_class(previous_char, pattern + 2, end - 1)
                                && self.match_bracket_class(current_char, pattern + 2, end - 1)
                            {
                                pattern = end;
                                continue;
                            }
                            return Ok(None);
                        }
                        Some(digit @ '0'..='9') => {
                            let Some(end) = self.match_capture(source, digit)? else {
                                return Ok(None);
                            };
                            source = end;
                            pattern += 2;
                            continue;
                        }
                        _ => pattern = previous,
                    }
                }
                _ => {}
            }
            let end = self.class_end(pattern)?;
            if !self.single_match(source, pattern, end) {
                if matches!(self.pattern.get(end), Some('*' | '?' | '-')) {
                    pattern = end + 1;
                    continue;
                }
                return Ok(None);
            }
            let next_source = source + 1;
            match self.pattern.get(end).copied() {
                Some('?') => {
                    let next_pattern = end + 1;
                    if let Some(result) = self.match_at(next_source, next_pattern)? {
                        return Ok(Some(result));
                    }
                    pattern = next_pattern;
                }
                Some('+') => {
                    return self.max_expand(next_source, pattern, end);
                }
                Some('*') => {
                    return self.max_expand(source, pattern, end);
                }
                Some('-') => {
                    return self.min_expand(source, pattern, end);
                }
                _ => {
                    source = next_source;
                    pattern = end;
                }
            }
        }
    }
}
