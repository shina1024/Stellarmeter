use crate::{formula::number, ini::Options};
use anyhow::{Context, Result, ensure};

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
        let angle = opts.get("gradientangle").map_or(Ok(0.), |v| number(v))?;
        Ok(Self {
            start,
            end,
            angle: angle.rem_euclid(360.) as f32,
        })
    }
}

pub fn components(value: &str) -> impl Iterator<Item = &str> {
    let mut level = 0;
    value
        .split(move |c| {
            match c {
                '(' => level += 1,
                ')' => level -= 1,
                _ => {}
            };
            c == ',' && level == 0
        })
        .map(str::trim)
}

pub fn edges(opts: &Options, key: &str) -> Result<[u32; 4]> {
    Ok(rect(opts, key, 0.)?.map(|n| n as u32))
}

pub fn padding(opts: &Options) -> Result<[i32; 4]> {
    rect(opts, "padding", -16384.)
}

fn rect(opts: &Options, key: &str, min: f64) -> Result<[i32; 4]> {
    let Some(value) = opts.get(key) else {
        return Ok([0; 4]);
    };
    let mut parts = components(value);
    let mut result = [0; 4];
    for side in &mut result {
        let n = number(
            parts
                .next()
                .with_context(|| format!("expected four values in {key}"))?,
        )?;
        ensure!((min..=16384.).contains(&n), "invalid {key}");
        *side = n as i32;
    }
    ensure!(parts.next().is_none(), "expected four values in {key}");
    Ok(result)
}

pub fn color(opts: &Options, key: &str, default: u32) -> Result<u32> {
    let Some(value) = opts.get(key) else {
        return Ok(default);
    };
    color_value(value).with_context(|| format!("invalid {key}"))
}

pub fn color_value(value: &str) -> Result<u32> {
    let hex = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    if hex.is_ascii() && !hex.contains(',') && matches!(hex.len(), 6 | 8) {
        let raw = u32::from_str_radix(hex, 16)?;
        return Ok(if hex.len() == 6 { raw << 8 | 255 } else { raw });
    }
    let mut parts = [0, 0, 0, 255];
    let mut count = 0;
    for part in components(value) {
        *parts.get_mut(count).context("too many color channels")? =
            number(part)?.clamp(0., 255.) as u8;
        count += 1;
    }
    ensure!(count >= 3, "expected RGB or RGBA");
    Ok(u32::from_be_bytes(parts))
}
