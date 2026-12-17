use crate::ini::{Ini, Options};
use crate::metrics::Measure;
use anyhow::{Context, Result, bail, ensure};
use chrono::{
    DateTime, Local, Locale,
    format::{Item, StrftimeItems},
};
use std::collections::HashMap;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Skin {
    pub update: Duration,
    pub background: Option<PathBuf>,
    pub width: f32,
    pub height: f32,
    pub meters: Vec<Meter>,
    pub measures: HashMap<String, Measure>,
    pub margins: Option<[u32; 4]>,
}

pub struct Meter {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
    pub label: Option<Label>,
    pub binding: Option<String>,
    pub bar: Option<u32>,
    pub percent: bool,
}

pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Label {
    format: Option<String>,
    template: String,
    uppercase: bool,
    pub align: Align,
    pub face: String,
    pub size: f32,
    pub bold: bool,
    pub color: u32,
    pub shadow: Option<u32>,
}

impl Label {
    pub fn text(&self, now: DateTime<Local>, locale: Locale, number: Option<f64>) -> String {
        let text = match &self.format {
            Some(format) => self
                .template
                .replace("%1", &now.format_localized(format, locale).to_string()),
            None => match number {
                Some(value) => self.template.replace("%1", &format!("{value:.0}")),
                None => self.template.clone(),
            },
        };
        if self.uppercase {
            text.to_uppercase()
        } else {
            text
        }
    }

    fn parse(ini: &Ini, opts: &Options, numeric: bool) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or_default();
        let format = if numeric {
            None
        } else if let Some(name) = opts.get("measurename") {
            let measure = ini.resolve(ini.section(name)?)?;

            ensure!(
                measure
                    .get("measure")
                    .is_some_and(|v| v.eq_ignore_ascii_case("time")),
                "unsupported measure [{name}]"
            );
            let fmt = measure.get("format").context("Time requires Format")?;
            ensure!(
                !StrftimeItems::new(fmt).any(|i| matches!(i, Item::Error)),
                "invalid time format {fmt}"
            );
            Some(fmt.clone())
        } else {
            None
        };
        let size = opts.get("fontsize").map_or(Ok(10.0_f32), |v| v.parse())?;
        ensure!(size.is_finite() && size > 0., "invalid font size");
        Ok(Self {
            template: opts.get("text").cloned().unwrap_or_else(|| {
                if opts.contains_key("measurename") {
                    "%1".into()
                } else {
                    String::new()
                }
            }),
            format,
            uppercase: get("stringcase").eq_ignore_ascii_case("upper"),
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
            bold: get("stringstyle").eq_ignore_ascii_case("bold"),
            color: color(opts, "fontcolor", 0xffffffff)?,
            shadow: if get("stringeffect").eq_ignore_ascii_case("shadow") {
                Some(color(opts, "fonteffectcolor", 0x000000ff)?)
            } else {
                None
            },
        })
    }
}

fn color(opts: &Options, key: &str, default: u32) -> Result<u32> {
    let Some(value) = opts.get(key) else {
        return Ok(default);
    };
    let parts = value
        .split(',')
        .map(|v| v.trim().parse::<u8>())
        .collect::<Result<Vec<_>, _>>()?;
    match parts.as_slice() {
        [r, g, b] => Ok(u32::from_be_bytes([*r, *g, *b, 255])),
        [r, g, b, a] => Ok(u32::from_be_bytes([*r, *g, *b, *a])),
        _ => bail!("expected RGB or RGBA for {key}"),
    }
}

fn coordinate(value: &str, previous: f32, extent: f32) -> Result<f32> {
    let (number, origin) = if let Some(n) = value.strip_suffix('r') {
        (n, previous)
    } else if let Some(n) = value.strip_suffix('R') {
        (n, previous + extent)
    } else {
        (value, 0.)
    };
    let result = number.parse::<f32>()? + origin;
    ensure!(result.is_finite(), "invalid coordinate {value}");
    Ok(result)
}

impl Skin {
    pub fn load(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let ini = Ini::parse(&std::fs::read(&path)?)?;
        let root = path.parent().context("missing skin directory")?;
        let config = ini.section("rainmeter")?;
        let update = config.get("update").map_or(Ok(1000u64), |v| v.parse())?;
        ensure!(update <= i32::MAX as u64, "invalid Update");
        let background = config.get("background").map(|name| {
            if let Some(file) = name.strip_prefix("#@#") {
                root.ancestors()
                    .map(|p| p.join("@Resources"))
                    .find(|p| p.is_dir())
                    .unwrap_or_else(|| root.join("@Resources"))
                    .join(file)
            } else {
                root.join(name)
            }
        });
        let (mut width, mut height) = (0_f32, 0_f32);
        if let Some(path) = &background {
            let (w, h) =
                image::image_dimensions(path).with_context(|| path.display().to_string())?;
            width = w as f32;
            height = h as f32;
        }
        let margins = if config.get("backgroundmode").is_some_and(|m| m == "3") {
            let values = config
                .get("backgroundmargins")
                .context("missing BackgroundMargins")?
                .split(',')
                .map(|v| v.trim().parse::<u32>())
                .collect::<Result<Vec<_>, _>>()?;
            Some(
                <[u32; 4]>::try_from(values)
                    .map_err(|_| anyhow::anyhow!("expected four background margins"))?,
            )
        } else {
            None
        };
        let mut measures = HashMap::new();
        let mut meters = Vec::new();
        let mut prev = (0., 0., 0., 0.);
        for (name, section) in &ini.sections {
            let Some(kind) = section.get("meter") else {
                continue;
            };
            let opts = ini.resolve(section).with_context(|| format!("[{name}]"))?;
            let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or("0");
            let mut x = coordinate(get("x"), prev.0, prev.2)?;
            let y = coordinate(get("y"), prev.1, prev.3)?;
            let w = get("w").parse::<f32>()?;
            let h = get("h").parse::<f32>()?;
            ensure!(
                w.is_finite() && h.is_finite() && w > 0. && h > 0.,
                "[{name}] requires positive W and H"
            );
            let mut binding = None;
            if let Some(key) = opts.get("measurename") {
                let key = key.to_ascii_lowercase();
                if measures.contains_key(&key) {
                    binding = Some(key);
                } else if let Some(measure) = Measure::parse(&ini.resolve(ini.section(&key)?)?)? {
                    measures.entry(key.clone()).or_insert(measure);
                    binding = Some(key);
                }
            }
            let mut bar = None;
            let label = match kind.to_ascii_lowercase().as_str() {
                "string" => {
                    let label = Label::parse(&ini, &opts, binding.is_some())
                        .with_context(|| format!("[{name}]"))?;
                    x -= match label.align {
                        Align::Left => 0.,
                        Align::Center => w / 2.,
                        Align::Right => w,
                    };
                    Some(label)
                }
                "bar" => {
                    ensure!(binding.is_some(), "[{name}] requires a numeric measure");
                    ensure!(
                        opts.get("barorientation")
                            .is_some_and(|v| v.eq_ignore_ascii_case("horizontal")),
                        "only horizontal bars supported"
                    );
                    bar = Some(color(&opts, "barcolor", 0x00ff00ff)?);
                    None
                }
                "image" if opts.contains_key("solidcolor") && !opts.contains_key("imagename") => {
                    None
                }
                _ => bail!("unsupported meter [{name}] ({kind})"),
            };
            prev = (x, y, w, h);
            width = width.max(x + w);
            height = height.max(y + h);
            meters.push(Meter {
                x,
                y,
                w,
                h,
                color: color(&opts, "solidcolor", 0)?,
                label,
                binding,
                bar,
                percent: opts.get("percentual").is_some_and(|v| v == "1"),
            });
        }
        if let Some([_, _, right, bottom]) = margins {
            for meter in &meters {
                width = width.max(meter.x + meter.w + right as f32);
                height = height.max(meter.y + meter.h + bottom as f32);
            }
        }
        ensure!(
            !meters.is_empty() && width > 0. && height > 0. && width <= 16384. && height <= 16384.,
            "invalid or empty skin"
        );
        Ok(Self {
            update: Duration::from_millis(update.max(16)),
            background,
            width,
            height,
            meters,
            measures,
            margins,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn clock_uses_style_overrides_and_previous_meter_bounds() -> Result<()> {
        let skin = Skin::load(Path::new("examples/Clock.ini"))?;
        let [panel, clock, date] = skin.meters.as_slice() else {
            bail!("expected panel, clock and date in declaration order")
        };
        assert_eq!(panel.color, 0x141d2ae0);
        assert_eq!((clock.x, clock.y, date.y), (0., 6., 52.));
        let label = clock.label.as_ref().context("missing clock label")?;
        assert_eq!(label.size, 32.);
        assert_eq!(label.color, 0xf4f9ffff);
        let now = Local
            .with_ymd_and_hms(2026, 12, 17, 15, 59, 59)
            .single()
            .unwrap();
        assert_eq!(label.text(now, Locale::en_US, None), "15:59:59");
        assert_eq!(
            label.text(now + Duration::from_secs(1), Locale::en_US, None),
            "16:00:00"
        );
        Ok(())
    }

    #[test]
    fn utf16_skin_resolves_mixed_case_options_and_relative_positions() -> Result<()> {
        let source = "\u{feff}[Variables]\r\nDay=木曜日\r\n[Title]\r\nText=#DAY#\r\nY=0r";
        let bytes: Vec<_> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let ini = Ini::parse(&bytes)?;
        let opts = ini.resolve(ini.section("TITLE")?)?;
        assert_eq!(opts["text"], "木曜日");
        assert_eq!(coordinate(&opts["y"], 40., 14.)?, 40.);
        Ok(())
    }

    #[test]
    fn bad_format_fails_before_the_first_frame() -> Result<()> {
        let ini = Ini::parse(b"[Time]\nMeasure=Time\nFormat=%Q\n[Text]\nMeasureName=Time")?;
        assert!(Label::parse(&ini, ini.section("text")?, false).is_err());
        Ok(())
    }
}
