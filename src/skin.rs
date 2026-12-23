mod containment;
mod context;
mod layout;
use crate::{
    ini::{Ini, Options},
    layer::Layer,
    measure::Measures,
    meter::{Bevel, Fill, components, edges},
    section::Section,
};
use anyhow::{Context, Result, ensure};
pub use context::ContextEntry;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Skin {
    pub initialized: bool,
    pub focused: Option<usize>,
    pub update: Option<Duration>,
    pub transition_update: u32,
    pub background: Option<PathBuf>,
    pub fill: Fill,
    frame: layout::Frame,
    pub width: f32,
    pub height: f32,
    pub layers: Vec<Layer>,
    pub ini: Ini,
    pub config: Options,
    pub measures: Measures,
    pub margins: Option<[u32; 4]>,
    pub drag_margins: [i32; 4],
    pub bevel: Option<Bevel>,
}

impl Skin {
    pub fn load(path: &Path) -> Result<Self> {
        Self::load_in(path, None)
    }

    pub fn load_in(path: &Path, library: Option<&Path>) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let ini = Ini::load(&path, library)?;
        let root = path.parent().context("missing skin directory")?;
        Self::from_ini(ini, root)
    }
    pub(crate) fn from_ini(mut ini: Ini, root: &Path) -> Result<Self> {
        let config = context::resolve_config(&ini)?;
        let update = config.get("update").map_or(Ok(1000_i32), |v| v.parse())?;
        let update = (update >= 0).then(|| Duration::from_millis(update.max(16) as u64));
        let transition_update = config
            .get("transitionupdate")
            .map_or(Ok(100.), |value| crate::formula::number(value))?
            .clamp(1., u32::MAX as f64) as u32;
        let mode = config.get("backgroundmode").map(String::as_str);
        let fill = if mode == Some("2") {
            Fill::parse(&config, 0x808080ff)?
        } else {
            Fill::default()
        };
        let background = config
            .get("background")
            .filter(|s| !s.is_empty() && !matches!(mode, Some("1" | "2")))
            .map(|name| root.join(name));
        let (mut width, mut height) = (0_f32, 0_f32);
        if let Some(path) = &background {
            let (w, h) =
                image::image_dimensions(path).with_context(|| path.display().to_string())?;
            width = w as f32;
            height = h as f32;
        }
        let margins = matches!(mode, Some("2" | "3"))
            .then(|| edges(&config, "backgroundmargins"))
            .transpose()?;
        let drag_margins = parse_drag_margins(&config)?;
        let bevel = if mode == Some("2") {
            Bevel::parse(&config)?
        } else {
            None
        };
        let frame = layout::Frame::new(&config, width, height, ini.syntax_v2)?;
        frame.prime(&mut ini);
        for (name, opts) in &ini.sections {
            if opts.contains_key("meter") {
                ini.meters.insert(name.clone(), [0; 4]);
            }
        }
        let measures = Measures::parse(&ini)?;
        let mut layers = Vec::new();
        for (name, section) in &ini.sections {
            if !section.contains_key("meter") {
                continue;
            }
            let section = Section::new(&ini, name, &measures.values)?;
            let layer = Layer::new(section, layers.last(), &measures.values)
                .with_context(|| format!("[{name}]"))?;
            ini.meters.insert(name.clone(), layer.bounds());
            layers.push(layer);
        }
        ensure!(!layers.is_empty(), "empty skin");
        let mut skin = Self {
            frame,
            initialized: false,
            focused: None,
            update,
            transition_update,
            background,
            fill,
            width,
            height,
            layers,
            ini,
            config,
            measures,
            margins,
            drag_margins,
            bevel,
        };
        if !skin.accurate_text() && skin.layers.iter().any(|l| l.meter.edit.is_some()) {
            eprintln!("Meter=TextEdit requires AccurateText=1 or SyntaxVersion=2 for input");
        }
        skin.link_meters()?;
        skin.fit()?;
        Ok(skin)
    }

    pub fn context_entries(&self) -> Result<Vec<ContextEntry>> {
        context::context_entries(&self.ini)
    }

    pub fn set_rainmeter_option(&mut self, key: &str, value: &str) -> Result<()> {
        let options = self.ini.section_mut("rainmeter");
        if value.is_empty() {
            options.remove(key);
        } else {
            options.insert(key.into(), value.into());
        }
        self.config = context::resolve_config(&self.ini)?;
        Ok(())
    }
}

fn parse_drag_margins(opts: &Options) -> Result<[i32; 4]> {
    let Some(value) = opts.get("dragmargins") else {
        return Ok([0; 4]);
    };
    let mut parts = components(value);
    let mut result = [0; 4];
    for side in &mut result {
        let raw = parts
            .next()
            .context("expected four values in DragMargins")?;
        let n = crate::formula::number(raw)?;
        ensure!(
            (i32::MIN as f64..=i32::MAX as f64).contains(&n),
            "invalid DragMargins"
        );
        *side = n.trunc() as i32;
    }
    ensure!(
        parts.next().is_none(),
        "expected four values in DragMargins"
    );
    Ok(result)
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
        assert_eq!(panel.fill.start, 0x141d2ae0);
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
