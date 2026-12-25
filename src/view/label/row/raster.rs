use super::{Align, Piece, Pixels, Point, Row, px};
use crate::{meter::inline::Inline, raster};
use anyhow::{Context, Result};
use gpui::{
    PlatformTextSystem, RenderGlyphParams, Rgba, SUBPIXEL_VARIANTS_X, point, underline_y_offset,
};
use tiny_skia::{ColorU8, Mask, Paint, Pixmap, PixmapPaint, Rect, Transform};

type Gradients = std::collections::HashMap<(usize, usize), Paint<'static>>;

impl Row {
    fn gradients(
        &self,
        origin: Point<Pixels>,
        align: Align,
        width: f32,
        inline: &Inline,
    ) -> Gradients {
        let mut extent = std::collections::HashMap::<_, (f32, f32)>::new();
        for (piece, at) in self.positioned(origin, align, width) {
            let mut i = 0;
            for run in &piece.styles {
                if let Some(key) = inline
                    .at(self.start + piece.start + i)
                    .and_then(|style| style.gradient)
                {
                    let a = f32::from(at.x) + f32::from(piece.line.x_for_index(i)) * piece.stretch;
                    let b = f32::from(at.x)
                        + f32::from(piece.line.x_for_index(i + run.len)) * piece.stretch;
                    let (left, right) = extent.entry(key).or_insert((a, b));
                    *left = left.min(a.min(b));
                    *right = right.max(a.max(b));
                }
                i += run.len;
            }
        }
        let top = f32::from(origin.y);
        let bottom = top + self.height();
        extent
            .into_iter()
            .filter_map(|(key, (left, right))| {
                if left >= right {
                    return None;
                }
                inline
                    .gradient(key.0)?
                    .paint(left, top, right, bottom)
                    .map(|paint| (key, paint))
            })
            .collect()
    }
}

struct Ink<'a> {
    end: usize,
    color: [u8; 4],
    gradient: Option<&'a Paint<'static>>,
    dilation: u8,
    skip: bool,
}

pub(in crate::view::label) struct Canvas<'a> {
    pub fonts: &'a dyn PlatformTextSystem,
    pub target: &'a mut Pixmap,
    pub clip: Option<&'a Mask>,
    pub matrix: Transform,
    pub inline: Option<&'a Inline>,
    pub shadow: Option<usize>,
}

impl Row {
    pub fn rasterize(
        &self,
        origin: Point<Pixels>,
        align: Align,
        width: f32,
        canvas: &mut Canvas,
    ) -> Result<()> {
        let gradients = canvas.inline.map_or_else(Gradients::new, |inline| {
            self.gradients(origin, align, width, inline)
        });
        for (piece, at) in self.positioned(origin, align, width) {
            canvas.draw(piece, at, self.start + piece.start, &gradients)?;
        }
        Ok(())
    }
}

impl Canvas<'_> {
    fn draw(
        &mut self,
        piece: &Piece,
        origin: Point<Pixels>,
        start: usize,
        gradients: &Gradients,
    ) -> Result<()> {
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
            let inline = self.inline.and_then(|s| s.at(start + first));
            let gradient = inline
                .filter(|s| s.color.is_none())
                .and_then(|s| s.gradient)
                .and_then(|key| gradients.get(&key));
            let skip = self
                .shadow
                .is_some_and(|i| inline.is_none_or(|s| !s.shadows.contains(&i)));
            styles.push(Ink {
                end,
                color,
                gradient,
                dilation: self.fonts.glyph_dilation_for_color(style.color),
                skip,
            });
            if skip {
                first = end;
                continue;
            }
            let left = f32::from(line.x_for_index(first)) * piece.stretch;
            let width = (f32::from(line.x_for_index(end)) - f32::from(line.x_for_index(first)))
                * piece.stretch;
            first = end;
            for (thickness, y) in [
                (style.underline.as_ref().map(|s| s.thickness), underline),
                (style.strikethrough.as_ref().map(|s| s.thickness), strike),
            ] {
                if let Some(t) = thickness
                    && let Some(rect) = Rect::from_xywh(
                        f32::from(origin.x) + left,
                        (origin.y + y).into(),
                        width,
                        t.into(),
                    )
                {
                    let mut paint = Paint::default();
                    let [r, g, b, a] = color;
                    paint.set_color_rgba8(r, g, b, a);
                    self.target
                        .fill_rect(rect, gradient.unwrap_or(&paint), self.matrix, self.clip);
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
                let index = styles.partition_point(|ink| ink.end <= glyph.index);
                let Some(ink) = styles.get(index).filter(|ink| !ink.skip) else {
                    continue;
                };
                let variants = f32::from(SUBPIXEL_VARIANTS_X);
                let pen_x = f32::from(origin.x) + f32::from(glyph.position.x) * piece.stretch;
                let left = (pen_x * variants * scale).round() / variants;
                let top = (f32::from(origin.y + baseline + glyph.position.y) * scale).round();
                let params = RenderGlyphParams {
                    font_id: run.font_id,
                    glyph_id: glyph.id,
                    font_size: line.font_size,
                    subpixel_variant: point(((left - left.floor()) * variants) as u8, 0),
                    scale_factor: scale,
                    is_emoji: glyph.is_emoji,
                    subpixel_rendering: false,
                    dilation: ink.dilation,
                };
                self.glyph(&params, left.floor() as i32, top as i32, piece.stretch, ink)?;
            }
        }
        Ok(())
    }

    fn glyph(
        &mut self,
        params: &RenderGlyphParams,
        x: i32,
        y: i32,
        stretch: f32,
        ink: &Ink,
    ) -> Result<()> {
        let bounds = self.fonts.glyph_raster_bounds(params)?;
        if bounds.size.width.0 <= 0 || bounds.size.height.0 <= 0 {
            return Ok(());
        }
        let width = bounds.size.width.0 as f32 * stretch;
        raster::check_size(width.ceil() as u32, bounds.size.height.0 as u32)?;
        let x = x.saturating_add((bounds.origin.x.0 as f32 * stretch).round() as i32);
        let y = y.saturating_add(bounds.origin.y.0);
        let inverse_scale = 1. / params.scale_factor;
        let transform = self
            .matrix
            .pre_scale(inverse_scale, inverse_scale)
            .pre_translate(x as f32, y as f32)
            .pre_scale(stretch, 1.);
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
        let [r, g, b, a] = ink.color;
        if params.is_emoji {
            for (dst, &[blue, green, red, alpha]) in
                pixels.pixels_mut().iter_mut().zip(bytes.as_chunks::<4>().0)
            {
                *dst = ColorU8::from_rgba(red, green, blue, alpha).premultiply();
            }
        } else if let Some(gradient) = ink.gradient {
            let (w, h) = (pixels.width(), pixels.height());
            let size = tiny_skia::IntSize::from_wh(w, h).context("invalid glyph dimensions")?;
            let mask = Mask::from_vec(bytes, size).context("invalid glyph mask")?;
            let mut paint = gradient.clone();
            let scale = params.scale_factor;
            paint.shader.transform(
                Transform::from_scale(scale / stretch, scale)
                    .post_translate(-(x as f32) / stretch, -(y as f32)),
            );
            pixels.fill_rect(
                size.to_int_rect(0, 0).to_rect(),
                &paint,
                Transform::identity(),
                Some(&mask),
            );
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
