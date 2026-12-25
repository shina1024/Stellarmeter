use super::{Brush, Drawing, Mesh};
use crate::raster;
use anyhow::{Context, Result};
use gpui::RenderImage;
use image::RgbaImage;
use std::sync::Arc;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

pub struct Texture {
    pub image: Arc<RenderImage>,
    pub x: f32,
    pub y: f32,
}

impl Mesh {
    pub(super) fn path(&self) -> Option<tiny_skia::Path> {
        let mut path = PathBuilder::new();
        for triangle in self.geometry.indices.as_chunks::<3>().0 {
            let [a, mut b, mut c] = triangle.map(|i| self.geometry.vertices[i as usize]);
            if (b - a).cross(c - a) < 0. {
                std::mem::swap(&mut b, &mut c);
            }
            path.move_to(a.x, a.y);
            path.line_to(b.x, b.y);
            path.line_to(c.x, c.y);
            path.close();
        }
        path.finish()
    }

    fn paint(&self, pixels: &mut Pixmap, transform: Transform, anti_alias: bool) {
        let Some(path) = self.path() else {
            return;
        };
        let mut solid = Paint {
            anti_alias,
            ..Paint::default()
        };
        let gradient;
        let paint = match &self.brush {
            Brush::Color(fill) => {
                let [r, g, b, a] = fill.start.to_be_bytes();
                solid.set_color_rgba8(r, g, b, a);
                &solid
            }
            Brush::Gradient(paint) => {
                let mut copy = (**paint).clone();
                copy.anti_alias = anti_alias;
                gradient = copy;
                &gradient
            }
            Brush::Image(image) => {
                solid.shader = tiny_skia::Pattern::new(
                    image.as_ref().as_ref(),
                    tiny_skia::SpreadMode::Pad,
                    tiny_skia::FilterQuality::Nearest,
                    1.,
                    Transform::identity(),
                );
                &solid
            }
        };
        pixels.fill_path(&path, paint, FillRule::Winding, transform, None);
    }
}

pub fn into_rgba(pixels: Pixmap) -> Result<RgbaImage> {
    let (w, h) = (pixels.width(), pixels.height());
    let mut image = RgbaImage::from_raw(w, h, pixels.take()).context("invalid vector surface")?;
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if (1..255).contains(&alpha) {
            for channel in &mut pixel.0[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Ok(image)
}

impl Drawing {
    pub fn paint_into(&self, pixels: &mut Pixmap, transform: Transform) {
        for mesh in &self.meshes {
            mesh.paint(pixels, transform, self.anti_alias);
        }
    }

    pub fn rasterize(&self) -> Result<(RgbaImage, f32, f32)> {
        let (x, y) = self
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.geometry.vertices)
            .fold((0.0_f32, 0.0_f32), |(x, y), p| {
                (x.min(p.x.floor()), y.min(p.y.floor()))
            });
        let w = (self.width - x).max(1.) as u32;
        let h = (self.height - y).max(1.) as u32;
        raster::check_size(w, h)?;
        let mut pixels = Pixmap::new(w, h).context("invalid vector dimensions")?;
        self.paint_into(&mut pixels, Transform::from_translate(-x, -y));
        Ok((into_rgba(pixels)?, x, y))
    }

    pub fn cache_texture(&mut self) -> Result<()> {
        if !self.anti_alias
            || self
                .meshes
                .iter()
                .any(|mesh| !matches!(mesh.brush, Brush::Color(_)))
        {
            let (pixels, x, y) = self.rasterize()?;
            self.texture = Some(Texture {
                image: raster::render(pixels),
                x,
                y,
            });
        }
        Ok(())
    }
}
