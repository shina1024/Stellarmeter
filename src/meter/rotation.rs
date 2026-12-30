use crate::{
    ini::Options,
    measure::{
        Readings,
        string::{read_float, read_int, read_uint},
    },
    raster,
};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::RgbaImage;
use std::{
    f64::consts::TAU,
    sync::{Arc, OnceLock},
};

pub struct Rotation {
    key: Option<String>,
    pub(super) remainder: u32,
    pub start: f64,
    pub sweep: f64,
}

fn option(opts: &Options, name: &str, default: f64) -> Result<f64> {
    let value = opts
        .get(name)
        .map_or(default, |raw| read_float(raw, default));
    ensure!(
        value.is_finite() && value.abs() <= 1_000_000.,
        "invalid {name}"
    );
    Ok(value)
}

impl Rotation {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        Self::parse_with(opts, values, false, TAU)
    }

    pub fn parse_roundline(opts: &Options, values: &Readings) -> Result<Self> {
        Self::parse_with(opts, values, true, 62_832. / 10_000.)
    }

    fn parse_with(
        opts: &Options,
        values: &Readings,
        unsigned_remainder: bool,
        default_sweep: f64,
    ) -> Result<Self> {
        let key = opts
            .get("measurename")
            .filter(|name| !name.is_empty())
            .map(|name| name.to_ascii_lowercase());
        if let Some(name) = &key {
            ensure!(values.contains_key(name), "unknown measure {name}");
        }
        let remainder = if unsigned_remainder {
            let value = opts.get("valuereminder").map_or(0, |raw| read_uint(raw, 0));
            opts.get("valueremainder")
                .map_or(value, |raw| read_uint(raw, value))
        } else {
            let mut value = opts.get("valuereminder").map_or(0, |raw| read_int(raw, 0));
            value = opts
                .get("valueremainder")
                .map_or(value, |raw| read_int(raw, value));
            value.max(0) as u32
        };
        Ok(Self {
            key,
            remainder,
            start: option(opts, "startangle", 0.)?,
            sweep: option(opts, "rotationangle", default_sweep)?,
        })
    }

    pub fn fraction(&self, values: &Readings) -> f64 {
        let Some(key) = &self.key else { return 1. };
        let reading = &values[key];
        if self.remainder != 0 {
            let period = f64::from(self.remainder);
            (reading.value.trunc() % period) / period
        } else {
            reading.fraction
        }
    }
}

pub struct Rotator {
    pub(crate) pixels: RgbaImage,
    pub(crate) pivot: (f64, f64),
    rotation: Rotation,
    pub(crate) angle: Option<f64>,
    pub(crate) frame: Option<raster::RotationFrame>,
    pub(crate) image: OnceLock<Arc<RenderImage>>,
}

impl Rotator {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let name = opts
            .get("imagename")
            .context("Rotator requires ImageName")?;
        let pixels = raster::load(&super::picture::path(opts, name), opts)?;
        let rotation = Rotation::parse(opts, values)?;
        ensure!(rotation.key.is_some(), "Rotator requires MeasureName");
        Ok(Self {
            pixels,
            pivot: (option(opts, "offsetx", 0.)?, option(opts, "offsety", 0.)?),
            rotation,
            angle: None,
            frame: None,
            image: OnceLock::new(),
        })
    }

    pub fn update(&mut self, readings: &Readings, (w, h): (f32, f32)) -> Result<bool> {
        let angle = self.rotation.start + self.rotation.sweep * self.rotation.fraction(readings);
        if self.angle == Some(angle) {
            return Ok(false);
        }
        let target = (f64::from(w) / 2., f64::from(h) / 2.);
        self.frame = Some(raster::rotation_frame(
            &self.pixels,
            self.pivot,
            target,
            angle.rem_euclid(TAU),
        )?);
        self.image.take();
        self.angle = Some(angle);
        Ok(true)
    }

    pub(crate) fn fallback(&self) -> Option<(&Arc<RenderImage>, (f32, f32))> {
        let frame = self.frame.as_ref()?;
        let image = self
            .image
            .get_or_init(|| raster::render(frame.render(&self.pixels)));
        Some((image, frame.offset))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;
    use image::Rgba;

    #[test]
    fn rotator_tracks_pivot_and_reuses_a_wrapped_frame() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("hand.png");
        RgbaImage::from_fn(6, 2, |x, y| Rgba([x as u8, y as u8, 17, 255])).save(&path)?;
        let opts = Options::from([
            ("imagename".into(), path.to_string_lossy().into_owned()),
            ("measurename".into(), "Seconds".into()),
            ("valueremainder".into(), "60".into()),
            ("offsetx".into(), "1".into()),
            ("offsety".into(), "1".into()),
        ]);
        let mut readings = Readings::from([("seconds".into(), Reading::default())]);
        let mut hand = Rotator::parse(&opts, &readings)?;
        assert!(hand.update(&readings, (40., 30.))?);
        assert_eq!(hand.frame.as_ref().unwrap().offset, (19., 14.));
        readings.get_mut("seconds").unwrap().value = 15.;
        assert!(hand.update(&readings, (40., 30.))?);
        assert!(hand.image.get().is_none());
        let (image, offset) = hand.fallback().unwrap();
        assert_eq!(offset, (19., 14.));
        let frame = image.clone();
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], &[17, 1, 0, 255]);
        readings.get_mut("seconds").unwrap().value = 75.;
        assert!(!hand.update(&readings, (40., 30.))?);
        assert!(Arc::ptr_eq(hand.fallback().unwrap().0, &frame));
        readings.get_mut("seconds").unwrap().value = 30.;
        assert!(hand.update(&readings, (40., 30.))?);
        assert!(hand.image.get().is_none());
        assert_eq!(hand.fallback().unwrap().1, (15., 14.));
        Ok(())
    }

    #[test]
    fn rotation_options_use_rainmeter_read_prefixes_and_typo_default_chain() -> Result<()> {
        let opts = Options::from([
            ("startangle".into(), "2abc".into()),
            ("rotationangle".into(), "abc".into()),
            ("valuereminder".into(), "60".into()),
            ("valueremainder".into(), String::new()),
        ]);
        let rotation = Rotation::parse(&opts, &Readings::new())?;
        assert_eq!(rotation.start, 2.);
        assert_eq!(rotation.sweep, 0.);
        assert_eq!(rotation.remainder, 60);
        Ok(())
    }
}
