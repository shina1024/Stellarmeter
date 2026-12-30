mod caret;
mod raster;
use super::{label_font, spacing};
use crate::meter::{
    Align, Label,
    inline::{Slant, Style, stretch_scale},
};
use gpui::{
    App, FontFeatures, FontStyle, FontWeight, Pixels, Point, ShapedLine, StrikethroughStyle,
    TextAlign, TextRun, UnderlineStyle, Window, point, px, rgba,
};
pub(super) use raster::Canvas;

pub(super) struct Layout<'a> {
    pub window: &'a Window,
    pub label: &'a Label,
    pub tracking: f32,
    pub effect: Option<u32>,
    pub raster: bool,
}

struct Piece {
    start: usize,
    left: f32,
    leading: f32,
    ascent: f32,
    height: f32,
    line: ShapedLine,
    styles: Vec<TextRun>,
    stretch: f32,
}

#[derive(Default)]
pub(super) struct Row {
    start: usize,
    pieces: Vec<Piece>,
    pub width: f32,
    ascent: f32,
    descent: f32,
}

impl Layout<'_> {
    pub fn shape(&self, text: &str, start: usize, elided: bool) -> Row {
        let mut row = Row {
            start,
            ..Row::default()
        };
        let spans = &self.label.inline.spans;
        let fallback = Style::default();
        let mut runs = Vec::new();
        let mut size = self.label.size;
        let mut spacing = [self.tracking / 2., self.tracking / 2., 0.];
        let mut stretch = 1.;
        let mut begin = 0;
        let mut cursor = 0;
        let end = start
            + if elided {
                text.len() - '…'.len_utf8()
            } else {
                text.len()
            };
        let mut i = spans.partition_point(|s| s.range.end <= start);
        while cursor < text.len() {
            let span = spans.get(i);
            let style = span.map_or(&fallback, |s| &s.style);
            let stop = match span {
                Some(s) if s.range.end < end => s.range.end - start,
                _ => text.len(),
            };
            let next_size = style.size.unwrap_or(self.label.size);
            let next_spacing = [
                style.spacing[0].unwrap_or(self.tracking / 2.),
                style.spacing[1].unwrap_or(self.tracking / 2.),
                style.spacing[2].unwrap_or_default(),
            ];
            let next_stretch = style.stretch.map_or(1., stretch_scale);
            if cursor > begin
                && (next_size != size || spacing != next_spacing || next_stretch != stretch)
            {
                row.append(self, &text[begin..cursor], size, spacing, stretch, &runs);
                runs.clear();
                begin = cursor;
            }
            size = next_size;
            spacing = next_spacing;
            stretch = next_stretch;
            runs.push(self.run(style, stop - cursor, size));
            cursor = stop;
            i += 1;
        }
        if runs.is_empty() {
            runs.push(self.run(&fallback, 0, size));
        }
        row.append(self, &text[begin..], size, spacing, stretch, &runs);
        row
    }

    fn run(&self, style: &Style, len: usize, size: f32) -> TextRun {
        let mut font = label_font(self.label);
        if let Some(face) = &style.face {
            font.family = face.clone().into();
        }
        if let Some(weight) = style.weight {
            font.weight = FontWeight(weight.into());
        }
        if let Some(slant) = style.slant {
            font.style = match slant {
                Slant::Italic => FontStyle::Italic,
                Slant::Oblique => FontStyle::Oblique,
            };
        }
        if !style.features.is_empty() {
            let features = style
                .features
                .iter()
                .filter_map(|(tag, parameter)| {
                    let bytes = crate::meter::inline::feature_tag_bytes(tag);
                    let tag = std::str::from_utf8(&bytes).ok()?.to_owned();
                    bytes
                        .iter()
                        .all(|byte| byte.is_ascii_graphic())
                        .then_some((tag, *parameter))
                })
                .collect::<Vec<_>>();
            if !features.is_empty() {
                font.features = FontFeatures(features.into());
            }
        }
        let thickness = px((size / 16.).max(1.));
        TextRun {
            font,
            len,
            color: rgba(self.effect.or(style.color).unwrap_or(self.label.color)).into(),
            background_color: None,
            underline: style.underline.then_some(UnderlineStyle {
                thickness,
                ..Default::default()
            }),
            strikethrough: style.strike.then_some(StrikethroughStyle {
                thickness,
                ..Default::default()
            }),
        }
    }
}

impl Row {
    fn append(
        &mut self,
        layout: &Layout,
        text: &str,
        size: f32,
        spacing: [f32; 3],
        stretch: f32,
        runs: &[TextRun],
    ) {
        let system = layout.window.text_system();
        let size = px(size);
        let mut ascent = 0_f32;
        let mut descent = 0_f32;
        for run in runs {
            let face = system.resolve_font(&run.font);
            ascent = ascent.max(system.ascent(face, size).into());
            descent = descent.max(-f32::from(system.descent(face, size)));
        }
        self.ascent = self.ascent.max(ascent);
        self.descent = self.descent.max(descent);
        if text.is_empty() {
            return;
        }
        let line = system.shape_line(text.to_owned().into(), size, runs, None);
        let line = spacing::apply(line, spacing, 0.);
        let start = self
            .pieces
            .last()
            .map_or(0, |last| last.start + last.line.len());
        let left = self.width;
        self.width += f32::from(line.width()) * stretch;
        self.pieces.push(Piece {
            left,
            start,
            ascent,
            height: ascent + descent,
            line,
            leading: spacing[0],
            stretch,
            styles: if layout.raster {
                runs.to_vec()
            } else {
                Vec::new()
            },
        });
    }

    pub fn justify(&mut self, width: f32) {
        if width <= self.width {
            return;
        }
        let spaces: usize = self
            .pieces
            .iter()
            .map(|p| p.line.text.matches(' ').count())
            .sum();
        if spaces == 0 {
            return;
        }
        let extra = (width - self.width) / spaces as f32;
        self.width = 0.;
        for piece in &mut self.pieces {
            piece.left = self.width;
            piece.line = spacing::apply(std::mem::take(&mut piece.line), [0.; 3], extra);
            self.width += f32::from(piece.line.width()) * piece.stretch;
        }
    }

    pub fn height(&self) -> f32 {
        (self.ascent + self.descent).max(1.)
    }

    pub fn positions(&self) -> Vec<(usize, f32)> {
        self.pieces
            .iter()
            .flat_map(|piece| {
                piece
                    .line
                    .runs
                    .iter()
                    .flat_map(|run| &run.glyphs)
                    .map(move |g| {
                        (
                            piece.start + g.index,
                            piece.left + (f32::from(g.position.x) - piece.leading) * piece.stretch,
                        )
                    })
            })
            .collect()
    }

    fn positioned(
        &self,
        origin: Point<Pixels>,
        align: Align,
        width: f32,
    ) -> impl Iterator<Item = (&Piece, Point<Pixels>)> {
        let offset = match align {
            Align::Left => 0.,
            Align::Center => (width - self.width) / 2.,
            Align::Right => width - self.width,
        };
        self.pieces.iter().map(move |piece| {
            (
                piece,
                origin + point(px(offset + piece.left), px(self.ascent - piece.ascent)),
            )
        })
    }

    pub fn paint(
        &self,
        origin: Point<Pixels>,
        align: Align,
        width: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        for (piece, at) in self.positioned(origin, align, width) {
            if let Err(error) =
                piece
                    .line
                    .paint(at, px(piece.height), TextAlign::Left, None, window, cx)
            {
                eprintln!("String: {error:#}");
            }
        }
    }
}
