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
    match degrees {
        0. => Ok(pixels),
        90. => Ok(imageops::rotate90(&pixels)),
        180. => Ok(imageops::rotate180(&pixels)),
        270. => Ok(imageops::rotate270(&pixels)),
        _ => {
            let (w, h) = (f64::from(pixels.width()), f64::from(pixels.height()));
            let (sin, cos) = degrees.to_radians().sin_cos();
            let bounds = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
            let (out_w, out_h) = (bounds.0.ceil() as u32, bounds.1.ceil() as u32);
            check_size(out_w, out_h)?;
            let center = (w * 0.5, h * 0.5);
            Ok(rotate(
                &pixels,
                (out_w, out_h),
                center,
                (bounds.0 * 0.5, bounds.1 * 0.5),
                degrees.to_radians(),
            ))
        }
    }
}

pub struct RotationFrame {
    pub offset: (f32, f32),
    pub size: (u32, u32),
    pivot: (f64, f64),
    center: (f64, f64),
    radians: f64,
}

impl RotationFrame {
    pub fn render(&self, pixels: &RgbaImage) -> RgbaImage {
        rotate(pixels, self.size, self.pivot, self.center, self.radians)
    }
}

pub fn rotation_frame(
    pixels: &RgbaImage,
    pivot: (f64, f64),
    target: (f64, f64),
    radians: f64,
) -> Result<RotationFrame> {
    let (sin, cos) = radians.sin_cos();
    let (w, h) = (
        f64::from(pixels.width()) * 0.5,
        f64::from(pixels.height()) * 0.5,
    );
    let cx = target.0 + (w - pivot.0) * cos - (h - pivot.1) * sin;
    let cy = target.1 + (w - pivot.0) * sin + (h - pivot.1) * cos;
    let half_w = w * cos.abs() + h * sin.abs();
    let half_h = w * sin.abs() + h * cos.abs();
    let left = (cx - half_w + 1e-7).floor();
    let top = (cy - half_h + 1e-7).floor();
    let width = ((cx + half_w - 1e-7).ceil() - left) as u32;
    let height = ((cy + half_h - 1e-7).ceil() - top) as u32;
    check_size(width, height)?;
    let center = (target.0 - left, target.1 - top);
    Ok(RotationFrame {
        offset: (left as f32, top as f32),
        size: (width, height),
        pivot,
        center,
        radians,
    })
}

fn rotate(
    pixels: &RgbaImage,
    size: (u32, u32),
    pivot: (f64, f64),
    target: (f64, f64),
    radians: f64,
) -> RgbaImage {
    let (w, h) = size;
    let (sin, cos) = radians.sin_cos();
    RgbaImage::from_fn(w, h, |x, y| {
        let dx = f64::from(x) + 0.5 - target.0;
        let dy = f64::from(y) + 0.5 - target.1;
        sample(
            pixels,
            pivot.0 + dx * cos + dy * sin - 0.5,
            pivot.1 - dx * sin + dy * cos - 0.5,
        )
    })
}

fn sample(pixels: &RgbaImage, x: f64, y: f64) -> Rgba<u8> {
    let (w, h) = pixels.dimensions();
    if x <= -1. || y <= -1. || x >= f64::from(w) || y >= f64::from(h) {
        return Rgba([0; 4]);
    }
    let (x0, y0) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
    let mut channels = [0.; 4];
    for (u, ax) in [(x0, 1. - fx), (x0 + 1, fx)] {
        for (v, ay) in [(y0, 1. - fy), (y0 + 1, fy)] {
            if let Some(pixel) = pixels.get_pixel_checked(u as u32, v as u32) {
                let weight = ax * ay * f64::from(pixel[3]);
                for i in 0..3 {
                    channels[i] += f64::from(pixel[i]) * weight;
                }
                channels[3] += weight;
            }
        }
    }
    let alpha = channels[3];
    if alpha > 0. {
        for channel in &mut channels[..3] {
            *channel /= alpha;
        }
    }
    Rgba(channels.map(|v| v.round() as u8))
}

pub fn mask(source: &RgbaImage, mask: &RgbaImage, w: u32, h: u32) -> Result<RgbaImage> {
    check_size(w, h)?;
    let ratio = (source.width() as f64 / w as f64).min(source.height() as f64 / h as f64);
    let sw = (w as f64 * ratio).round().max(1.) as u32;
    let sh = (h as f64 * ratio).round().max(1.) as u32;
    let cropped = imageops::crop_imm(
        source,
        (source.width() - sw) / 2,
        (source.height() - sh) / 2,
        sw,
        sh,
    );
    let mut pixels = imageops::resize(&*cropped, w, h, imageops::FilterType::CatmullRom);
    let resized;
    let mask = if mask.dimensions() == (w, h) {
        mask
    } else {
        resized = imageops::resize(mask, w, h, imageops::FilterType::CatmullRom);
        &resized
    };
    for (pixel, mask) in pixels.pixels_mut().zip(mask.pixels()) {
        pixel[3] = ((u16::from(pixel[3]) * u16::from(mask[3]) + 127) / 255) as u8;
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix() -> RgbaImage {
        RgbaImage::from_fn(6, 4, |x, y| Rgba([x as u8, y as u8, 11, 255]))
    }

    #[test]
    fn masking_uses_a_centered_cover_and_multiplies_alpha() -> Result<()> {
        let mut input = matrix();
        input[(2, 1)][3] = 48;
        let mut alpha = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 192]));
        alpha[(0, 0)][3] = 0;
        let result = mask(&input, &alpha, 4, 4)?;
        assert_eq!(result[(0, 0)][3], 0);
        assert_eq!(result[(1, 1)].0, [2, 1, 11, 36]);
        assert_eq!(result[(3, 3)].0, [4, 3, 11, 192]);
        Ok(())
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
        assert_eq!(sample(&data, -0.5, 0.5).0, [20, 70, 220, 128]);
        let diagonal = transform(data, &Options::from([("imagerotate".into(), "45".into())]))?;
        assert_eq!(diagonal.dimensions(), (4, 4));
        assert_eq!(diagonal[(1, 1)].0, [20, 70, 220, 255]);
        Ok(())
    }
}
