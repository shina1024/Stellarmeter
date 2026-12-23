use super::Row;
use std::ops::Range;

impl Row {
    pub fn start(&self) -> usize {
        self.start
    }

    pub fn end(&self) -> usize {
        self.start + self.pieces.last().map_or(0, |p| p.start + p.line.len())
    }

    pub fn x(&self, index: usize) -> f32 {
        let local = index.saturating_sub(self.start);
        let piece = self
            .pieces
            .iter()
            .find(|p| local <= p.start + p.line.len())
            .or_else(|| self.pieces.last());
        piece.map_or(0., |p| {
            p.left
                + f32::from(
                    p.line
                        .x_for_index(local.saturating_sub(p.start).min(p.line.len())),
                )
        })
    }

    pub fn closest(&self, x: f32) -> usize {
        let piece = self
            .pieces
            .iter()
            .find(|p| x <= p.left + f32::from(p.line.width))
            .or_else(|| self.pieces.last());
        self.start
            + piece.map_or(0, |p| {
                p.start + p.line.closest_index_for_x(gpui::px(x - p.left))
            })
    }

    pub fn selected(&self, range: &Range<usize>) -> Vec<(f32, f32)> {
        let mut spans = Vec::new();
        for piece in &self.pieces {
            for (i, c) in piece.line.text.char_indices() {
                let index = self.start + piece.start + i;
                if index >= range.end || index + c.len_utf8() <= range.start {
                    continue;
                }
                let a = piece.left + f32::from(piece.line.x_for_index(i));
                let b = piece.left + f32::from(piece.line.x_for_index(i + c.len_utf8()));
                spans.push((a.min(b), a.max(b)));
            }
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (left, right) in spans {
            if let Some(last) = merged.last_mut()
                && left <= last.1 + 0.5
            {
                last.1 = last.1.max(right);
            } else {
                merged.push((left, right));
            }
        }
        merged
    }
}
