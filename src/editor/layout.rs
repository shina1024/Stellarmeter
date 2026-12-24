use gpui::{Pixels, Point, WrappedLine, point, px};
use std::ops::Range;

pub(super) struct MultiLayout {
    pub lines: Vec<WrappedLine>,
    pub line_ys: Vec<Pixels>,
    pub line_height: Pixels,
    pub content_height: Pixels,
    text_len: usize,
    line_starts: Vec<usize>,
}

pub(super) struct Segment {
    pub left: Pixels,
    pub right: Pixels,
    pub y: Pixels,
}

struct VisualLine<'a> {
    line: &'a WrappedLine,
    line_start: usize,
    start: usize,
    end: usize,
    x_start: Pixels,
    x_end: Pixels,
    y: Pixels,
}

fn align_offset(width: Pixels, right: Pixels, alignment: f32) -> Pixels {
    if width < right {
        (right - width) * alignment
    } else {
        px(0.)
    }
}

impl MultiLayout {
    pub fn new(lines: Vec<WrappedLine>, font_size: Pixels) -> Self {
        let line_height = lines.first().map_or(font_size, |line| {
            let height = line.ascent() + line.descent();
            if height > px(0.) { height } else { font_size }
        });
        let mut line_starts = Vec::with_capacity(lines.len());
        let mut line_ys = Vec::with_capacity(lines.len());
        let mut offset = 0usize;
        let mut visual = 0usize;
        for line in &lines {
            line_starts.push(offset);
            line_ys.push(line_height * visual);
            offset += line.text.len() + 1;
            visual += line.wrap_boundaries().len() + 1;
        }
        let text_len = if lines.is_empty() {
            0
        } else {
            offset.saturating_sub(1)
        };
        Self {
            lines,
            line_ys,
            line_height,
            content_height: line_height * visual,
            text_len,
            line_starts,
        }
    }

    fn visual_lines(&self) -> Vec<VisualLine<'_>> {
        let mut result = Vec::new();
        let mut visual = 0usize;
        for (line_index, line) in self.lines.iter().enumerate() {
            let line_start = self.line_starts[line_index];
            let mut boundaries = vec![0usize];
            for boundary in line.wrap_boundaries() {
                let run = &line.runs()[boundary.run_ix];
                boundaries.push(run.glyphs[boundary.glyph_ix].index);
            }
            boundaries.push(line.text.len());
            for pair in boundaries.windows(2) {
                let start = pair[0];
                let end = pair[1];
                let x_start = line.unwrapped_layout.x_for_index(start);
                let x_end = line.unwrapped_layout.x_for_index(end);
                result.push(VisualLine {
                    line,
                    line_start,
                    start,
                    end,
                    x_start,
                    x_end,
                    y: self.line_height * visual,
                });
                visual += 1;
            }
        }
        result
    }

    fn choose_line(visual: &[VisualLine<'_>], index: usize, line_hint: Option<usize>) -> usize {
        if let Some((hint, line)) =
            line_hint.and_then(|hint| visual.get(hint).map(|line| (hint, line)))
            && index >= line.line_start + line.start
            && index <= line.line_start + line.end
        {
            return hint;
        }
        visual
            .iter()
            .position(|line| index <= line.line_start + line.end)
            .unwrap_or(visual.len().saturating_sub(1))
    }

    pub fn position_for_index(
        &self,
        index: usize,
        line_hint: Option<usize>,
        right: Pixels,
        alignment: f32,
    ) -> Point<Pixels> {
        let visual = self.visual_lines();
        if visual.is_empty() {
            return point(px(0.), px(0.));
        }
        let index = index.min(self.text_len);
        let chosen = &visual[Self::choose_line(&visual, index, line_hint)];
        let local = index.saturating_sub(chosen.line_start).min(chosen.end);
        let x = chosen.line.unwrapped_layout.x_for_index(local) - chosen.x_start
            + align_offset(chosen.x_end - chosen.x_start, right, alignment);
        point(x, chosen.y)
    }

    pub fn hit_position(
        &self,
        point: Point<Pixels>,
        right: Pixels,
        alignment: f32,
    ) -> (usize, usize) {
        let visual = self.visual_lines();
        if visual.is_empty() {
            return (0, 0);
        };
        let line = visual
            .iter()
            .position(|line| point.y < line.y + self.line_height)
            .unwrap_or(visual.len() - 1);
        let chosen = &visual[line];
        let width = chosen.x_end - chosen.x_start;
        let offset = align_offset(width, right, alignment);
        let x = point.x - offset + chosen.x_start;
        let local = if x <= chosen.x_start {
            chosen.start
        } else if x >= chosen.x_end {
            chosen.end
        } else {
            chosen
                .line
                .unwrapped_layout
                .closest_index_for_x(x)
                .clamp(chosen.start, chosen.end)
        };
        (chosen.line_start + local, line)
    }

    pub fn line_edges(&self, index: usize, line_hint: Option<usize>) -> (usize, usize, usize) {
        let visual = self.visual_lines();
        if visual.is_empty() {
            return (0, 0, 0);
        }
        let index = index.min(self.text_len);
        let line = Self::choose_line(&visual, index, line_hint);
        let chosen = &visual[line];
        (
            chosen.line_start + chosen.start,
            chosen.line_start + chosen.end,
            line,
        )
    }

    pub fn segments(&self, range: Range<usize>, right: Pixels, alignment: f32) -> Vec<Segment> {
        if range.start >= range.end {
            return Vec::new();
        }
        let mut result = Vec::new();
        for line in self.visual_lines() {
            let global_start = line.line_start + line.start;
            let global_end = line.line_start + line.end;
            let start = range.start.max(global_start);
            let end = range.end.min(global_end);
            if start >= end {
                continue;
            }
            let width = line.x_end - line.x_start;
            let offset = align_offset(width, right, alignment);
            let x1 = line
                .line
                .unwrapped_layout
                .x_for_index(start - line.line_start)
                - line.x_start
                + offset;
            let x2 = line
                .line
                .unwrapped_layout
                .x_for_index(end - line.line_start)
                - line.x_start
                + offset;
            result.push(Segment {
                left: x1.min(x2),
                right: x1.max(x2),
                y: line.y,
            });
        }
        result
    }
}
