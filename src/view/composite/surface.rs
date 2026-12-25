use crate::{
    layer::Layer,
    meter::{Fill, Fit, Kind},
    raster,
};
use anyhow::{Context, Result};
use gpui::{PlatformTextSystem, RenderImage, Window};
use tiny_skia::{
    Color, FilterQuality, GradientStop, LinearGradient, Mask, Paint, PathBuilder, Pixmap,
    PixmapPaint, Point, Rect, SpreadMode, Transform,
};

pub(in crate::view) fn surface(w: f32, h: f32) -> Result<Pixmap> {
    let (w, h) = (w.ceil() as u32, h.ceil() as u32);
    raster::check_size(w, h)?;
    Pixmap::new(w, h).context("invalid meter surface size")
}

pub(in crate::view) fn rectangle(
    target: &mut Pixmap,
    rect: [f32; 4],
    fill: Fill,
    matrix: Transform,
) {
    if (fill.start | fill.end) & 255 == 0 {
        return;
    }
    let [x, y, w, h] = rect;
    let Some(rect) = Rect::from_xywh(x, y, w, h) else {
        return;
    };
    let color = |c: u32| {
        let [r, g, b, a] = c.to_be_bytes();
        Color::from_rgba8(r, g, b, a)
    };
    let mut paint = Paint::default();
    paint.set_color(color(fill.start));
    if fill.start != fill.end {
        let (sin, cos) = fill.angle.to_radians().sin_cos();
        let length = (w * cos.abs() + h * sin.abs()) / 2.;
        let (x, y) = (x + w / 2., y + h / 2.);
        if let Some(shader) = LinearGradient::new(
            Point::from_xy(x - length * cos, y - length * sin),
            Point::from_xy(x + length * cos, y + length * sin),
            vec![
                GradientStop::new(0., color(fill.start)),
                GradientStop::new(1., color(fill.end)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            paint.shader = shader;
        }
    }
    target.fill_rect(rect, &paint, matrix, None);
}

pub(in crate::view) fn image_pixels(image: &RenderImage) -> Result<Pixmap> {
    let size = image.size(0);
    let mut pixels = surface(size.width.0 as f32, size.height.0 as f32)?;
    let bytes = image.as_bytes(0).context("missing meter image")?;
    for (src, dst) in bytes.as_chunks::<4>().0.iter().zip(pixels.pixels_mut()) {
        let [b, g, r, a] = *src;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Ok(pixels)
}

pub(in crate::view) fn clip(target: &Pixmap, bounds: [f32; 4], matrix: Transform) -> Option<Mask> {
    let [x, y, w, h] = bounds;
    if matrix.is_identity()
        && x <= 0.
        && y <= 0.
        && x + w >= target.width() as f32
        && y + h >= target.height() as f32
    {
        return None;
    }
    let mut mask = Mask::new(target.width(), target.height())?;
    if let Some(rect) = Rect::from_xywh(x, y, w, h) {
        mask.fill_path(
            &PathBuilder::from_rect(rect),
            tiny_skia::FillRule::Winding,
            matrix.has_skew(),
            matrix,
        );
    }
    Some(mask)
}

pub(in crate::view) fn image(
    target: &mut Pixmap,
    image: &RenderImage,
    rect: [f32; 4],
    fit: Option<&Fit>,
    matrix: Transform,
) -> Result<()> {
    let [x, y, w, h] = rect;
    let pixels = image_pixels(image)?;
    let (iw, ih) = (pixels.width() as f32, pixels.height() as f32);
    let (sx, sy) = (w / iw, h / ih);
    let (sx, sy) = match fit {
        None => (1., 1.),
        Some(Fit::Fill) => (sx, sy),
        Some(Fit::Contain) => {
            let s = sx.min(sy);
            (s, s)
        }
        Some(Fit::Cover) => {
            let s = sx.max(sy);
            (s, s)
        }
    };
    let (x, y) = if fit.is_some() {
        (x + (w - iw * sx) * 0.5, y + (h - ih * sy) * 0.5)
    } else {
        (x, y)
    };
    let mask = if matches!(fit, Some(Fit::Cover)) {
        clip(target, rect, matrix)
    } else {
        None
    };
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..PixmapPaint::default()
    };
    target.draw_pixmap(
        0,
        0,
        pixels.as_ref(),
        &paint,
        Transform::from_row(sx, 0., 0., sy, x, y).post_concat(matrix),
        mask.as_ref(),
    );
    Ok(())
}

pub(in crate::view) struct Painter<'a> {
    pub window: &'a Window,
    pub fields: &'a crate::textedit::Fields,
    pub fonts: &'a dyn PlatformTextSystem,
    pub accurate: bool,
}

impl Painter<'_> {
    pub fn draw(
        &self,
        target: &mut Pixmap,
        layer: &Layer,
        origin: (f32, f32),
        zoom: f32,
    ) -> Result<()> {
        if layer.hidden {
            return Ok(());
        }
        let m = &layer.meter;
        let matrix = m
            .matrix
            .post_translate(-origin.0, -origin.1)
            .post_scale(zoom, zoom);
        if matrix.invert().is_none() {
            return Ok(());
        }
        let (x, y) = (m.x, m.y);
        rectangle(target, [x, y, m.w, m.h], m.fill, matrix);
        let (x, y) = (x + m.padding[0], y + m.padding[1]);
        let (w, h) = m.content_size();
        let rect = [x, y, w, h];
        let at = matrix.pre_translate(x, y);
        match &m.kind {
            Kind::Solid => {}
            Kind::Shape(drawing) => drawing.paint_into(target, at),
            Kind::Roundline(line) => line.drawing.paint_into(target, at),
            Kind::Graph(graph) => {
                let at = if graph.fixed_stroke() {
                    Transform::from_translate(-origin.0, -origin.1).post_scale(zoom, zoom)
                } else {
                    at
                };
                graph.drawing.paint_into(target, at);
            }
            Kind::Bar(bar) => {
                if bar.has_image() {
                    bar.paint_image(target, at, layer.fraction);
                } else {
                    rectangle(
                        target,
                        bar.area(w, h, layer.fraction),
                        Fill::solid(bar.color),
                        at,
                    );
                }
            }
            Kind::Button(button) => image(target, button.image(), rect, Some(&Fit::Fill), matrix)?,
            Kind::Image(pic) => {
                if let Some(frame) = &pic.image {
                    image(target, frame, rect, Some(&pic.fit), matrix)?;
                }
            }
            Kind::Svg(svg) => {
                if let Some(frame) = &svg.image {
                    image(target, frame, rect, Some(&Fit::Fill), matrix)?;
                }
            }
            Kind::Rotator(r) => {
                if let Some(frame) = &r.image {
                    image(
                        target,
                        frame,
                        [x + r.offset.0, y + r.offset.1, w, h],
                        None,
                        matrix,
                    )?;
                }
            }
            Kind::Bitmap(b) => {
                if let Some(frame) = &b.image {
                    image(target, frame, [x + b.offset, y, w, h], None, matrix)?;
                }
            }
            Kind::String(label) if m.edit.is_some() => {
                if let Some(layout) = self.fields.layouts.get(&layer.section.name)
                    && let Some(field) = &m.edit
                {
                    layout.rasterize(
                        self,
                        target,
                        m.display_label(label),
                        field,
                        m.content_matrix()
                            .post_translate(-origin.0, -origin.1)
                            .post_scale(zoom, zoom),
                    )?;
                }
            }
            Kind::String(label) => super::super::label::rasterize(
                self,
                target,
                m.display_label(label),
                &layer.text,
                rect,
                m.content_matrix()
                    .post_translate(-origin.0, -origin.1)
                    .post_scale(zoom, zoom),
            )?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    #[test]
    fn image_cover_is_limited_to_the_child_rect_and_keeps_bgra_order() -> Result<()> {
        let source = raster::render(RgbaImage::from_pixel(8, 2, Rgba([227, 86, 53, 255])));
        let mut target = surface(10., 8.)?;
        image(
            &mut target,
            &source,
            [2., 2., 5., 4.],
            Some(&Fit::Cover),
            Transform::identity(),
        )?;
        let rgba = crate::vector::into_rgba(target)?;
        assert_eq!(rgba[(1, 3)][3], 0);
        assert_eq!(rgba[(7, 3)][3], 0);
        assert_eq!(rgba[(4, 3)].0, [227, 86, 53, 255]);
        Ok(())
    }

    #[test]
    fn centered_image_preserves_aspect_ratio_and_source_transparency() -> Result<()> {
        let source = raster::render(RgbaImage::from_pixel(8, 2, Rgba([255, 0, 0, 128])));
        let mut target = surface(8., 8.)?;
        image(
            &mut target,
            &source,
            [0., 0., 8., 8.],
            Some(&Fit::Contain),
            Transform::identity(),
        )?;
        let rgba = crate::vector::into_rgba(target)?;
        assert_eq!(rgba[(4, 2)][3], 0);
        assert_eq!(rgba[(4, 4)].0, [255, 0, 0, 128]);
        assert_eq!(rgba[(4, 5)][3], 0);
        Ok(())
    }
}
