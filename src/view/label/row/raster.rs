use super::{Align, Piece, Pixels, Point, Row, px};
use crate::raster;
use anyhow::{Context, Result};
use gpui::{
    PlatformTextSystem, RenderGlyphParams, Rgba, SUBPIXEL_VARIANTS_X, point, underline_y_offset,
};
use tiny_skia::{ColorU8, Mask, Paint, Pixmap, PixmapPaint, Rect, Transform};

pub(in crate::view::label) struct Canvas<'a> {
    pub fonts: &'a dyn PlatformTextSystem,
    pub target: &'a mut Pixmap,
    pub clip: Option<&'a Mask>,
    pub matrix: Transform,
}

impl Row {
    pub fn rasterize(
        &self,
        origin: Point<Pixels>,
        align: Align,
        width: f32,
        canvas: &mut Canvas,
    ) -> Result<()> {
        for (piece, at) in self.positioned(origin, align, width) {
            canvas.draw(piece, at)?;
        }
        Ok(())
    }
}

impl Canvas<'_> {
    fn draw(&mut self, piece: &Piece, origin: Point<Pixels>) -> Result<()> {
        let line = &piece.line;
        let height = px(piece.height);
        let baseline = (height - line.ascent - line.descent) / 2. + line.ascent;
        let underline = underline_y_offset(height, line.ascent, line.descent);
        let strike = (line.ascent * 0.5 + baseline) * 0.5;
        let mut first = 0;
        let mut styles = Vec::new();
        for style in &piece.styles {
            let color = u32::from(Rgba::from(style.color)).to_be_bytes();
            let end = first + style.len;
            styles.push((end, color, self.fonts.glyph_dilation_for_color(style.color)));
            let left = line.x_for_index(first);
            let width = line.x_for_index(end) - left;
            first = end;
            for (thickness, y) in [
                (style.underline.as_ref().map(|s| s.thickness), underline),
                (style.strikethrough.as_ref().map(|s| s.thickness), strike),
            ] {
                if let Some(t) = thickness
                    && let Some(rect) = Rect::from_xywh(
                        (origin.x + left).into(),
                        (origin.y + y).into(),
                        width.into(),
                        t.into(),
                    )
                {
                    let mut paint = Paint::default();
                    let [r, g, b, a] = color;
                    paint.set_color_rgba8(r, g, b, a);
                    self.target.fill_rect(rect, &paint, self.matrix, self.clip);
                }
            }
        }
        let (sx, sy) = self.matrix.get_scale();
        let scale = if self.matrix.has_skew() || sx > 1. || sy > 1. {
            sx.max(sy).clamp(1., 4.)
        } else {
            1.
        };
        for run in &line.runs {
            for glyph in run.glyphs.iter() {
                let index = styles.partition_point(|(stop, _, _)| *stop <= glyph.index);
                let Some(&(_, color, dilation)) = styles.get(index) else {
                    continue;
                };
                let variants = f32::from(SUBPIXEL_VARIANTS_X);
                let left =
                    (f32::from(origin.x + glyph.position.x) * variants * scale).round() / variants;
                let top = (f32::from(origin.y + baseline + glyph.position.y) * scale).round();
                let params = RenderGlyphParams {
                    font_id: run.font_id,
                    glyph_id: glyph.id,
                    font_size: line.font_size,
                    subpixel_variant: point(((left - left.floor()) * variants) as u8, 0),
                    scale_factor: scale,
                    is_emoji: glyph.is_emoji,
                    subpixel_rendering: false,
                    dilation,
                };
                self.glyph(&params, left.floor() as i32, top as i32, color)?;
            }
        }
        Ok(())
    }

    fn glyph(&mut self, params: &RenderGlyphParams, x: i32, y: i32, color: [u8; 4]) -> Result<()> {
        let bounds = self.fonts.glyph_raster_bounds(params)?;
        if bounds.size.width.0 <= 0 || bounds.size.height.0 <= 0 {
            return Ok(());
        }
        raster::check_size(bounds.size.width.into(), bounds.size.height.into())?;
        let x = x.saturating_add(bounds.origin.x.0);
        let y = y.saturating_add(bounds.origin.y.0);
        let inverse_scale = 1. / params.scale_factor;
        let transform = self
            .matrix
            .pre_scale(inverse_scale, inverse_scale)
            .pre_translate(x as f32, y as f32);
        let rect = Rect::from_xywh(
            0.,
            0.,
            bounds.size.width.0 as f32,
            bounds.size.height.0 as f32,
        )
        .and_then(|r| r.transform(transform));
        if rect.is_none_or(|r| {
            r.left() >= self.target.width() as f32
                || r.top() >= self.target.height() as f32
                || r.right() <= 0.
                || r.bottom() <= 0.
        }) {
            return Ok(());
        }
        let (size, bytes) = self.fonts.rasterize_glyph(params, bounds)?;
        let mut pixels =
            Pixmap::new(size.width.into(), size.height.into()).context("invalid glyph surface")?;
        let [r, g, b, a] = color;
        if params.is_emoji {
            for (dst, &[blue, green, red, alpha]) in
                pixels.pixels_mut().iter_mut().zip(bytes.as_chunks::<4>().0)
            {
                *dst = ColorU8::from_rgba(red, green, blue, alpha).premultiply();
            }
        } else {
            for (dst, alpha) in pixels.pixels_mut().iter_mut().zip(bytes) {
                let alpha = ((u16::from(alpha) * u16::from(a) + 127) / 255) as u8;
                *dst = ColorU8::from_rgba(r, g, b, alpha).premultiply();
            }
        }
        self.target.draw_pixmap(
            0,
            0,
            pixels.as_ref(),
            &PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            },
            transform,
            self.clip,
        );
        Ok(())
    }
}
