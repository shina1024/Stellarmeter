mod spacing;
mod wrapping;
use crate::meter::{Align, Label, TextEffect, Vertical};
use gpui::{prelude::*, *};
use wrapping::Line;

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

fn shape(
    window: &Window,
    label: &Label,
    raw: &str,
    color: u32,
    tracking: f32,
    justify: Option<f32>,
) -> ShapedLine {
    let run = TextRun {
        font: label_font(label),
        len: raw.len(),
        color: rgba(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let line = window
        .text_system()
        .shape_line(raw.to_owned().into(), px(label.size), &[run], None);
    spacing::apply(line, tracking, justify)
}

fn lines(
    window: &Window,
    label: &Label,
    text: &str,
    width: Option<f32>,
    rows: usize,
    tracking: f32,
) -> Vec<Line> {
    let shape = |raw: &str| shape(window, label, raw, label.color, tracking, None);
    let mut out = Vec::new();
    let mut ellipsis = None;
    for raw in text.split('\n') {
        if out.len() >= rows {
            break;
        }
        let line = shape(raw);
        let advance = f32::from(line.width());
        if let Some(limit) = width
            && advance > limit
        {
            let mut positions: Vec<_> = line
                .runs
                .iter()
                .flat_map(|run| run.glyphs.iter())
                .map(|g| (g.index, f32::from(g.position.x) - tracking / 2.))
                .collect();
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
            let dots = *ellipsis.get_or_insert_with(|| f32::from(shape("…").width()));
            wrapping::paragraph(raw, limit, rows, dots, x, &mut out);
        } else {
            out.push(Line {
                text: raw.to_owned(),
                width: advance,
                justify: false,
            });
        }
    }
    out
}

pub(super) fn measure(
    window: &Window,
    label: &Label,
    text: &str,
    wrap: Option<f32>,
    accurate: bool,
) -> (f32, f32) {
    let layout = lines(
        window,
        label,
        text,
        wrap,
        usize::MAX,
        label.inset(accurate) / 12.,
    );
    let width = layout.iter().map(|line| line.width).fold(0., f32::max);
    let mut height = line_height(window, label) * layout.len().max(1) as f32;
    if !accurate {
        height += label.size / 8.;
    }
    if wrap.is_some() && layout.len() > 1 {
        height += 1.;
    }
    (width, height)
}

pub(super) fn draw(
    mut layer: Div,
    window: &Window,
    label: &Label,
    text: &str,
    (w, h): (f32, f32),
    accurate: bool,
) -> Div {
    let inset = label.inset(accurate);
    let width = (w - 2. * inset).max(0.);
    let line_height = line_height(window, label);
    let rows = if label.wrap {
        ((h + 0.5) / line_height).floor().max(1.) as usize
    } else {
        usize::MAX
    };
    let tracking = inset / 12.;
    let layout = lines(
        window,
        label,
        text,
        label.wrap.then_some(width),
        rows,
        tracking,
    );
    let align = match label.align {
        Align::Left => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::Right => TextAlign::Right,
    };
    let remaining = h - line_height * layout.len() as f32 - label.size / 8.;
    let top = match label.vertical {
        Vertical::Top => 0.,
        Vertical::Center => (remaining / 2.).round(),
        Vertical::Bottom => remaining.floor(),
    };
    let paint = |x: f32, y: f32, color: u32| {
        let lines: Vec<_> = layout
            .iter()
            .map(|line| {
                let justify = (line.justify && label.justify).then_some(width);
                shape(window, label, &line.text, color, tracking, justify)
            })
            .collect();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                for (i, line) in lines.iter().enumerate() {
                    let origin =
                        bounds.origin + point(px(x + inset), px(top + y + i as f32 * line_height));
                    if let Err(error) =
                        line.paint(origin, px(line_height), align, Some(px(width)), window, cx)
                    {
                        eprintln!("String: {error:#}");
                    }
                }
            },
        )
        .absolute()
        .size_full()
    };
    match label.effect {
        TextEffect::None => (),
        TextEffect::Shadow(color) => layer = layer.child(paint(1., 1., color)),
        TextEffect::Border(color) => {
            for (x, y) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
                layer = layer.child(paint(x, y, color));
            }
        }
    }
    layer.child(paint(0., 0., label.color))
}
