pub(crate) mod edit;
mod row;
mod shadow;
mod spacing;
mod wrapping;
use crate::meter::{Label, TextEffect, Vertical};
use gpui::{prelude::*, *};
use row::{Layout, Row};

fn label_font(label: &Label) -> Font {
    let mut face = font(label.face.clone());
    face.weight = FontWeight(label.weight.into());
    if label.italic {
        face.style = FontStyle::Italic;
    }
    face
}

fn line_height(window: &Window, label: &Label) -> f32 {
    let system = window.text_system();
    let face = system.resolve_font(&label_font(label));
    let size = px(label.size);
    f32::from(system.ascent(face, size) - system.descent(face, size)).max(1.)
}

impl Layout<'_> {
    fn lines(&self, text: &str, width: Option<f32>, rows: usize) -> Vec<Row> {
        let mut out = Vec::new();
        let mut start = 0;
        for raw in text.split('\n') {
            if out.len() >= rows {
                break;
            }
            let line = self.shape(raw, start, false);
            let advance = line.width;
            if let Some(limit) = width
                && advance > limit
            {
                let mut positions = line.positions();
                if !positions.is_sorted_by_key(|p| p.0) {
                    let mut right = advance;
                    for (_, x) in positions.iter_mut().rev() {
                        let left = *x;
                        *x = right - left;
                        right = left;
                    }
                    positions.sort_by_key(|p| p.0);
                    let mut offset = 0.;
                    for (_, x) in &mut positions {
                        let delta = *x;
                        *x = offset;
                        offset += delta;
                    }
                }
                let x = |i| {
                    positions
                        .get(positions.partition_point(|p| p.0 < i))
                        .map_or(advance, |p| p.1)
                };
                let dots = if self.label.editable {
                    None
                } else {
                    Some(self.shape("…", start, true).width)
                };
                let mut wrapped = Vec::new();
                wrapping::paragraph(raw, limit, rows - out.len(), dots, x, &mut wrapped);
                for part in wrapped {
                    let mut row = self.shape(&part.text, start + part.start, part.elided);
                    if part.justify && self.label.justify {
                        row.justify(limit);
                    }
                    out.push(row);
                }
            } else {
                out.push(line);
            }
            start += raw.len() + 1;
        }
        out
    }
}

pub(super) fn measure(
    window: &Window,
    label: &Label,
    text: &str,
    wrap: Option<f32>,
    accurate: bool,
) -> (f32, f32) {
    let layout = Layout {
        window,
        label,
        tracking: label.inset(accurate) / 12.,
        effect: None,
        raster: false,
    };
    let lines = layout.lines(text, wrap, usize::MAX);
    let width = lines.iter().map(|line| line.width).fold(0., f32::max);
    let mut height = lines.iter().map(Row::height).sum::<f32>();
    if !accurate {
        height += label.size / 8.;
    }
    if wrap.is_some() && lines.len() > 1 {
        height += 1.;
    }
    (width, height)
}

struct Pass {
    origin: Point<Pixels>,
    width: f32,
    rows: Vec<Row>,
}

impl Pass {
    fn rasterize(
        &self,
        canvas: &mut row::Canvas,
        align: crate::meter::Align,
        at: Point<Pixels>,
    ) -> anyhow::Result<()> {
        let mut origin = at + self.origin;
        for line in &self.rows {
            line.rasterize(origin, align, self.width, canvas)?;
            origin.y += px(line.height());
        }
        Ok(())
    }
}

fn passes(
    window: &Window,
    label: &Label,
    text: &str,
    (w, h): (f32, f32),
    accurate: bool,
    raster: bool,
) -> Vec<Pass> {
    let inset = label.inset(accurate);
    let width = (w - 2. * inset).max(0.);
    let rows = if label.wrap {
        ((h + 0.5) / line_height(window, label)).floor().max(1.) as usize
    } else {
        usize::MAX
    };
    let paint = |x: f32, y: f32, effect: Option<u32>| {
        let layout = Layout {
            window,
            label,
            tracking: inset / 12.,
            effect,
            raster,
        };
        let lines = layout.lines(text, label.wrap.then_some(width), rows);
        let remaining = h - lines.iter().map(Row::height).sum::<f32>() - label.size / 8.;
        let top = match label.vertical {
            Vertical::Top => 0.,
            Vertical::Center => (remaining / 2.).round(),
            Vertical::Bottom => remaining.floor(),
        };
        Pass {
            origin: point(px(x + inset), px(top + y)),
            width,
            rows: lines,
        }
    };
    let mut passes = Vec::new();
    match label.effect {
        TextEffect::None => (),
        TextEffect::Shadow(color) => passes.push(paint(1., 1., Some(color))),
        TextEffect::Border(color) => {
            for (x, y) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
                passes.push(paint(x, y, Some(color)));
            }
        }
    }
    passes.push(paint(0., 0., None));
    passes
}

pub(super) fn draw(
    mut layer: Div,
    window: &Window,
    label: &Label,
    text: &str,
    size: (f32, f32),
    accurate: bool,
) -> Div {
    let align = label.align;
    for pass in passes(window, label, text, size, accurate, false) {
        layer = layer.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let mut origin = bounds.origin + pass.origin;
                    for line in &pass.rows {
                        line.paint(origin, align, pass.width, window, cx);
                        origin.y += px(line.height());
                    }
                },
            )
            .absolute()
            .size_full(),
        );
    }
    layer
}

pub(super) fn rasterize(
    painter: &super::composite::surface::Painter,
    target: &mut tiny_skia::Pixmap,
    label: &Label,
    text: &str,
    bounds: [f32; 4],
    matrix: tiny_skia::Transform,
) -> anyhow::Result<()> {
    let (width, height) = (target.width(), target.height());
    if matrix.has_skew() && width <= 8192 && height <= 8192 && width * height <= 1_048_576 {
        let mut large =
            super::composite::surface::surface((width * 2) as f32, (height * 2) as f32)?;
        draw_text(
            painter,
            &mut large,
            label,
            text,
            bounds,
            matrix.post_scale(2., 2.),
        )?;
        let paint = tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..Default::default()
        };
        target.draw_pixmap(
            0,
            0,
            large.as_ref(),
            &paint,
            tiny_skia::Transform::from_scale(0.5, 0.5),
            None,
        );
        return Ok(());
    }
    draw_text(painter, target, label, text, bounds, matrix)
}

fn draw_text(
    painter: &super::composite::surface::Painter,
    target: &mut tiny_skia::Pixmap,
    label: &Label,
    text: &str,
    bounds: [f32; 4],
    matrix: tiny_skia::Transform,
) -> anyhow::Result<()> {
    let [x, y, w, h] = bounds;
    let clip = if label.wrap {
        super::composite::surface::clip(target, bounds, matrix)
    } else {
        None
    };
    let mut canvas = row::Canvas {
        fonts: painter.fonts,
        target,
        clip: clip.as_ref(),
        matrix,
        inline: None,
        shadow: None,
    };
    let passes = passes(painter.window, label, text, (w, h), painter.accurate, true);
    let at = point(px(x), px(y));
    if let Some((text, effects)) = passes.split_last() {
        shadow::draw(&mut canvas, label, text, at)?;
        for effect in effects {
            effect.rasterize(&mut canvas, label.align, at)?;
        }
        canvas.inline = Some(&label.inline);
        text.rasterize(&mut canvas, label.align, at)?;
    }
    Ok(())
}
