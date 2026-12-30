mod paint;
use super::{Pass, Row, row::Layout};
use crate::meter::{Align, Label, Vertical, textedit::Field};
use crate::view::direct2d::text::EditLayout;
use gpui::{Bounds, Pixels, Point, Window, point, px, size};
use std::ops::Range;

pub(crate) struct TextLayout {
    native: Option<EditLayout>,
    pub rect: Bounds<Pixels>,
    pub outer: [f32; 4],
    pub revision: u64,
    pub caret: Bounds<Pixels>,
    pass: Pass,
    effects: Vec<Pass>,
    align: Align,
    selection: Vec<Bounds<Pixels>>,
    marked: Vec<Bounds<Pixels>>,
    pub focused: bool,
    pub caret_on: bool,
}

fn aligned(row: &Row, align: Align, width: f32) -> f32 {
    match align {
        Align::Left => 0.,
        Align::Center => (width - row.width) / 2.,
        Align::Right => width - row.width,
    }
}

impl TextLayout {
    pub fn new(
        window: &Window,
        label: &Label,
        text: &str,
        field: &mut Field,
        rect: Bounds<Pixels>,
    ) -> Self {
        let w = f32::from(rect.size.width);
        let h = f32::from(rect.size.height);
        let scroll = field.state.take_scroll();
        let input = if field.state.buffer.text.is_empty() {
            ""
        } else {
            text
        };
        let native = EditLayout::new(label, input, field, w, h, &scroll).ok();
        let label = field.placeholder().unwrap_or(label);
        let make = |effect| {
            Layout {
                window,
                label,
                tracking: 0.,
                effect,
                raster: true,
            }
            .lines(text, label.wrap.then_some(w), usize::MAX)
        };
        let rows = make(None);
        let effects = match label.effect {
            crate::meter::TextEffect::None => Vec::new(),
            crate::meter::TextEffect::Shadow(color) => vec![(1., 1., color)],
            crate::meter::TextEffect::Border(color) => vec![
                (1., 0., color),
                (-1., 0., color),
                (0., 1., color),
                (0., -1., color),
            ],
        }
        .into_iter()
        .map(|(x, y, color)| Pass {
            origin: point(px(x), px(y)),
            width: w,
            rows: make(Some(color)),
        })
        .collect();
        let height = rows.iter().map(Row::height).sum::<f32>();
        let remaining = h - height - label.size / 8.;
        let top = match label.vertical {
            Vertical::Top => 0.,
            Vertical::Center => (remaining / 2.).round().max(0.),
            Vertical::Bottom => remaining.floor().max(0.),
        };
        let align = label.align;
        let mut output = Self {
            native,
            rect,
            outer: [0.; 4],
            revision: 0,
            caret: Bounds::default(),
            effects,
            align,
            selection: Vec::new(),
            marked: Vec::new(),
            focused: false,
            caret_on: false,
            pass: Pass {
                origin: point(px(0.), px(top)),
                width: w,
                rows,
            },
        };
        let caret_index = field.display_index(field.state.buffer.caret);
        let caret_row = output.row_at(caret_index);
        let rows = &output.pass.rows;
        let [dx, dy] = output
            .native
            .as_ref()
            .map(|layout| layout.offset)
            .unwrap_or_else(|| {
                let state = &field.state;
                let mut x = state.scroll_x;
                let mut y = state.scroll_y;
                for &lines in &scroll {
                    y = (y + rows[0].height() * lines as f32).clamp(0., (height - h).max(0.));
                }
                if state.reveal {
                    let row = &rows[caret_row];
                    let caret = row.x(caret_index) + aligned(row, align, w);
                    let top = rows[..caret_row].iter().map(Row::height).sum::<f32>();
                    x = x.min(caret).max(caret + 1. - w);
                    y = y.min(top).max(top + row.height() - h);
                }
                [x.max(0.), y.min(height - h).max(0.)]
            });
        field.state.scroll_x = dx;
        field.state.scroll_y = dy;
        field.state.reveal = false;
        output.pass.origin += point(px(-dx), px(-dy));
        for effect in &mut output.effects {
            effect.origin += output.pass.origin;
        }
        output.caret = output.bounds(caret_index..caret_index);
        let selected = field.state.buffer.selection();
        if !selected.is_empty() {
            output.selection = output
                .highlight(field.display_index(selected.start)..field.display_index(selected.end));
        }
        if let Some(marked) = &field.state.buffer.marked {
            output.marked = output
                .highlight(field.display_index(marked.start)..field.display_index(marked.end));
        }
        output
    }

    fn row_at(&self, index: usize) -> usize {
        self.pass
            .rows
            .partition_point(|row| row.start() <= index)
            .saturating_sub(1)
    }

    pub fn line_range(&self, field: &Field) -> Range<usize> {
        if let Some(layout) = &self.native
            && let Ok(range) = layout.line_range(field)
        {
            return range;
        }
        let index = field.display_index(field.state.buffer.caret);
        field.buffer_index(self.row_edge(index, false))
            ..field.buffer_index(self.row_edge(index, true))
    }

    pub fn row_edge(&self, index: usize, end: bool) -> usize {
        let row = &self.pass.rows[self.row_at(index)];
        if end { row.end() } else { row.start() }
    }

    pub fn adjacent(&self, field: &Field, left: bool) -> Option<usize> {
        self.native.as_ref()?.adjacent(field, left).ok()
    }

    pub fn vertical(&self, field: &Field, down: bool) -> (usize, bool) {
        if let Some(layout) = &self.native
            && let Ok(hit) = layout.vertical(field, down)
        {
            return hit;
        }
        let index = field.display_index(field.state.buffer.caret);
        let current = self.row_at(index);
        let target = current
            .saturating_add_signed(if down { 1 } else { -1 })
            .min(self.pass.rows.len() - 1);
        let row = &self.pass.rows[current];
        let next = &self.pass.rows[target];
        let x = row.x(index) + aligned(row, self.align, self.pass.width)
            - aligned(next, self.align, self.pass.width);
        (field.buffer_index(next.closest(x)), false)
    }

    pub fn hit(&self, point: Point<Pixels>, field: &Field) -> (usize, bool) {
        let local = point - self.rect.origin;
        if let Some(layout) = &self.native
            && let Ok(hit) = layout.hit(field, local.x.into(), local.y.into())
        {
            return hit;
        }
        (field.buffer_index(self.fallback_hit(point)), false)
    }

    fn fallback_hit(&self, point: Point<Pixels>) -> usize {
        let at = point - self.rect.origin - self.pass.origin;
        let mut top = 0.;
        for row in &self.pass.rows {
            top += row.height();
            if f32::from(at.y) < top {
                return row.closest(f32::from(at.x) - aligned(row, self.align, self.pass.width));
            }
        }
        self.pass.rows.last().map_or(0, Row::end)
    }

    pub fn input_bounds(&self, field: &Field, span: Range<usize>) -> Bounds<Pixels> {
        if let Some(native) = &self.native
            && let Ok([x, y, w, h]) = native.bounds(field, span.clone())
        {
            return Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        }
        self.bounds(field.display_index(span.start)..field.display_index(span.end))
    }

    fn bounds(&self, range: Range<usize>) -> Bounds<Pixels> {
        let i = self.row_at(range.start);
        let row = &self.pass.rows[i];
        let top = self.pass.rows[..i].iter().map(Row::height).sum::<f32>();
        let x = row.x(range.start);
        let end = row.x(range.end.min(row.end()));
        Bounds::new(
            self.pass.origin
                + point(
                    px(aligned(row, self.align, self.pass.width) + x.min(end)),
                    px(top),
                ),
            size(px((end - x).abs().max(1.)), px(row.height())),
        )
    }

    fn highlight(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut output = Vec::new();
        let mut y = 0.;
        for row in &self.pass.rows {
            let left = aligned(row, self.align, self.pass.width);
            for (a, b) in row.selected(&range) {
                output.push(Bounds::new(
                    self.pass.origin + point(px(left + a), px(y)),
                    size(px(b - a), px(row.height())),
                ));
            }
            y += row.height();
        }
        output
    }
}
