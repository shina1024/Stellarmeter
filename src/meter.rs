mod picture;
pub use picture::{Fit, Picture};
mod numeric;
use crate::{formula::number, ini::Options, measure::Readings};
use anyhow::{Context, Result, bail, ensure};
mod label;
pub use label::{Align, Label, Vertical};

pub struct Meter {
    anchor: (f32, f32),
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
        let mut w = number(get("w"))? as f32;
        let mut h = number(get("h"))? as f32;
        let kind = match get("meter").to_ascii_lowercase().as_str() {
            "string" => {
                let label = Label::parse(opts, values)?;
                if label.auto_width {
                    w = 1.;
                }
                if label.auto_height {
                    h = label.line_height();
                }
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
        let mut meter = Self {
            anchor: (0., 0.),
            x: 0.,
            y: 0.,
            w,
            h,
            kind,
            color: color(opts, "solidcolor", 0)?,
        };
        meter.place(opts, prev.map(|m| (m, false)))?;
        Ok(meter)
    }

    pub fn place(&mut self, opts: &Options, prev: Option<(&Self, bool)>) -> Result<()> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
        let (px, py, pw, ph) = prev.map_or((0., 0., 0., 0.), |(m, hidden)| {
            let (w, h) = if hidden { (0., 0.) } else { (m.w, m.h) };
            (m.anchor.0, m.anchor.1, w, h)
        });
        self.anchor = (coordinate(get("x"), px, pw)?, coordinate(get("y"), py, ph)?);
        (self.x, self.y) = self.anchor;
        if let Kind::String(label) = &self.kind {
            self.x -= match label.align {
                Align::Left => 0.,
                Align::Center => (self.w / 2.).floor(),
                Align::Right => self.w,
            };
            self.y -= match label.vertical {
                Vertical::Top => 0.,
                Vertical::Center => (self.h / 2.).floor(),
                Vertical::Bottom => self.h,
            };
        }
        Ok(())
    }
}
