mod color;
mod geometry;
pub(crate) mod system_image;
pub use stellarmeter_render::{RotationFrame, mask, rotation_frame};
pub use stellarmeter_render::{check_size, pixmap, stretch, tile, unpremultiply};

use crate::ini::Options;
use anyhow::{Context, Result};
use gpui::RenderImage;
use image::{DynamicImage, Frame, ImageDecoder, ImageReader, RgbaImage};
use std::{path::Path, sync::Arc};
use stellarmeter_render::MAX_SIDE;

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
    let pixels = geometry::crop(pixels, opts)?;
    geometry::transform(pixels, opts)
}

pub fn render(mut pixels: RgbaImage) -> Arc<RenderImage> {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}
