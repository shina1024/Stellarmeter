mod color;
mod geometry;
pub(crate) mod system_image;
pub use geometry::{mask, rotated};

use crate::ini::Options;
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage, imageops};
use std::{path::Path, sync::Arc};

const MAX_SIDE: u32 = 16384;
const MAX_PIXELS: u64 = 32 * 1024 * 1024;

pub fn check_size(w: u32, h: u32) -> Result<()> {
    ensure!(
        (1..=MAX_SIDE).contains(&w)
            && (1..=MAX_SIDE).contains(&h)
            && u64::from(w) * u64::from(h) <= MAX_PIXELS,
        "invalid image size {w} x {h}"
    );
    Ok(())
}

pub fn decode(path: &Path, orient: bool) -> Result<RgbaImage> {
    if let Some(spec) = path.to_str().and_then(system_image::spec) {
        return system_image::load(spec);
    }
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    check_size(w, h)?;
    let orientation = orient.then(|| decoder.orientation()).transpose()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Ok(image.into_rgba8())
}

pub fn load(path: &Path, opts: &Options) -> Result<RgbaImage> {
    let orient = crate::section::enabled(opts, "useexiforientation");
    let pixels = decode(path, orient).with_context(|| path.display().to_string())?;
    process(pixels, opts)
}

pub(crate) fn process(pixels: RgbaImage, opts: &Options) -> Result<RgbaImage> {
    let mut pixels = geometry::crop(pixels, opts)?;
    color::adjust(&mut pixels, opts)?;
    geometry::transform(pixels, opts)
}

pub fn pixmap(pixels: RgbaImage) -> Result<tiny_skia::Pixmap> {
    let (w, h) = pixels.dimensions();
    check_size(w, h)?;
    let mut map = tiny_skia::Pixmap::new(w, h).context("invalid image dimensions")?;
    for (dst, src) in map.pixels_mut().iter_mut().zip(pixels.pixels()) {
        let [r, g, b, a] = src.0;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Ok(map)
}

pub(crate) fn unpremultiply(image: &mut RgbaImage) {
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

pub fn render(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

pub fn tile(pixels: RgbaImage, w: u32, h: u32) -> Result<RgbaImage> {
    check_size(w, h)?;
    Ok(RgbaImage::from_fn(w, h, |x, y| {
        *pixels.get_pixel(x % pixels.width(), y % pixels.height())
    }))
}

pub fn stretch(pixels: RgbaImage, w: u32, h: u32, margins: [u32; 4]) -> Result<RgbaImage> {
    check_size(w, h)?;
    let [left, top, right, bottom] = margins;
    let (sw, sh) = pixels.dimensions();
    ensure!(
        left.saturating_add(right) < sw && top.saturating_add(bottom) < sh,
        "invalid image margins"
    );
    if (w, h) == (sw, sh) {
        return Ok(pixels);
    }
    let mut output = RgbaImage::new(w, h);
    for (sx, width, dx, dw) in spans(sw, w, left, right) {
        for (sy, height, dy, dh) in spans(sh, h, top, bottom) {
            if dw == 0 || dh == 0 {
                continue;
            }
            let part = imageops::crop_imm(&pixels, sx, sy, width, height);
            if (dw, dh) == (width, height) {
                imageops::replace(&mut output, &*part, dx.into(), dy.into());
            } else {
                let scaled = imageops::resize(&*part, dw, dh, imageops::FilterType::CatmullRom);
                imageops::replace(&mut output, &scaled, dx.into(), dy.into());
            }
        }
    }
    Ok(output)
}

fn spans(original: u32, target: u32, start: u32, end: u32) -> [(u32, u32, u32, u32); 3] {
    let first = start.min(target);
    let last = end.min(target - first);
    [
        (0, first, 0, first),
        (start, original - start - end, first, target - first - last),
        (original - last, last, target - last, last),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn stretch_preserves_top_and_bottom_borders() {
        assert_eq!(
            spans(68, 108, 34, 14),
            [(0, 34, 0, 34), (34, 20, 34, 60), (54, 14, 94, 14)]
        );
        assert_eq!(spans(68, 8, 10, 6)[0], (0, 8, 0, 8));
    }

    #[test]
    fn repeat_and_margins_do_not_scale_the_corners() -> Result<()> {
        let data = RgbaImage::from_fn(3, 3, |x, y| Rgba([x as u8, y as u8, 21, 255]));
        let repeated = tile(data.clone(), 5, 7)?;
        assert_eq!(repeated[(4, 6)], data[(1, 0)]);
        let expanded = stretch(data.clone(), 5, 7, [1; 4])?;
        assert_eq!(expanded[(4, 6)], data[(2, 2)]);
        assert_eq!(expanded[(3, 5)], data[(1, 1)]);
        assert!(stretch(data.clone(), 5, 7, [2; 4]).is_err());
        assert!(tile(data, u32::MAX, 1024).is_err());
        Ok(())
    }
}
