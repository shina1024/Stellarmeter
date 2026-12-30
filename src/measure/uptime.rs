use crate::ini::Options;
use anyhow::Result;
use windows::Win32::System::SystemInformation::GetTickCount64;

pub struct Uptime {
    seconds: Option<u64>,
    add_days: bool,
    parts: Option<Vec<Part>>,
}

enum Part {
    Text(String),
    Insert(Insert),
}

enum Field {
    Fixed(u64),
    Argument(usize),
}

impl Field {
    fn value(&self, values: &[u64; 4]) -> u64 {
        match self {
            Self::Fixed(width) => *width,
            Self::Argument(index) => values[*index],
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Int(char),
    String,
    Char,
}

struct Insert {
    index: usize,
    flags: String,
    width: Field,
    precision: Option<Field>,
    short: bool,
    kind: Kind,
}

enum Spec {
    Insert(Insert),
    Literal(String),
    Invalid,
}

fn parse_digits(rest: &str) -> (&str, &str) {
    let len = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest.split_at(len)
}

impl Insert {
    fn parse(index: usize, spec: &str) -> Spec {
        let mut rest = spec;
        let flags_len = rest
            .find(|c: char| !matches!(c, '-' | '+' | ' ' | '#' | '0'))
            .unwrap_or(rest.len());
        let flags = rest[..flags_len].to_owned();
        rest = &rest[flags_len..];

        let mut value_index = index;
        let width = if let Some(after) = rest.strip_prefix('*') {
            if value_index >= 3 {
                return Spec::Invalid;
            }
            let field = Field::Argument(value_index);
            value_index += 1;
            rest = after;
            field
        } else {
            let (digits, after) = parse_digits(rest);
            rest = after;
            if digits.is_empty() {
                Field::Fixed(0)
            } else {
                let Ok(width) = digits.parse::<u64>() else {
                    return Spec::Invalid;
                };
                Field::Fixed(width)
            }
        };

        let precision = if let Some(after) = rest.strip_prefix('.') {
            rest = after;
            if let Some(after) = rest.strip_prefix('*') {
                if value_index >= 3 {
                    return Spec::Invalid;
                }
                let field = Field::Argument(value_index);
                value_index += 1;
                rest = after;
                Some(field)
            } else {
                let (digits, after) = parse_digits(rest);
                if !digits.is_empty() {
                    let Ok(precision) = digits.parse::<u64>() else {
                        return Spec::Invalid;
                    };
                    rest = after;
                    Some(Field::Fixed(precision))
                } else if rest.is_empty() {
                    return Spec::Invalid;
                } else if rest.starts_with(['d', 'i', 'u', 'o', 'x', 'X', 's', 'c', 'h', 'l']) {
                    Some(Field::Fixed(0))
                } else {
                    return Spec::Literal(rest.to_owned());
                }
            }
        } else {
            None
        };

        let short = if let Some(after) = rest.strip_prefix('h') {
            rest = after;
            true
        } else if let Some(after) = rest.strip_prefix('l') {
            rest = after;
            false
        } else {
            false
        };

        let mut chars = rest.chars();
        let Some(kind) = chars.next() else {
            return Spec::Invalid;
        };
        if chars.next().is_some() {
            return Spec::Literal(rest.to_owned());
        }
        let kind = match kind {
            'd' | 'i' | 'u' | 'o' | 'x' | 'X' => Kind::Int(kind),
            's' => Kind::String,
            'c' => Kind::Char,
            _ => return Spec::Literal(kind.to_string()),
        };
        Spec::Insert(Self {
            index: value_index,
            flags,
            width,
            precision,
            short,
            kind,
        })
    }

    fn append(&self, values: &[u64; 4], out: &mut String) -> bool {
        let width = match self.width.value(values) {
            width if width <= 4095 => width as usize,
            _ => return false,
        };
        let precision = self
            .precision
            .as_ref()
            .map(|precision| precision.value(values).min(512) as usize);
        let left = self.flags.contains('-');
        match self.kind {
            Kind::Int(kind) => {
                let n = values[self.index] as u32;
                let signed = matches!(kind, 'd' | 'i');
                let value = match (signed, self.short) {
                    (true, true) => i64::from(n as i16),
                    (true, false) => i64::from(n as i32),
                    (false, true) => i64::from(n as u16),
                    (false, false) => i64::from(n),
                };
                let magnitude = value.unsigned_abs();
                let digits = match kind {
                    _ if magnitude == 0 && precision == Some(0) => String::new(),
                    'x' => format!("{magnitude:x}"),
                    'X' => format!("{magnitude:X}"),
                    'o' => format!("{magnitude:o}"),
                    _ => magnitude.to_string(),
                };
                let mut zeros = precision.unwrap_or(0).saturating_sub(digits.len());
                let prefix = match kind {
                    _ if value < 0 => "-",
                    _ if signed && self.flags.contains('+') => "+",
                    _ if signed && self.flags.contains(' ') => " ",
                    'x' if value != 0 && self.flags.contains('#') => "0x",
                    'X' if value != 0 && self.flags.contains('#') => "0X",
                    'o' if zeros == 0 && !digits.starts_with('0') && self.flags.contains('#') => {
                        "0"
                    }
                    _ => "",
                };
                let padding = width.saturating_sub(prefix.len() + zeros + digits.len());
                if !left {
                    if self.flags.contains('0') && precision.is_none() {
                        zeros += padding;
                    } else {
                        out.extend(std::iter::repeat_n(' ', padding));
                    }
                }
                out.push_str(prefix);
                out.extend(std::iter::repeat_n('0', zeros));
                out.push_str(&digits);
                if left {
                    out.extend(std::iter::repeat_n(' ', padding));
                }
                true
            }
            Kind::Char => {
                let ch = char::from_u32(values[self.index] as u32).unwrap_or('\u{FFFD}');
                let padding = width.saturating_sub(1);
                if !left {
                    out.extend(std::iter::repeat_n(' ', padding));
                }
                out.push(ch);
                if left {
                    out.extend(std::iter::repeat_n(' ', padding));
                }
                true
            }
            Kind::String => {
                if values[self.index] != 0 {
                    return false;
                }
                let mut text = "(null)".to_owned();
                if let Some(precision) = precision {
                    let end = text
                        .char_indices()
                        .nth(precision)
                        .map_or(text.len(), |(index, _)| index);
                    text.truncate(end);
                }
                let padding = width.saturating_sub(text.chars().count());
                if !left {
                    out.extend(std::iter::repeat_n(' ', padding));
                }
                out.push_str(&text);
                if left {
                    out.extend(std::iter::repeat_n(' ', padding));
                }
                true
            }
        }
    }
}

impl Uptime {
    pub fn parse(opts: &Options) -> Result<Self> {
        let format = opts
            .get("format")
            .map_or("%4!i!d %3!i!:%2!02i!", String::as_str);
        let seconds = opts
            .get("secondsvalue")
            .filter(|s| !s.is_empty())
            .map(|raw| super::string::read_float(raw, 0.).abs().trunc() as u64);
        let parts = parts(format);
        let add_days = !format.contains("%4")
            && (!opts.contains_key("adddaystohours")
                || crate::section::enabled(opts, "adddaystohours"));
        Ok(Self {
            seconds,
            parts,
            add_days,
        })
    }

    pub fn read(&self) -> (f64, String) {
        let seconds = self.seconds.unwrap_or_else(|| {
            // SAFETY: GetTickCount64 takes no arguments and writes no caller-owned memory.
            (unsafe { GetTickCount64() }) / 1000
        });
        let hours = seconds / 3600;
        let values = [
            seconds % 60,
            seconds / 60 % 60,
            if self.add_days { hours } else { hours % 24 },
            hours / 24,
        ];
        let Some(parts) = &self.parts else {
            return (seconds as f64, String::new());
        };
        let mut result = String::new();
        for part in parts {
            match part {
                Part::Text(text) => result.push_str(text),
                Part::Insert(insert) => {
                    if !insert.append(&values, &mut result) {
                        return (seconds as f64, String::new());
                    }
                }
            }
        }
        (seconds as f64, result)
    }
}

fn parts(mut rest: &str) -> Option<Vec<Part>> {
    let mut parts = Vec::new();
    while let Some((text, tail)) = rest.split_once('%') {
        if !text.is_empty() {
            parts.push(Part::Text(text.to_owned()));
        }
        let first = tail.chars().next()?;
        if first == '0' {
            return Some(parts);
        }
        if first.is_ascii_digit() {
            let (digits, after) = parse_digits(tail);
            let index = digits.parse::<usize>().ok()?;
            if !(1..=4).contains(&index) {
                return None;
            }
            let (spec, after) = if let Some(spec) = after.strip_prefix('!') {
                let (spec, tail) = spec.split_once('!')?;
                (spec, tail)
            } else {
                ("s", after)
            };
            match Insert::parse(index - 1, spec) {
                Spec::Insert(insert) => parts.push(Part::Insert(insert)),
                Spec::Literal(text) => parts.push(Part::Text(text)),
                Spec::Invalid => return None,
            }
            rest = after;
            continue;
        }
        rest = &tail[first.len_utf8()..];
        match first {
            '%' => parts.push(Part::Text("%".into())),
            'n' => parts.push(Part::Text("\r\n".into())),
            'r' => parts.push(Part::Text("\r".into())),
            't' => parts.push(Part::Text("\t".into())),
            'b' => parts.push(Part::Text(" ".into())),
            other => parts.push(Part::Text(other.to_string())),
        }
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_owned()));
    }
    Some(parts)
}
