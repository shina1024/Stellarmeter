use super::check_size;
use crate::{
    ini::Options,
    measure::string::{read_float, read_int},
    meter::components,
};
use anyhow::Result;
use image::{Rgba, RgbaImage, imageops};

pub(super) fn crop(pixels: RgbaImage, opts: &Options) -> Result<RgbaImage> {
    let Some(value) = opts.get("imagecrop").filter(|value| !value.is_empty()) else {
        return Ok(pixels);
    };
    let mut values = components(value);
    let (Some(x), Some(y), Some(width), Some(height)) =
        (values.next(), values.next(), values.next(), values.next())
    else {
        return Ok(pixels);
    };
    let x = read_int(x, 0);
    let y = read_int(y, 0);
    let width = read_int(width, 0);
    let height = read_int(height, 0);
    let mode = values.next().map_or(1, |value| read_int(value, 0));
    if width < 0 || height < 0 {
        return Ok(pixels);
    }
    let (w, h) = (width as u32, height as u32);
    check_size(w, h)?;
    let (sw, sh) = pixels.dimensions();
    let (ox, oy) = match mode {
        2 => (sw, 0),
        3 => (sw, sh),
        4 => (0, sh),
        5 => (sw / 2, sh / 2),
        _ => (0, 0),
    };
    let x = x.saturating_add(ox as i32);
    let y = y.saturating_add(oy as i32);
    Ok(RgbaImage::from_fn(w, h, |u, v| {
        let sx = i64::from(x) + i64::from(u);
        let sy = i64::from(y) + i64::from(v);
        if (0..i64::from(sw)).contains(&sx) && (0..i64::from(sh)).contains(&sy) {
            *pixels.get_pixel(sx as u32, sy as u32)
        } else {
            Rgba([0; 4])
        }
    }))
}

pub(super) fn transform(mut pixels: RgbaImage, opts: &Options) -> Result<RgbaImage> {
    let flip = match opts
        .get("imageflip")
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("horizontal") => [true, false],
        Some("vertical") => [false, true],
        Some("both") => [true, true],
        _ => [false, false],
    };
    let angle = opts
        .get("imagerotate")
        .map_or(0., |raw| read_float(raw, 0.));
    let degrees = if angle.is_finite() {
        angle.rem_euclid(360.)
    } else {
        0.
    };
    let grey = crate::section::enabled(opts, "greyscale");
    let tint = super::color::matrix(opts)?;
    let arbitrary = degrees % 90. != 0.;
    if (arbitrary || grey || tint.is_some())
        && let Ok(filtered) = crate::view::image_effects(
            &pixels,
            if arbitrary { angle as f32 } else { 0. },
            flip,
            grey,
            tint,
        )
    {
        if arbitrary {
            return Ok(filtered);
        }
        pixels = filtered;
    } else {
        if grey || tint.is_some() {
            super::color::adjust(&mut pixels, opts)?;
        }
        match flip {
            [true, false] => imageops::flip_horizontal_in_place(&mut pixels),
            [false, true] => imageops::flip_vertical_in_place(&mut pixels),
            [true, true] => imageops::rotate180_in_place(&mut pixels),
            _ => {}
        }
    }
    stellarmeter_render::rotate_image(pixels, degrees)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> RgbaImage {
        RgbaImage::from_fn(6, 4, |x, y| Rgba([x as u8, y as u8, 11, 255]))
    }

    #[test]
    fn crops_use_the_requested_origin_and_pad_outside_pixels() -> Result<()> {
        for (raw, x, y) in [
            ("0,0,2,2", 0, 0),
            ("-2,0,2,2,2", 4, 0),
            ("-2,-2,2,2,3", 4, 2),
            ("0,-2,2,2,4", 0, 2),
            ("-1,-1,2,2,5", 2, 1),
        ] {
            let opts = Options::from([("imagecrop".into(), raw.into())]);
            let result = crop(matrix(), &opts)?;
            assert_eq!(result.dimensions(), (2, 2));
            assert_eq!(result[(0, 0)].0, [x, y, 11, 255]);
        }
        let opts = Options::from([("imagecrop".into(), "-1,0,2,2".into())]);
        let blank = crop(matrix(), &opts)?;
        assert_eq!(blank[(0, 0)].0, [0; 4]);
        assert_eq!(blank[(1, 0)], matrix()[(0, 0)]);
        let original = matrix();
        for raw in ["0,1", "10"] {
            let opts = Options::from([("imagecrop".into(), raw.into())]);
            assert_eq!(crop(matrix(), &opts)?.dimensions(), original.dimensions());
        }
        for raw in ["0,0,4,5,8", "0,0,2,2,-1"] {
            let opts = Options::from([("imagecrop".into(), raw.into())]);
            let fallback = crop(matrix(), &opts)?;
            assert_eq!(fallback[(0, 0)], matrix()[(0, 0)]);
        }
        let opts = Options::from([("imagecrop".into(), "0,0,4,5,8".into())]);
        assert_eq!(crop(matrix(), &opts)?.dimensions(), (4, 5));
        for raw in ["0,0,0,4", "0,0,25000,1"] {
            let opts = Options::from([("imagecrop".into(), raw.into())]);
            assert!(crop(matrix(), &opts).is_err());
        }
        Ok(())
    }

    #[test]
    fn invalid_flip_and_rotation_options_use_rainmeter_fallbacks() -> Result<()> {
        let original = matrix();
        let flipped = transform(
            original.clone(),
            &Options::from([("imageflip".into(), "Diagonal".into())]),
        )?;
        assert_eq!(flipped, original);
        let invalid = transform(
            original.clone(),
            &Options::from([("imagerotate".into(), "abc".into())]),
        )?;
        assert_eq!(invalid, original);
        let prefix = transform(
            original,
            &Options::from([("imagerotate".into(), "90abc".into())]),
        )?;
        assert_eq!(prefix.dimensions(), (4, 6));
        Ok(())
    }

    #[test]
    fn rotation_preserves_effect_bounds_for_relative_meter_positions() -> Result<()> {
        let pixels = RgbaImage::from_pixel(56, 40, Rgba([255, 0, 0, 255]));
        for (angle, size) in [("45", (69, 69)), ("-128", (67, 69)), ("17", (66, 55))] {
            let opts = Options::from([
                ("imagerotate".into(), angle.into()),
                ("greyscale".into(), "1".into()),
                ("imagetint".into(), "00FF00".into()),
            ]);
            let image = transform(pixels.clone(), &opts)?;
            assert_eq!(image.dimensions(), size);
            assert_eq!(image[(size.0 / 2, size.1 / 2)].0, [0, 76, 0, 255]);
            assert_eq!(image[(0, 0)][3], 0);
        }
        Ok(())
    }

    #[test]
    fn flips_before_rotating_and_preserves_straight_alpha() -> Result<()> {
        let opts = Options::from([
            ("imageflip".into(), "Horizontal".into()),
            ("imagerotate".into(), "-90".into()),
        ]);
        let result = transform(matrix(), &opts)?;
        assert_eq!(result.dimensions(), (4, 6));
        assert_eq!(result[(0, 0)], matrix()[(0, 0)]);
        assert_eq!(result[(3, 5)], matrix()[(5, 3)]);
        let data = RgbaImage::from_pixel(2, 2, Rgba([20, 70, 220, 255]));
        let diagonal = transform(data, &Options::from([("imagerotate".into(), "45".into())]))?;
        assert_eq!(diagonal.dimensions(), (4, 4));
        assert_eq!(diagonal[(1, 1)].0, [20, 70, 220, 255]);
        Ok(())
    }
}
