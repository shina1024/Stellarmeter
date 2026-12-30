use super::{color, picture};
use crate::{
    ini::Options,
    measure::{Readings, string::read_int},
    raster,
};
use anyhow::{Context, Result, ensure};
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
    #[cfg(test)]
    pub fn parse(
        opts: &Options,
        values: &Readings,
        prev: Option<&Self>,
        w: &mut f32,
        h: &mut f32,
    ) -> Result<Self> {
        Self::parse_named(opts, values, prev, w, h, "Meter")
    }

    pub(super) fn parse_named(
        opts: &Options,
        values: &Readings,
        prev: Option<&Self>,
        w: &mut f32,
        h: &mut f32,
        source: &str,
    ) -> Result<Self> {
        let key = opts
            .get("measurename")
            .context("missing Bar measure")?
            .to_ascii_lowercase();
        ensure!(values.contains_key(&key), "unknown bar measure {key}");
        let orientation = opts.get("barorientation").map(String::as_str).unwrap_or("");
        let vertical = match orientation.to_ascii_lowercase().as_str() {
            "" | "vertical" => true,
            "horizontal" => false,
            _ => {
                crate::measure::invalid_enum(source, "BarOrientation", orientation);
                true
            }
        };
        let flip = crate::section::enabled(opts, "flip");
        let border = opts.get("barborder").map_or(0, |raw| read_int(raw, 0)) as f32;
        let color = color(opts, "barcolor", 0x008000ff)?;
        let image = if let Some(name) = opts.get("barimage").filter(|n| !n.is_empty()) {
            picture::validate_flip(opts, "imageflip", "ImageFlip", source);
            picture::load_optional(&picture::path(opts, name), opts)?
                .map(|pixels| {
                    *w = pixels.width() as f32;
                    *h = pixels.height() as f32;
                    raster::pixmap(pixels)
                })
                .transpose()?
        } else {
            None
        };
        if image.is_none()
            && let Some(old) = prev.and_then(|previous| previous.image.as_ref())
        {
            *w = old.width() as f32;
            *h = old.height() as f32;
        }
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

    pub(crate) fn image(&self) -> Option<&Pixmap> {
        self.image.as_ref()
    }

    pub(crate) fn segments(
        &self,
        w: f32,
        h: f32,
        fraction: f32,
    ) -> impl Iterator<Item = ([f32; 4], [f32; 2])> {
        let (extent, filled) = self.length(w, h, fraction);
        let border = self.border;
        let start = if self.vertical != self.flip {
            extent - filled - 2. * border
        } else {
            0.
        };
        let rect = move |position, length| {
            if self.vertical {
                [0., position, w, length]
            } else {
                [position, 0., length, h]
            }
        };
        [
            (0., start, border),
            (extent - border, start + border + filled, border),
            (start + border, start + border, filled),
        ]
        .into_iter()
        .filter(|&(_, _, len)| len > 0.)
        .map(move |(source, dest, len)| {
            let [sx, sy, _, _] = rect(source, len);
            (rect(dest, len), [sx, sy])
        })
    }

    pub fn paint_image(&self, target: &mut Pixmap, matrix: Transform, fraction: f32) {
        let Some(image) = &self.image else { return };
        let (w, h) = (image.width() as f32, image.height() as f32);
        for ([x, y, w, h], [sx, sy]) in self.segments(w, h, fraction) {
            let Some(rect) = Rect::from_xywh(x, y, w, h) else {
                continue;
            };
            let pattern = Transform::from_translate(x - sx, y - sy);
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
    use crate::{
        ini::Ini,
        measure::Reading,
        meter::{Kind, Meter},
    };
    use image::{Rgba, RgbaImage};

    fn parse(raw: &str, w: &mut f32, h: &mut f32) -> Result<Bar> {
        let ini = crate::ini::Ini::parse(format!("[Bar]\nMeasureName=Load\n{raw}").as_bytes())?;
        let values = Readings::from([("load".into(), Reading::default())]);
        Bar::parse(ini.section("bar")?, &values, None, w, h)
    }

    #[test]
    fn solid_bars_fill_from_the_correct_side_and_clamp_values() -> Result<()> {
        for (options, expected) in [
            ("", [0., 15., 12., 5.]),
            ("Flip=1", [0., 0., 12., 5.]),
            ("BarOrientation=", [0., 15., 12., 5.]),
            ("BarOrientation=Diagonal", [0., 15., 12., 5.]),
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
    fn missing_bar_images_leave_the_solid_bar_and_configured_size() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let opts = format!("ImagePath={}\nBarImage=missing.png", dir.path().display());
        let (mut w, mut h) = (12., 20.);
        let bar = parse(&opts, &mut w, &mut h)?;
        assert_eq!((w, h), (12., 20.));
        assert!(!bar.has_image());
        assert_eq!(bar.area(12., 20., 0.25), [0., 15., 12., 5.]);
        Ok(())
    }

    #[test]
    fn bar_border_uses_rainmeter_read_int_prefixes() -> Result<()> {
        assert_eq!(parse("BarBorder=2abc", &mut 12., &mut 20.)?.border, 2.);
        assert_eq!(parse("BarBorder=abc", &mut 12., &mut 20.)?.border, 0.);
        assert_eq!(parse("BarBorder=-1", &mut 12., &mut 20.)?.border, -1.);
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

    fn meter(raw: &str, values: &Readings, prev: Option<&Meter>) -> Result<Meter> {
        let ini = Ini::parse(format!("[Bar]\nMeter=Bar\nMeasureName=Load\n{raw}").as_bytes())?;
        match prev {
            Some(prev) => Meter::parse_refresh(ini.section("bar")?, None, prev, values),
            None => Meter::parse(ini.section("bar")?, None, values),
        }
    }

    #[test]
    fn dynamic_image_removal_keeps_rainmeter_size_only_when_the_old_image_loaded() -> Result<()> {
        let dir = tempfile::tempdir()?;
        RgbaImage::new(10, 3).save(dir.path().join("bar.png"))?;
        let values = Readings::from([("load".into(), Reading::default())]);
        let base = dir.path().display();

        let loaded = meter(
            &format!("ImagePath={base}\nBarImage=bar.png\nW=5\nH=7"),
            &values,
            None,
        )?;
        assert_eq!((loaded.w, loaded.h), (10., 3.));

        for raw in [
            "W=5\nH=7".to_owned(),
            format!("ImagePath={base}\nBarImage=missing.png\nW=5\nH=7"),
        ] {
            let next = meter(&raw, &values, Some(&loaded))?;
            assert_eq!((next.w, next.h), (10., 3.));
            let Kind::Bar(bar) = &next.kind else {
                unreachable!()
            };
            assert!(!bar.has_image());
        }

        let missing = meter(
            &format!("ImagePath={base}\nBarImage=missing.png\nW=5\nH=7"),
            &values,
            None,
        )?;
        assert_eq!((missing.w, missing.h), (5., 7.));
        let removed = meter("W=8\nH=9", &values, Some(&missing))?;
        assert_eq!((removed.w, removed.h), (8., 9.));
        Ok(())
    }

    #[test]
    fn invalid_bar_enums_fall_back_and_log() -> Result<()> {
        let dir = tempfile::tempdir()?;
        RgbaImage::new(10, 3).save(dir.path().join("strip.png"))?;
        let values = Readings::from([("load".into(), Reading::default())]);
        let opts = Options::from([
            ("measurename".into(), "Load".into()),
            ("barimage".into(), "strip.png".into()),
            (
                "imagepath".into(),
                dir.path().to_string_lossy().into_owned(),
            ),
            ("barorientation".into(), "Bogus".into()),
            ("imageflip".into(), "Bogus".into()),
        ]);
        let mut w = 12.;
        let mut h = 20.;
        let bar = Bar::parse_named(
            &opts,
            &values,
            None,
            &mut w,
            &mut h,
            "bar-enum-fallback-test",
        )?;
        assert_eq!((w, h), (10., 3.));
        assert!(bar.has_image());
        assert_eq!(bar.area(10., 3., 0.5), [0., 1.5, 10., 1.5]);

        let entries = crate::debug::test_log_entries();
        for message in [
            "BarOrientation=Bogus is not valid",
            "ImageFlip=Bogus is not valid",
        ] {
            assert!(entries.iter().any(|(source, logged)| {
                source == "bar-enum-fallback-test" && logged == message
            }));
        }
        Ok(())
    }
}
