mod picture;
pub use picture::{Fit, Picture};
mod numeric;
use crate::{formula::number, ini::Options, measure::Readings};
use anyhow::{Context, Result, bail, ensure};
use numeric::NumericFormat;

pub struct Meter {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
    pub kind: Kind,
}

pub enum Kind {
    String(Label),
    Bar {
        color: u32,
        key: String,
        vertical: bool,
    },
    Solid,
    Image(Picture),
}

pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Label {
    template: String,
    bindings: Vec<String>,
    numeric: NumericFormat,
    case: String,
    pub italic: bool,
    pub wrap: bool,
    pub align: Align,
    pub face: String,
    pub size: f32,
    pub bold: bool,
    pub color: u32,
    pub shadow: Option<u32>,
}

impl Label {
    pub fn text(&self, values: &Readings) -> Result<String> {
        let mut text = self.template.clone();
        for (i, key) in self.bindings.iter().enumerate().rev() {
            text = text.replace(&format!("%{}", i + 1), &self.numeric.format(&values[key])?);
        }
        Ok(match self.case.as_str() {
            "upper" => text.to_uppercase(),
            "lower" => text.to_lowercase(),
            "proper" => text
                .split_inclusive(char::is_whitespace)
                .map(|word| {
                    let mut chars = word.chars();
                    let first = chars
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_default();
                    first + &chars.as_str().to_lowercase()
                })
                .collect(),
            _ => text,
        })
    }

    fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or_default();
        let mut bindings = Vec::new();
        let mut key = "measurename".to_string();
        while let Some(name) = opts.get(&key) {
            let name = name.to_ascii_lowercase();
            ensure!(values.contains_key(&name), "unknown measure {name}");
            bindings.push(name);
            key = format!("measurename{}", bindings.len() + 1);
        }
        let size = opts.get("fontsize").map_or(Ok(10.), |v| number(v))? as f32;
        ensure!(size.is_finite() && size > 0., "invalid font size");
        Ok(Self {
            template: opts.get("text").cloned().unwrap_or_else(|| {
                if bindings.is_empty() {
                    String::new()
                } else {
                    "%1".into()
                }
            }),
            bindings,
            numeric: NumericFormat::parse(opts)?,
            case: get("stringcase").to_ascii_lowercase(),
            italic: get("stringstyle").to_ascii_lowercase().contains("italic"),
            wrap: matches!(get("clipstring"), "1" | "2"),
            align: match get("stringalign").to_ascii_lowercase().as_str() {
                "center" => Align::Center,
                "right" => Align::Right,
                "left" | "" => Align::Left,
                other => bail!("unsupported alignment {other}"),
            },
            face: opts
                .get("fontface")
                .cloned()
                .unwrap_or_else(|| "Arial".into()),
            size: size * 96. / 72.,
            bold: get("stringstyle").to_ascii_lowercase().contains("bold"),
            color: color(opts, "fontcolor", 0xffffffff)?,
            shadow: if get("stringeffect").eq_ignore_ascii_case("shadow") {
                Some(color(opts, "fonteffectcolor", 0xff)?)
            } else {
                None
            },
        })
    }
}

pub fn color(opts: &Options, key: &str, default: u32) -> Result<u32> {
    let Some(value) = opts.get(key) else {
        return Ok(default);
    };
    if value.is_ascii() && !value.contains(',') && matches!(value.len(), 6 | 8) {
        let raw = u32::from_str_radix(value, 16)?;
        return Ok(if value.len() == 6 {
            raw << 8 | 255
        } else {
            raw
        });
    }
    let mut parts = [0, 0, 0, 255];
    let mut count = 0;
    let mut level = 0;
    for part in value.split(|c| {
        match c {
            '(' => level += 1,
            ')' => level -= 1,
            _ => {}
        };
        c == ',' && level == 0
    }) {
        *parts.get_mut(count).context("too many color channels")? =
            number(part)?.clamp(0., 255.) as u8;
        count += 1;
    }
    ensure!(count >= 3, "expected RGB or RGBA for {key}");
    Ok(u32::from_be_bytes(parts))
}

fn coordinate(value: &str, previous: f32, extent: f32) -> Result<f32> {
    let (offset, origin) = if let Some(n) = value.strip_suffix('r') {
        (n, previous)
    } else if let Some(n) = value.strip_suffix('R') {
        (n, previous + extent)
    } else {
        (value, 0.)
    };
    let result = number(if offset.is_empty() { "0" } else { offset })? as f32 + origin;
    ensure!(result.is_finite(), "invalid coordinate {value}");
    Ok(result)
}

impl Meter {
    pub fn parse(opts: &Options, prev: Option<&Self>, values: &Readings) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
        let (px, py, pw, ph) = prev.map_or((0., 0., 0., 0.), |m| (m.x, m.y, m.w, m.h));
        let mut x = coordinate(get("x"), px, pw)?;
        let y = coordinate(get("y"), py, ph)?;
        let mut w = number(get("w"))? as f32;
        let mut h = number(get("h"))? as f32;
        let kind = match get("meter").to_ascii_lowercase().as_str() {
            "string" => {
                let label = Label::parse(opts, values)?;
                x -= match label.align {
                    Align::Left => 0.,
                    Align::Center => w / 2.,
                    Align::Right => w,
                };
                Kind::String(label)
            }
            "bar" => {
                let key = get("measurename").to_ascii_lowercase();
                ensure!(values.contains_key(&key), "unknown bar measure {key}");
                let vertical = match opts
                    .get("barorientation")
                    .map(|s| s.to_ascii_lowercase())
                    .as_deref()
                {
                    Some("horizontal") => false,
                    None | Some("vertical") => true,
                    _ => bail!("unknown BarOrientation"),
                };
                Kind::Bar {
                    key,
                    vertical,
                    color: color(opts, "barcolor", 0x00ff00ff)?,
                }
            }
            "image" if opts.get("imagename").is_some_and(|name| !name.is_empty()) => {
                Kind::Image(Picture::parse(opts, &mut w, &mut h)?)
            }
            "image" if opts.contains_key("solidcolor") => Kind::Solid,
            other => bail!("unsupported meter {other}"),
        };
        ensure!(
            w.is_finite() && h.is_finite() && w > 0. && h > 0.,
            "requires positive W and H"
        );
        Ok(Self {
            x,
            y,
            w,
            h,
            kind,
            color: color(opts, "solidcolor", 0)?,
        })
    }
}
