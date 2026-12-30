use crate::{
    ini::Options,
    measure::string::{parse_int, read_float},
};
use anyhow::{Context, Result};

#[derive(Default, Clone, Copy, PartialEq)]
pub struct Fill {
    pub start: u32,
    pub end: u32,
    pub angle: f32,
}

impl Fill {
    pub fn solid(color: u32) -> Self {
        Self {
            start: color,
            end: color,
            angle: 0.,
        }
    }

    pub fn parse(opts: &Options, default: u32) -> Result<Self> {
        let start = color(opts, "solidcolor", default)?;
        let end = color(opts, "solidcolor2", start)?;
        let angle = opts
            .get("gradientangle")
            .map_or(0., |raw| read_float(raw, 0.));
        Ok(Self {
            start,
            end,
            angle: angle.rem_euclid(360.) as f32,
        })
    }
}

pub fn components(value: &str) -> impl Iterator<Item = &str> {
    split_outside_formulas(value, ',')
}

pub(crate) fn split_outside_formulas(value: &str, delimiter: char) -> impl Iterator<Item = &str> {
    let mut level = 0;
    value
        .split(move |c| {
            match c {
                '(' => level += 1,
                ')' => level -= 1,
                _ => {}
            };
            c == delimiter && level == 0
        })
        .map(str::trim)
}

pub fn edges(opts: &Options, key: &str) -> Result<[i32; 4]> {
    rect(opts, key)
}

pub fn padding(opts: &Options) -> Result<[i32; 4]> {
    rect(opts, "padding")
}

fn rect(opts: &Options, key: &str) -> Result<[i32; 4]> {
    Ok(opts.get(key).map_or([0; 4], |value| parse_rect(value)))
}

pub(crate) fn parse_rect(value: &str) -> [i32; 4] {
    parse_int4(value, 0)
}

pub fn color(opts: &Options, key: &str, default: u32) -> Result<u32> {
    let Some(value) = opts.get(key).filter(|s| !s.is_empty()) else {
        return Ok(default);
    };
    meter_color(value).with_context(|| format!("invalid {key}"))
}

pub(super) fn meter_color(value: &str) -> Result<u32> {
    Ok(color_value(value))
}

pub fn color_value(value: &str) -> u32 {
    let mut parts = [255; 4];
    if value.contains(',') {
        parts = parse_int4(value, 255).map(|channel| channel.clamp(0, 255) as u8);
    } else {
        let value = value.strip_prefix("0x").unwrap_or(value);
        let utf16 = value.encode_utf16().collect::<Vec<_>>();
        let has_alpha = utf16.len() >= 8
            && !char::from_u32(u32::from(utf16[6])).is_some_and(char::is_whitespace);
        if has_alpha || utf16.len() >= 6 {
            let mut chars = value.chars().peekable();
            let count = if has_alpha { 4 } else { 3 };
            for channel in &mut parts[..count] {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                let Some(first) = chars.next().and_then(hex_digit) else {
                    break;
                };
                let second = chars.peek().and_then(|c| hex_digit(*c));
                if second.is_some() {
                    chars.next();
                }
                *channel = first * 16 + second.unwrap_or(0);
            }
        }
    }
    u32::from_be_bytes(parts)
}

fn parse_int4(value: &str, default: i32) -> [i32; 4] {
    let mut parts = [default; 4];
    if !value.contains(',') {
        return parts;
    }
    let mut chars = value.chars().peekable();
    for channel in &mut parts {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut token = String::new();
        let mut depth = 0i32;
        for c in chars.by_ref() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => break,
                _ => {}
            }
            token.push(c);
        }
        *channel = parse_int(&token, 0);
    }
    parts
}

fn hex_digit(c: char) -> Option<u8> {
    match c {
        '0'..='9' => Some(c as u8 - b'0'),
        'a'..='f' => Some(c as u8 - b'a' + 10),
        'A'..='F' => Some(c as u8 - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Fill, color_value, parse_rect};
    use crate::ini::Options;
    use anyhow::Result;

    #[test]
    fn colors_match_rainmeter_parse_color() {
        assert_eq!(color_value("FF0000"), 0xff0000ff);
        assert_eq!(color_value("FF000080"), 0xff000080);
        assert_eq!(color_value("0xFF0000"), 0xff0000ff);
        assert_eq!(color_value("11223344"), 0x11223344);
        assert_eq!(color_value("0XFF0000"), 0x00ffffff);
        assert_eq!(color_value("FF0000 80"), 0xff0000ff);
        assert_eq!(color_value("FF00"), 0xffffffff);
        assert_eq!(color_value("FF00ZZ"), 0xff00ffff);
        assert_eq!(color_value("ZZ0000"), 0xffffffff);
        assert_eq!(color_value("10,20,30"), 0x0a141eff);
        assert_eq!(color_value("10,20,30,40"), 0x0a141e28);
        assert_eq!(color_value(" 10 , 20 , 30 "), 0x0a141eff);
        assert_eq!(color_value("(1 + min(2, 3)),20,30"), 0x03141eff);
        assert_eq!(color_value("10,,30"), 0x0a001eff);
        assert_eq!(color_value("10,20, "), 0x0a14ffff);
        assert_eq!(color_value("10,20,\r\n"), 0x0a14ffff);
        assert_eq!(color_value("10,invalid,30"), 0x0a001eff);
        assert_eq!(color_value("10,20,30,40,50"), 0x0a141e28);
    }

    #[test]
    fn rectangles_match_rainmeter_parse_int4() {
        assert_eq!(parse_rect("10,20,30,40"), [10, 20, 30, 40]);
        assert_eq!(parse_rect("10,20,30"), [10, 20, 30, 0]);
        assert_eq!(parse_rect("10,20,30,"), [10, 20, 30, 0]);
        assert_eq!(parse_rect("10,20, \r\n"), [10, 20, 0, 0]);
        assert_eq!(parse_rect("10,,30"), [10, 0, 30, 0]);
        assert_eq!(parse_rect("10,invalid,30"), [10, 0, 30, 0]);
        assert_eq!(parse_rect("(1 + min(2, 3)),20,30,40"), [3, 20, 30, 40]);
        assert_eq!(parse_rect("10,20,30,40,50"), [10, 20, 30, 40]);
        assert_eq!(parse_rect("10,20"), [10, 20, 0, 0]);
        assert_eq!(parse_rect("10"), [0; 4]);
    }

    #[test]
    fn gradient_angle_uses_rainmeter_read_float() -> Result<()> {
        let angle = |raw: &str| -> Result<f32> {
            let opts = Options::from([("gradientangle".into(), raw.into())]);
            Ok(Fill::parse(&opts, 0)?.angle)
        };
        assert_eq!(angle("90abc")?, 90.);
        assert_eq!(angle("abc")?, 0.);
        assert_eq!(angle("-45")?, 315.);
        Ok(())
    }
}
