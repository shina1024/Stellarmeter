use crate::{
    ini::Ini,
    measure::{Reading, Readings},
};

pub trait CustomResolver {
    fn custom_function(
        &self,
        caller: &str,
        measure: &str,
        function: &str,
        args: &[String],
    ) -> Option<String>;

    fn inline_lua(
        &self,
        _caller: &str,
        _measure: &str,
        _function: &str,
        _raw_args: &str,
    ) -> Option<String> {
        None
    }

    fn inline_lua_variable(&self, _caller: &str, _measure: &str, _name: &str) -> Option<String> {
        None
    }
}

#[cfg(test)]
pub fn expand(input: &str, values: &Readings, ini: &Ini) -> String {
    expand_input_with("", input, values, ini, None, None)
}

pub fn expand_in(caller: &str, input: &str, values: &Readings, ini: &Ini) -> String {
    expand_input_with(caller, input, values, ini, None, None)
}

pub fn expand_custom_in(
    caller: &str,
    input: &str,
    values: &Readings,
    ini: &Ini,
    custom: &dyn CustomResolver,
) -> String {
    expand_input_with(caller, input, values, ini, None, Some(custom))
}

pub(super) fn expand_option_with(
    caller: &str,
    input: &str,
    values: &Readings,
    ini: &Ini,
    geometry: &mut bool,
    custom: Option<&dyn CustomResolver>,
    size: Option<[i32; 2]>,
) -> String {
    expand_with(
        &Expansion {
            caller,
            values,
            ini,
            field: None,
            custom,
            size,
        },
        input,
        geometry,
        0,
        ExpandScope::All,
    )
}

pub(super) fn expand_keyed_option_with(
    caller: &str,
    input: &str,
    values: &Readings,
    ini: &Ini,
    geometry: &mut bool,
    custom: Option<&dyn CustomResolver>,
    size: Option<[i32; 2]>,
) -> String {
    expand_with(
        &Expansion {
            caller,
            values,
            ini,
            field: None,
            custom,
            size,
        },
        input,
        geometry,
        0,
        ExpandScope::KeyedOnly,
    )
}

pub fn expand_input_with(
    caller: &str,
    input: &str,
    values: &Readings,
    ini: &Ini,
    field: Option<&[String]>,
    custom: Option<&dyn CustomResolver>,
) -> String {
    expand_with(
        &Expansion {
            caller,
            values,
            ini,
            field,
            custom,
            size: None,
        },
        input,
        &mut false,
        0,
        ExpandScope::All,
    )
}

#[derive(Clone, Copy)]
enum ExpandScope {
    All,
    KeyedOnly,
}

struct Expansion<'a> {
    caller: &'a str,
    values: &'a Readings,
    ini: &'a Ini,
    field: Option<&'a [String]>,
    custom: Option<&'a dyn CustomResolver>,
    size: Option<[i32; 2]>,
}

pub(super) fn contains_keyed(input: &str) -> bool {
    input
        .as_bytes()
        .windows(2)
        .any(|pair| pair[0] == b'[' && matches!(pair[1], b'&' | b'#' | b'%' | b'$' | b'\\'))
}

fn expand_with(
    context: &Expansion<'_>,
    input: &str,
    geometry: &mut bool,
    depth: usize,
    scope: ExpandScope,
) -> String {
    if !input.contains('[') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut positions = Vec::new();
    for ch in input.chars() {
        if ch == '[' {
            if positions.len() == 64 {
                return input.to_owned();
            }
            positions.push(out.len());
        } else if ch == ']'
            && let Some(at) = positions.pop()
        {
            let name = &out[at + 1..];
            if matches!(scope, ExpandScope::KeyedOnly)
                && !name.starts_with(['&', '#', '%', '$', '\\', '*'])
            {
                out.push(ch);
                continue;
            }
            let capture = context.field.and_then(|values| {
                let key = name.to_ascii_lowercase();
                let index = if key == "$input" {
                    Some(0)
                } else {
                    key.strip_prefix("$input:match")
                        .and_then(|n| n.parse::<usize>().ok())
                        .filter(|n| *n <= 10)
                };
                index.map(|i| values.get(i).cloned().unwrap_or_default())
            });
            if let Some(v) = capture.or_else(|| resolve(context, name, geometry)) {
                let v = if depth < 10 && (name.starts_with('#') || name.starts_with('&')) {
                    expand_with(context, &v, geometry, depth + 1, scope)
                } else {
                    v
                };
                if at.saturating_add(v.len()) > 8 * 1024 * 1024 {
                    return input.to_owned();
                }
                out.truncate(at);
                out.push_str(&v);
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn resolve(context: &Expansion<'_>, name: &str, geometry: &mut bool) -> Option<String> {
    let Expansion {
        caller,
        values,
        ini,
        custom,
        size,
        ..
    } = *context;
    if let Some(literal) = name.strip_prefix('*').and_then(|n| n.strip_suffix('*')) {
        return Some(format!("[{literal}]"));
    }
    if let Some(variable) = name.strip_prefix('%') {
        return crate::ini::environment_value(variable);
    }
    if let Some(code) = name.strip_prefix('\\') {
        let code = code.trim_start();
        let value = if let Some(hex) = code.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()?
        } else {
            code.parse::<u32>().ok()?
        };
        if (1..=0xfffe).contains(&value) {
            return char::from_u32(value).map(|c| c.to_string());
        }
        return None;
    }
    if name.starts_with('$') {
        return ini.variable(&name.to_ascii_lowercase()).map(str::to_owned);
    }
    if let Some(key) = name.strip_prefix('#') {
        if key.eq_ignore_ascii_case("currentsection") {
            return (!caller.is_empty()).then(|| ini.spelling(caller).to_owned());
        }
        return ini.variable(&key.to_ascii_lowercase()).map(str::to_owned);
    }
    let name = name.strip_prefix('&').unwrap_or(name);
    let (key, params) = name
        .split_once(':')
        .map_or((name, None), |(k, p)| (k, Some(p)));
    let key = key.to_ascii_lowercase();
    if let Some([x, y, w, h]) = ini.meters.get(&key).copied() {
        let [w, h] = size
            .filter(|_| key.eq_ignore_ascii_case(caller))
            .unwrap_or([w, h]);
        let value = match params?.to_ascii_lowercase().as_str() {
            "x" => x,
            "y" => y,
            "w" => w,
            "h" => h,
            "xw" => x.saturating_add(w),
            "yh" => y.saturating_add(h),
            _ => return None,
        };
        *geometry = true;
        return Some(value.to_string());
    }
    let reading = values.get(&key)?;
    let Some(params) = params else {
        return reading.text.clone().or_else(|| {
            reading
                .substitutions
                .apply(crate::formula::format_result(reading.value))
                .ok()
        });
    };
    if params.contains('(') {
        if let Some((function, raw_args)) = inline_call(params)
            && let Some(value) =
                custom.and_then(|custom| custom.inline_lua(caller, &key, function, raw_args))
        {
            return Some(value);
        }
    } else if !numeric_modifier(params)
        && let Some(variable) = inline_variable_name(params)
        && let Some(value) =
            custom.and_then(|custom| custom.inline_lua_variable(caller, &key, variable))
    {
        return Some(value);
    }
    if let Some((function, args)) = custom_call(params) {
        return custom.and_then(|custom| custom.custom_function(caller, &key, function, &args));
    }
    let params = params.to_ascii_lowercase();
    match params.as_str() {
        "timestamp" => Some(reading.timestamp.unwrap_or_default().to_string()),
        "percent" => Some(format!("{:.0}", reading.fraction * 100.)),
        "encodeurl" => Some(encode(reading.text.as_deref().unwrap_or(""))),
        "escaperegexp" => Some(escape(reading.text.as_deref().unwrap_or(""))),
        _ => numeric(reading, &params),
    }
}

fn inline_call(params: &str) -> Option<(&str, &str)> {
    let open = params.find('(')?;
    let function = params[..open].trim();
    if function.is_empty() {
        return None;
    }
    let close = params.rfind(')')?;
    (close >= open).then_some((function, &params[open + 1..close]))
}

fn inline_variable_name(params: &str) -> Option<&str> {
    let name = params.trim();
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_alphabetic() || first == '_')
        || !chars.all(|ch| ch.is_alphanumeric() || ch == '_')
    {
        return None;
    }
    Some(name)
}

fn numeric_modifier(params: &str) -> bool {
    let lower = params.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "timestamp" | "percent" | "encodeurl" | "escaperegexp"
    ) {
        return true;
    }
    let (kind, args) = params.split_once(':').unwrap_or((params, ""));
    let minmax = kind.eq_ignore_ascii_case("minvalue") || kind.eq_ignore_ascii_case("maxvalue");
    let fields = if minmax { args } else { params };
    if fields.trim().is_empty() {
        return true;
    }
    for field in fields.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(divisor) = field.strip_prefix('/') {
            match divisor.trim().parse::<f64>() {
                Ok(scale) if scale.is_finite() && scale != 0. => {}
                _ => return false,
            }
        } else if field == "%" {
            if minmax {
                return false;
            }
        } else if field.parse::<i32>().is_err() {
            return false;
        }
    }
    true
}

fn custom_call(params: &str) -> Option<(&str, Vec<String>)> {
    let open = params.find('(')?;
    let function = params[..open].trim();
    if function.is_empty() {
        return None;
    }
    let args = params[open + 1..].trim_end().strip_suffix(')')?;
    Some((function, custom_args(args)))
}

fn custom_args(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in raw.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                current.push(ch);
            }
            ',' if !quoted => {
                args.push(strip_quotes(&current));
                current.clear();
            }
            _ => current.push(ch),
        }
    }
    args.push(strip_quotes(&current));
    args
}

fn strip_quotes(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(trimmed)
        .to_owned()
}

fn numeric(reading: &Reading, params: &str) -> Option<String> {
    let (kind, args) = params.split_once(':').unwrap_or((params, ""));
    let (mut value, fields) = match kind {
        "minvalue" => (reading.min, args),
        "maxvalue" => (reading.max, args),
        _ => (reading.value, params),
    };
    let mut scale = 1.;
    let mut precision = None;
    for field in fields.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(divisor) = field.strip_prefix('/') {
            scale = divisor.trim().parse::<f64>().ok()?;
            if !scale.is_finite() || scale == 0. {
                return None;
            }
        } else if field == "%" {
            if matches!(kind, "minvalue" | "maxvalue") {
                return None;
            }
            value = reading.fraction * 100.;
        } else {
            precision = Some(field.parse::<i32>().ok()?.clamp(0, 32) as usize);
        }
    }
    let value = value / scale;
    Some(match precision {
        Some(n) => format!("{value:.n$}"),
        None => format!("{value:.10}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
    })
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if r".^$*+?()[{\|".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_display_references_use_substitutes_without_changing_math() -> anyhow::Result<()> {
        let ini = Ini::parse(
            b"[State]\nMeasure=Calc\nFormula=0\nSubstitute=\"0\":\"Play\",\"1\":\"Pause\"",
        )?;
        let mut measures = crate::measure::Measures::parse(&ini)?;
        measures.update(
            &ini,
            crate::measure::Clock {
                now: chrono::Local::now(),
                locale: chrono::Locale::en_US,
            },
            None,
        )?;
        assert_eq!(
            expand(
                "[State].png [&State] [State:] [State:0]",
                &measures.values,
                &ini
            ),
            "Play.png Play 0 0"
        );
        Ok(())
    }

    #[test]
    fn numeric_references_distinguish_the_display_and_the_underlying_value() -> anyhow::Result<()> {
        let mut ini = Ini::parse(b"[Variables]\nPrefix=Level\n[Dummy]\nText=Title")?;
        ini.meters.insert("bar".into(), [4, 6, 80, 7]);
        let values = Readings::from([
            (
                "level".into(),
                Reading {
                    text: Some("Level: low".into()),
                    value: 1234.567,
                    min: -100.,
                    max: 4096.,
                    fraction: 0.125,
                    ..Reading::default()
                },
            ),
            (
                "third".into(),
                Reading {
                    value: 1. / 3.,
                    ..Reading::default()
                },
            ),
        ]);
        for (input, expected) in [
            ("[Level] / [Level:]", "Level: low / 1234.567"),
            ("[Third] / [Third:]", "0.33333 / 0.3333333333"),
            ("[Third:EncodeURL] [Third:EscapeRegExp]", " "),
            ("[&LeVel:%,3]", "12.500"),
            ("[Level:/1000,2]", "1.23"),
            ("[Level:MaxValue:/1024,1] [Level:MinValue]", "4.0 -100"),
            ("[&[#Prefix]:0]", "1235"),
            (
                "[bar:x],[Bar:Y],[bar:W],[bar:H],[bar:XW],[bar:YH]",
                "4,6,80,7,84,13",
            ),
            (
                "[unknown] [*Level*] [Level:/0]",
                "[unknown] [Level] [Level:/0]",
            ),
        ] {
            assert_eq!(expand(input, &values, &ini), expected, "{input}");
        }
        Ok(())
    }

    #[test]
    fn character_references_support_nested_codes_and_leave_invalid_input_intact()
    -> anyhow::Result<()> {
        let ini = Ini::parse(b"[Variables]\nGlyph=x2605")?;
        let values = Readings::from([(
            "n".into(),
            Reading {
                value: 9733.,
                ..Reading::default()
            },
        )]);
        for (input, expected) in [
            (r"[\x2605] [\9733] [\x00b0] [\x65E5]", "★ ★ ° 日"),
            (r"[\[#Glyph]] [\[&n]] [*\65*]", r"★ ★ [\65]"),
            (r"[\X41][\065][\+65][\ 65]", "AAAA"),
            (r"[\0] [\x10000] [\65535]", r"[\0] [\x10000] [\65535]"),
            (r"[\xD800] [\d] [\x41Z]", r"[\xD800] [\d] [\x41Z]"),
        ] {
            assert_eq!(expand(input, &values, &ini), expected);
        }
        Ok(())
    }

    #[test]
    fn encoded_input_is_not_interpreted_as_another_reference() {
        let values = Readings::from([
            (
                "query".into(),
                Reading {
                    text: Some("夏 (+) [x]".into()),
                    ..Reading::default()
                },
            ),
            ("x".into(), Reading::default()),
        ]);
        let ini = Ini::default();
        assert_eq!(
            expand("[Query:EncodeURL]", &values, &ini),
            "%E5%A4%8F%20%28%2B%29%20%5Bx%5D"
        );
        assert_eq!(
            expand("[Query:EscapeRegExp]", &values, &ini),
            r"夏 \(\+\) \[x]"
        );
        assert_eq!(expand("[Query]", &values, &ini), "夏 (+) [x]");
    }

    #[test]
    fn new_style_variables_resolve_nested_values_and_current_section() -> anyhow::Result<()> {
        let ini = Ini::parse(b"[Variables]\nOuter=[#Inner]\nInner=Done")?;
        let values = Readings::default();
        assert_eq!(expand_in("Target", "[#Outer]", &values, &ini), "Done");
        assert_eq!(
            expand_in("Target", "[#CURRENTSECTION]", &values, &ini),
            "Target"
        );
        assert_eq!(
            expand("[#CURRENTSECTION]", &values, &ini),
            "[#CURRENTSECTION]"
        );
        Ok(())
    }
}
