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
    Clock {
        index: usize,
        width: usize,
        zero: bool,
    },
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
        let add_days = opts.get("adddaystohours").is_none_or(|v| v != "0")
            && !parts
                .iter()
                .any(|p| matches!(p, Part::Clock { index: 3, .. }));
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
                Part::Clock { index, width, zero } => {
                    let n = values[*index];
                    if *zero {
                        result += &format!("{n:0width$}");
                    } else {
                        result += &format!("{n:width$}");
                    }
                }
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
                let mut width = 0;
                let mut zero = false;
                if let Some(spec) = rest.strip_prefix('!') {
                    let (spec, tail) =
                        spec.split_once('!').context("unterminated Uptime format")?;
                    rest = tail;
                    let field = spec
                        .strip_suffix(['i', 'd', 'u'])
                        .context("expected integer Uptime format")?;
                    if !field.is_empty() {
                        width = field.parse()?;
                        ensure!(width <= 64, "Uptime format field too wide");
                        zero = field.starts_with('0');
                    }
                }
                parts.push(Part::Clock {
                    index: token as usize - '1' as usize,
                    width,
                    zero,
                });
            }
            '0' => return Ok(parts),
            '%' => parts.push(Part::Text("%".into())),
            'n' => parts.push(Part::Text("\r\n".into())),
            'r' => parts.push(Part::Text("\r".into())),
            't' => parts.push(Part::Text("\t".into())),
            other => bail!("unsupported Uptime format %{other}"),
        }
    }
    if !rest.is_empty() {
        parts.push(Part::Text(rest.to_owned()));
    }
    Ok(parts)
}
