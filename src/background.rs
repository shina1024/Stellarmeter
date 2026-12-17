use crate::skin::Skin;
use anyhow::{Result, ensure};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::Arc;

pub fn load(skin: &Skin) -> Result<Option<Arc<RenderImage>>> {
    let Some(path) = &skin.background else {
        return Ok(None);
    };
    let mut pixels = image::open(path)?.into_rgba8();
    if let Some([left, top, right, bottom]) = skin.margins {
        let (w, h) = pixels.dimensions();
        ensure!(
            left.saturating_add(right) < w && top.saturating_add(bottom) < h,
            "invalid background margins"
        );
        let (width, height) = (skin.width.ceil() as u32, skin.height.ceil() as u32);
        if (w, h) != (width, height) {
            pixels = RgbaImage::from_fn(width, height, |x, y| {
                *pixels.get_pixel(
                    source(x, width, w, left, right),
                    source(y, height, h, top, bottom),
                )
            });
        }
    }
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(Some(Arc::new(RenderImage::new([Frame::new(pixels)]))))
}

fn source(index: u32, target: u32, original: u32, start: u32, end: u32) -> u32 {
    if target <= start.saturating_add(end) {
        return index.min(original - 1);
    }
    if index < start {
        index
    } else if index >= target - end {
        original - (target - index)
    } else {
        start + (index - start) * (original - start - end) / (target - start - end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stretch_preserves_top_and_bottom_borders() {
        assert_eq!(source(33, 108, 68, 34, 14), 33);
        assert_eq!(source(64, 108, 68, 34, 14), 44);
        assert_eq!(source(94, 108, 68, 34, 14), 54);
        assert_eq!(source(107, 108, 68, 34, 14), 67);
    }
}
