use super::check_size;
use anyhow::Result;
use image::{Rgba, RgbaImage, imageops};

pub fn rotate_image(pixels: RgbaImage, degrees: f64) -> Result<RgbaImage> {
    check_size(pixels.width(), pixels.height())?;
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
    check_size(source.width(), source.height())?;
    check_size(mask.width(), mask.height())?;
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

    #[test]
    fn masking_uses_a_centered_cover_and_multiplies_alpha() -> Result<()> {
        let mut input = RgbaImage::from_fn(6, 4, |x, y| Rgba([x as u8, y as u8, 11, 255]));
        input[(2, 1)][3] = 48;
        let mut alpha = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 192]));
        alpha[(0, 0)][3] = 0;
        let result = mask(&input, &alpha, 4, 4)?;
        assert_eq!(result[(0, 0)][3], 0);
        assert_eq!(result[(1, 1)].0, [2, 1, 11, 36]);
        assert_eq!(result[(3, 3)].0, [4, 3, 11, 192]);
        assert!(mask(&RgbaImage::new(0, 1), &alpha, 4, 4).is_err());
        Ok(())
    }

    #[test]
    fn rotation_places_the_pivot_and_preserves_straight_alpha() -> Result<()> {
        let data = RgbaImage::from_pixel(2, 4, Rgba([20, 70, 220, 255]));
        assert_eq!(sample(&data, -0.5, 0.5).0, [20, 70, 220, 128]);
        let frame = rotation_frame(&data, (0., 0.), (3., 6.), std::f64::consts::FRAC_PI_2)?;
        assert_eq!(frame.offset, (-1., 6.));
        assert_eq!(frame.size, (4, 2));
        assert_eq!(frame.render(&data), rotate_image(data, 90.)?);
        Ok(())
    }
}
