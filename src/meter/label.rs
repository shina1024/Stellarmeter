use super::{color, numeric::NumericFormat};
use crate::{formula::number, ini::Options, measure::Readings};
use anyhow::{Result, bail, ensure};

#[derive(Clone, Copy)]
pub enum Vertical {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy)]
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
    pub vertical: Vertical,
    pub auto_width: bool,
    pub auto_height: bool,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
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

    pub fn inset(&self, accurate: bool) -> f32 {
        if accurate { 0. } else { self.size / 6. }
    }

    pub fn line_height(&self) -> f32 {
        (self.size * 1.17).round().max(1.)
    }

    pub(super) fn parse(opts: &Options, values: &Readings) -> Result<Self> {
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
        ensure!(size > 0. && size <= 12288., "invalid font size");
        let (align, vertical) = alignment(get("stringalign"))?;
        let limit = |name: &str, fixed: &str| -> Result<Option<f32>> {
            if get("clipstring") != "2" || opts.contains_key(fixed) {
                return Ok(None);
            }
            opts.get(name)
                .map(|raw| {
                    let size = number(raw)? as f32;
                    ensure!(size.is_finite() && size > 0., "invalid {name}");
                    Ok(size)
                })
                .transpose()
        };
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
            align,
            vertical,
            auto_width: !opts.contains_key("w"),
            auto_height: !opts.contains_key("h"),
            max_width: limit("clipstringw", "w")?,
            max_height: limit("clipstringh", "h")?,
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

fn alignment(value: &str) -> Result<(Align, Vertical)> {
    use {
        Align::{Left, Right},
        Vertical::{Bottom, Top},
    };
    Ok(match value.to_ascii_lowercase().as_str() {
        "" | "left" | "lefttop" => (Left, Top),
        "center" | "centertop" => (Align::Center, Top),
        "right" | "righttop" => (Right, Top),
        "leftcenter" => (Left, Vertical::Center),
        "centercenter" => (Align::Center, Vertical::Center),
        "rightcenter" => (Right, Vertical::Center),
        "leftbottom" => (Left, Bottom),
        "centerbottom" => (Align::Center, Bottom),
        "rightbottom" => (Right, Bottom),
        _ => bail!("unsupported alignment {value}"),
    })
}
