use crate::{
    ini::{Ini, Options},
    layer::Layer,
    measure::Measures,
    section::Section,
};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Skin {
    pub initialized: bool,
    pub update: Option<Duration>,
    pub background: Option<PathBuf>,
    pub width: f32,
    pub height: f32,
    pub layers: Vec<Layer>,
    pub ini: Ini,
    pub config: Options,
    pub measures: Measures,
    pub margins: Option<[u32; 4]>,
}

impl Skin {
    pub fn load(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let ini = Ini::load(&path)?;
        let root = path.parent().context("missing skin directory")?;
        Self::from_ini(ini, root)
    }
    pub(crate) fn from_ini(ini: Ini, root: &Path) -> Result<Self> {
        let config = ini.resolve("rainmeter")?;
        let update = config.get("update").map_or(Ok(1000_i32), |v| v.parse())?;
        let update = (update >= 0).then(|| Duration::from_millis(update.max(16) as u64));
        let background = config
            .get("background")
            .filter(|s| !s.is_empty())
            .map(|name| root.join(name));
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
        let measures = Measures::parse(&ini)?;
        let mut layers = Vec::new();
        let [_, _, right, bottom] = margins.unwrap_or_default();
        for (name, section) in &ini.sections {
            if !section.contains_key("meter") {
                continue;
            }
            let section = Section::new(&ini, name, &measures.values)?;
            let layer = Layer::new(section, layers.last(), &measures.values)
                .with_context(|| format!("[{name}]"))?;
            let meter = &layer.meter;
            width = width.max(meter.x + meter.w + right as f32);
            height = height.max(meter.y + meter.h + bottom as f32);
            layers.push(layer);
        }
        ensure!(
            !layers.is_empty() && width > 0. && height > 0. && width <= 16384. && height <= 16384.,
            "invalid or empty skin"
        );
        Ok(Self {
            initialized: false,
            update,
            background,
            width,
            height,
            layers,
            ini,
            config,
            measures,
            margins,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        measure::Clock,
        meter::{Kind, Meter},
    };
    use anyhow::bail;
    use chrono::{Local, Locale, TimeZone};

    #[test]
    fn clock_uses_style_overrides_and_previous_meter_bounds() -> Result<()> {
        let mut skin = Skin::load(Path::new("examples/Clock.ini"))?;
        let [panel, clock, date] = skin.layers.as_slice() else {
            bail!("expected panel, clock and date in declaration order")
        };
        let (panel, clock, date) = (&panel.meter, &clock.meter, &date.meter);
        assert_eq!(panel.color, 0x141d2ae0);
        assert_eq!((clock.x, clock.y, date.y), (0., 6., 52.));
        let Kind::String(label) = &clock.kind else {
            bail!("missing clock label")
        };
        assert_eq!(label.size, 32.);
        assert_eq!(label.color, 0xf4f9ffff);
        let now = Local
            .with_ymd_and_hms(2026, 12, 17, 15, 59, 59)
            .single()
            .unwrap();
        skin.measures.update(
            &skin.ini,
            Clock {
                now,
                locale: Locale::en_US,
            },
            None,
        )?;
        assert_eq!(label.text(&skin.measures.values)?, "15:59:59");
        skin.measures.update(
            &skin.ini,
            Clock {
                now: now + Duration::from_secs(1),
                locale: Locale::en_US,
            },
            None,
        )?;
        assert_eq!(label.text(&skin.measures.values)?, "16:00:00");
        Ok(())
    }

    #[test]
    fn utf16_skin_resolves_mixed_case_options_and_relative_positions() -> Result<()> {
        let source = "\u{feff}[Variables]\r\nDay=木曜日\r\n[Title]\r\nText=#DAY#\r\nY=0r";
        let bytes: Vec<_> = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let ini = Ini::parse(&bytes)?;
        let opts = ini.resolve("TITLE")?;
        assert_eq!(opts["text"], "木曜日");
        let first = Meter::parse(
            &crate::ini::Options::from([
                ("meter".into(), "String".into()),
                ("y".into(), "40".into()),
                ("w".into(), "10".into()),
                ("h".into(), "14".into()),
            ]),
            None,
            &Default::default(),
        )?;
        let mut second = crate::ini::Options::from([
            ("meter".into(), "String".into()),
            ("w".into(), "10".into()),
            ("h".into(), "14".into()),
        ]);
        second.extend(opts);
        assert_eq!(
            Meter::parse(&second, Some(&first), &Default::default())?.y,
            40.
        );
        Ok(())
    }

    #[test]
    fn bad_format_fails_before_the_first_frame() -> Result<()> {
        let ini = Ini::parse(b"[Time]\nMeasure=Time\nFormat=%Q\n[Text]\nMeasureName=Time")?;
        assert!(Measures::parse(&ini).is_err());
        Ok(())
    }
}
