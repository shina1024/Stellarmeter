use super::{color, picture};
use crate::{formula::number, ini::Options, measure::Readings, raster};
use anyhow::{Context, Result, bail, ensure};
use tiny_skia::{FilterQuality, Paint, Pattern, Pixmap, Rect, SpreadMode, Transform};

pub struct Bar {
    pub key: String,
    pub color: u32,
    vertical: bool,
    flip: bool,
    border: f32,
    image: Option<Pixmap>,
}

impl Bar {
    pub fn parse(opts: &Options, values: &Readings, w: &mut f32, h: &mut f32) -> Result<Self> {
        let key = opts
            .get("measurename")
            .context("missing Bar measure")?
            .to_ascii_lowercase();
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
        let flip = opts.get("flip").is_some_and(|s| s == "1");
        let border = opts.get("barborder").map_or(Ok(0.), |s| number(s))?.trunc() as f32;
        ensure!((0.0..=16384.).contains(&border), "invalid BarBorder");
        let color = color(opts, "barcolor", 0x008000ff)?;
        let image = if let Some(name) = opts.get("barimage").filter(|n| !n.is_empty()) {
            let pixels = raster::load(&picture::path(opts, name), opts)?;
            *w = pixels.width() as f32;
            *h = pixels.height() as f32;
            ensure!(
                border * 2. <= if vertical { *h } else { *w },
                "BarBorder exceeds image length"
            );
            Some(raster::pixmap(pixels)?)
        } else {
            None
        };
        Ok(Self {
            key,
            color,
            vertical,
            flip,
            border,
            image,
        })
    }

    pub fn has_image(&self) -> bool {
        self.image.is_some()
    }

    fn length(&self, w: f32, h: f32, fraction: f32) -> (f32, f32) {
        let extent = if self.vertical { h } else { w };
        (
            extent,
            (extent - 2. * self.border).max(0.) * fraction.clamp(0., 1.),
        )
    }

    pub fn area(&self, w: f32, h: f32, fraction: f32) -> [f32; 4] {
        let (extent, filled) = self.length(w, h, fraction);
        let start = if self.vertical != self.flip {
            extent - filled
        } else {
            0.
        };
        if self.vertical {
            [0., start, w, filled]
        } else {
            [start, 0., filled, h]
        }
    }

    pub fn paint_image(&self, target: &mut Pixmap, matrix: Transform, fraction: f32) {
        let Some(image) = &self.image else { return };
        let (w, h) = (image.width() as f32, image.height() as f32);
        let (extent, filled) = self.length(w, h, fraction);
        let border = self.border;
        let start = if self.vertical != self.flip {
            extent - filled - 2. * border
        } else {
            0.
        };
        for (source, dest, length) in [
            (0., start, border),
            (start + border, start + border, filled),
            (extent - border, start + border + filled, border),
        ] {
            if length <= 0. {
                continue;
            }
            let offset = dest - source;
            let (rect, pattern) = if self.vertical {
                (
                    Rect::from_xywh(0., dest, w, length),
                    Transform::from_translate(0., offset),
                )
            } else {
                (
                    Rect::from_xywh(dest, 0., length, h),
                    Transform::from_translate(offset, 0.),
                )
            };
            let Some(rect) = rect else { continue };
            let paint = Paint {
                shader: Pattern::new(
                    image.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    1.,
                    pattern,
                ),
                anti_alias: false,
                ..Paint::default()
            };
            target.fill_rect(rect, &paint, matrix, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;
    use image::{Rgba, RgbaImage};

    fn parse(raw: &str, w: &mut f32, h: &mut f32) -> Result<Bar> {
        let ini = crate::ini::Ini::parse(format!("[Bar]\nMeasureName=Load\n{raw}").as_bytes())?;
        let values = Readings::from([("load".into(), Reading::default())]);
        Bar::parse(ini.section("bar")?, &values, w, h)
    }

    #[test]
    fn solid_bars_fill_from_the_correct_side_and_clamp_values() -> Result<()> {
        for (options, expected) in [
            ("", [0., 15., 12., 5.]),
            ("Flip=1", [0., 0., 12., 5.]),
            ("BarOrientation=Horizontal", [0., 0., 3., 20.]),
            ("BarOrientation=Horizontal\nFlip=1", [9., 0., 3., 20.]),
        ] {
            let bar = parse(options, &mut 12., &mut 20.)?;
            assert_eq!(bar.color, 0x008000ff);
            assert_eq!(bar.area(12., 20., 0.25), expected);
            assert_eq!(bar.area(12., 20., 1.5), [0., 0., 12., 20.]);
        }
        Ok(())
    }

    #[test]
    fn image_bars_keep_the_caps_and_reveal_the_matching_end_of_the_center() -> Result<()> {
        let dir = tempfile::tempdir()?;
        RgbaImage::from_fn(10, 3, |x, _| Rgba([(x + 1) as u8, 0, 0, 255]))
            .save(dir.path().join("strip.png"))?;
        let raw = format!(
            "BarOrientation=Horizontal\nImagePath={}\nBarImage=strip\nBarBorder=2",
            dir.path().display()
        );
        for (flip, expected) in [
            (0, [1, 2, 3, 4, 5, 9, 10, 0, 0, 0]),
            (1, [0, 0, 0, 1, 2, 6, 7, 8, 9, 10]),
        ] {
            let (mut w, mut h) = (80., 20.);
            let bar = parse(&format!("{raw}\nFlip={flip}"), &mut w, &mut h)?;
            assert_eq!((w, h), (10., 3.));
            let mut image = Pixmap::new(10, 3).unwrap();
            bar.paint_image(&mut image, Transform::identity(), 0.5);
            assert_eq!(
                image.pixels()[..10]
                    .iter()
                    .map(|c| c.red())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        Ok(())
    }

    #[test]
    fn empty_vertical_image_keeps_both_caps_at_the_bottom_and_respects_padding() -> Result<()> {
        let dir = tempfile::tempdir()?;
        RgbaImage::from_fn(2, 6, |_, y| Rgba([0, 0, (y + 1) as u8, 255]))
            .save(dir.path().join("bar.png"))?;
        let opts = format!(
            "ImagePath={}\nBarImage=bar.png\nBarBorder=1",
            dir.path().display()
        );
        let bar = parse(&opts, &mut 0., &mut 0.)?;
        let mut image = Pixmap::new(10, 10).unwrap();
        bar.paint_image(&mut image, Transform::from_translate(2., 1.), 0.);
        assert_eq!(image.pixel(2, 4).unwrap().alpha(), 0);
        assert_eq!(image.pixel(2, 5).unwrap().blue(), 1);
        assert_eq!(image.pixel(2, 6).unwrap().blue(), 6);
        assert_eq!(image.pixel(4, 6).unwrap().alpha(), 0);
        Ok(())
    }
}
