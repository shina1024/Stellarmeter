use crate::{formula::number, ini::Options};
use anyhow::{Context, Result, bail, ensure};
use windows::Win32::System::SystemInformation::GetTickCount64;

pub struct Uptime {
    seconds: Option<u64>,
    add_days: bool,
    parts: Vec<Part>,
}

enum Part {
    Text(String),
    Clock(Insert),
}

enum Field {
    Fixed(usize),
    Argument(usize),
}

impl Field {
    fn parse(raw: &str, index: &mut usize) -> Result<Self> {
        if raw == "*" {
            ensure!(*index < 3, "Uptime format exceeds four arguments");
            *index += 1;
            return Ok(Self::Argument(*index - 1));
        }
        ensure!(
            raw.bytes().all(|c| c.is_ascii_digit()),
            "invalid Uptime field"
        );
        let width = if raw.is_empty() { 0 } else { raw.parse()? };
        ensure!(width <= 64, "Uptime format field too wide");
        Ok(Self::Fixed(width))
    }

    fn value(&self, values: &[u64; 4]) -> usize {
        match self {
            Self::Fixed(width) => *width,
            Self::Argument(index) => values[*index].min(64) as usize,
        }
    }
}

struct Insert {
    index: usize,
    flags: String,
    width: Field,
    precision: Option<Field>,
    short: bool,
    kind: char,
}

impl Insert {
    fn parse(mut index: usize, spec: &str) -> Result<Self> {
        let kind = spec.chars().next_back().context("empty Uptime format")?;
        ensure!(
            matches!(kind, 'd' | 'i' | 'u' | 'o' | 'x' | 'X'),
            "expected integer Uptime format"
        );
        let field = &spec[..spec.len() - 1];
        let short = field.ends_with('h');
        let field = field.strip_suffix(['h', 'l']).unwrap_or(field);
        let sizes = field.trim_start_matches(['-', '+', ' ', '#', '0']);
        let flags = field[..field.len() - sizes.len()].to_owned();
        let (width, precision) = sizes
            .split_once('.')
            .map_or((sizes, None), |(w, p)| (w, Some(p)));
        let width = Field::parse(width, &mut index)?;
        let precision = precision.map(|p| Field::parse(p, &mut index)).transpose()?;
        Ok(Self {
            index,
            flags,
            width,
            precision,
            short,
            kind,
        })
    }

    fn append(&self, values: &[u64; 4], out: &mut String) {
        let n = values[self.index] as u32;
        let signed = matches!(self.kind, 'd' | 'i');
        let value = match (signed, self.short) {
            (true, true) => i64::from(n as i16),
            (true, false) => i64::from(n as i32),
            (false, true) => i64::from(n as u16),
            (false, false) => i64::from(n),
        };
        let magnitude = value.unsigned_abs();
        let precision = self.precision.as_ref().map(|p| p.value(values));
        let digits = match self.kind {
            _ if magnitude == 0 && precision == Some(0) => String::new(),
            'x' => format!("{magnitude:x}"),
            'X' => format!("{magnitude:X}"),
            'o' => format!("{magnitude:o}"),
            _ => magnitude.to_string(),
        };
        let mut zeros = precision.unwrap_or(0).saturating_sub(digits.len());
        let prefix = match self.kind {
            _ if value < 0 => "-",
            _ if signed && self.flags.contains('+') => "+",
            _ if signed && self.flags.contains(' ') => " ",
            'x' if value != 0 && self.flags.contains('#') => "0x",
            'X' if value != 0 && self.flags.contains('#') => "0X",
            'o' if zeros == 0 && !digits.starts_with('0') && self.flags.contains('#') => "0",
            _ => "",
        };
        let padding = self
            .width
            .value(values)
            .saturating_sub(prefix.len() + zeros + digits.len());
        let left = self.flags.contains('-');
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
            .map(|raw| number(raw).map(|n| n.abs().trunc() as u64))
            .transpose()?;
        let parts = parts(format)?;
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
        let mut result = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => result.push_str(text),
                Part::Clock(insert) => insert.append(&values, &mut result),
            }
        }
        (seconds as f64, result)
    }
}

fn parts(mut rest: &str) -> Result<Vec<Part>> {
    let mut parts = Vec::new();
    while let Some((text, tail)) = rest.split_once('%') {
        if !text.is_empty() {
            parts.push(Part::Text(text.to_owned()));
        }
        let token = tail.chars().next().context("incomplete Uptime format")?;
        rest = &tail[token.len_utf8()..];
        match token {
            '1'..='4' => {
                ensure!(
                    !rest.starts_with(|c: char| c.is_ascii_digit()),
                    "Uptime format exceeds four arguments"
                );
                let spec = if let Some(spec) = rest.strip_prefix('!') {
                    let (spec, tail) =
                        spec.split_once('!').context("unterminated Uptime format")?;
                    rest = tail;
                    spec
                } else {
                    "u"
                };
                parts.push(Part::Clock(Insert::parse(
                    token as usize - '1' as usize,
                    spec,
                )?));
            }
            '0' => return Ok(parts),
            '%' => parts.push(Part::Text("%".into())),
            'n' => parts.push(Part::Text("\r\n".into())),
            'r' => parts.push(Part::Text("\r".into())),
            't' => parts.push(Part::Text("\t".into())),
            'b' => parts.push(Part::Text(" ".into())),
            '5'..='9' => bail!("unsupported Uptime insert %{token}"),
            other => parts.push(Part::Text(other.to_string())),
        }
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_owned()));
    }
    Ok(parts)
}
