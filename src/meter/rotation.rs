use crate::{formula::number, ini::Options, measure::Readings, raster};
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::RgbaImage;
use std::{f64::consts::TAU, sync::Arc};

pub struct Rotation {
    key: Option<String>,
    remainder: u32,
    pub start: f64,
    pub sweep: f64,
}

fn option(opts: &Options, name: &str, default: f64) -> Result<f64> {
    let value = opts.get(name).map_or(Ok(default), |value| number(value))?;
    ensure!(value.abs() <= 1_000_000., "invalid {name}");
    Ok(value)
}

impl Rotation {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let key = opts
            .get("measurename")
            .filter(|name| !name.is_empty())
            .map(|name| name.to_ascii_lowercase());
        if let Some(name) = &key {
            ensure!(values.contains_key(name), "unknown measure {name}");
        }
        let remainder = opts
            .get("valueremainder")
            .or_else(|| opts.get("valuereminder"))
            .map_or(Ok(0.), |raw| number(raw))?;
        ensure!(
            (0.0..=u32::MAX as f64).contains(&remainder),
            "invalid ValueRemainder"
        );
        Ok(Self {
            key,
            remainder: remainder as u32,
            start: option(opts, "startangle", 0.)?,
            sweep: option(opts, "rotationangle", TAU)?,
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
    pixels: RgbaImage,
    pivot: (f64, f64),
    rotation: Rotation,
    angle: Option<f64>,
    pub offset: (f32, f32),
    pub image: Option<Arc<RenderImage>>,
}

impl Rotator {
    pub fn parse(opts: &Options, values: &Readings, w: &mut f32, h: &mut f32) -> Result<Self> {
        let name = opts
            .get("imagename")
            .context("Rotator requires ImageName")?;
        let pixels = raster::load(&super::picture::path(opts, name), opts)?;
        let rotation = Rotation::parse(opts, values)?;
        ensure!(rotation.key.is_some(), "Rotator requires MeasureName");
        if *w == 0. {
            *w = pixels.width() as f32;
        }
        if *h == 0. {
            *h = pixels.height() as f32;
        }
        Ok(Self {
            pixels,
            pivot: (option(opts, "offsetx", 0.)?, option(opts, "offsety", 0.)?),
            rotation,
            angle: None,
            offset: (0., 0.),
            image: None,
        })
    }

    pub fn update(&mut self, readings: &Readings, (w, h): (f32, f32)) -> Result<bool> {
        let angle = (self.rotation.start + self.rotation.sweep * self.rotation.fraction(readings))
            .rem_euclid(TAU);
        if self.angle == Some(angle) {
            return Ok(false);
        }
        let target = (f64::from(w) / 2., f64::from(h) / 2.);
        let (pixels, offset) = raster::rotated(&self.pixels, self.pivot, target, angle)?;
        self.offset = offset;
        self.image = Some(raster::render(pixels));
        self.angle = Some(angle);
        Ok(true)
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
        let mut hand = Rotator::parse(&opts, &readings, &mut 40., &mut 30.)?;
        assert!(hand.update(&readings, (40., 30.))?);
        assert_eq!(hand.offset, (19., 14.));
        readings.get_mut("seconds").unwrap().value = 15.;
        assert!(hand.update(&readings, (40., 30.))?);
        assert_eq!(hand.offset, (19., 14.));
        let frame = hand.image.as_ref().unwrap().clone();
        assert_eq!(&frame.as_bytes(0).unwrap()[..4], &[17, 1, 0, 255]);
        readings.get_mut("seconds").unwrap().value = 75.;
        assert!(!hand.update(&readings, (40., 30.))?);
        assert!(Arc::ptr_eq(hand.image.as_ref().unwrap(), &frame));
        readings.get_mut("seconds").unwrap().value = 30.;
        assert!(hand.update(&readings, (40., 30.))?);
        assert_eq!(hand.offset, (15., 14.));
        Ok(())
    }
}
