use crate::{
    ini::Ini,
    measure::{Reading, Readings},
};

pub fn expand(input: &str, values: &Readings, ini: &Ini) -> String {
    expand_option(input, values, ini, &mut false)
}

pub(super) fn expand_option(
    input: &str,
    values: &Readings,
    ini: &Ini,
    geometry: &mut bool,
) -> String {
    expand_with(input, values, ini, geometry, None)
}

pub fn expand_input(input: &str, values: &Readings, ini: &Ini, field: Option<&[String]>) -> String {
    expand_with(input, values, ini, &mut false, field)
}

fn expand_with(
    input: &str,
    values: &Readings,
    ini: &Ini,
    geometry: &mut bool,
    field: Option<&[String]>,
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
            let capture = field.and_then(|values| {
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
            if let Some(v) = capture.or_else(|| resolve(name, values, ini, geometry)) {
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

fn resolve(name: &str, values: &Readings, ini: &Ini, geometry: &mut bool) -> Option<String> {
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
        return ini.variable(&key.to_ascii_lowercase()).map(str::to_owned);
    }
    let name = name.strip_prefix('&').unwrap_or(name);
    let (key, params) = name
        .split_once(':')
        .map_or((name, None), |(k, p)| (k, Some(p)));
    let key = key.to_ascii_lowercase();
    if let Some([x, y, w, h]) = ini.meters.get(&key).copied() {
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
    let text = || {
        reading
            .text
            .clone()
            .unwrap_or_else(|| reading.value.to_string())
    };
    let Some(params) = params else {
        return Some(text());
    };
    let params = params.to_ascii_lowercase();
    match params.as_str() {
        "timestamp" => Some(reading.timestamp.unwrap_or_default().to_string()),
        "percent" => Some(format!("{:.0}", reading.fraction * 100.)),
        "encodeurl" => Some(encode(&text())),
        "escaperegexp" => Some(escape(&text())),
        _ => numeric(reading, &params),
    }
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
    fn numeric_references_distinguish_the_display_and_the_underlying_value() -> anyhow::Result<()> {
        let mut ini = Ini::parse(b"[Variables]\nPrefix=Level\n[Dummy]\nText=Title")?;
        ini.meters.insert("bar".into(), [4, 6, 80, 7]);
        let values = Readings::from([(
            "level".into(),
            Reading {
                text: Some("Level: low".into()),
                value: 1234.567,
                min: -100.,
                max: 4096.,
                fraction: 0.125,
                ..Reading::default()
            },
        )]);
        for (input, expected) in [
            ("[Level] / [Level:]", "Level: low / 1234.567"),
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
}
