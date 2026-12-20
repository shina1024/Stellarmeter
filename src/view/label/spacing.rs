use gpui::{LineLayout, ShapedGlyphs, ShapedLine, px};

pub(super) fn apply(line: ShapedLine, tracking: f32, justify: Option<f32>) -> ShapedLine {
    if (tracking == 0. && justify.is_none()) || line.text.is_empty() {
        return line;
    }
    let mut clusters = 0;
    let mut spaces = 0;
    let mut previous = None;
    for glyph in line.runs.iter().flat_map(|run| &run.glyphs) {
        if previous != Some(glyph.index) {
            clusters += 1;
            spaces += usize::from(line.text.as_bytes().get(glyph.index) == Some(&b' '));
            previous = Some(glyph.index);
        }
    }
    let width = f32::from(line.width()) + clusters as f32 * tracking;
    let extra = match justify {
        Some(limit) if spaces > 0 => (limit - width).max(0.) / spaces as f32,
        _ => 0.,
    };
    let mut runs = line.runs.clone();
    let mut step = 0;
    let mut gaps = 0;
    let mut offset = 0.;
    previous = None;
    for run in &mut runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            if previous != Some(glyph.index) {
                offset = (step as f32 + 0.5) * tracking + gaps as f32 * extra;
                step += 1;
                gaps += usize::from(line.text.as_bytes().get(glyph.index) == Some(&b' '));
                previous = Some(glyph.index);
            }
            glyph.position.x += px(offset);
        }
        run.glyphs = ShapedGlyphs::from_vec(glyphs);
    }
    let mut line = line;
    *line = std::sync::Arc::new(LineLayout {
        font_size: line.font_size,
        width: px(width + spaces as f32 * extra),
        ascent: line.ascent,
        descent: line.descent,
        len: line.len(),
        runs,
    });
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{FontId, GlyphId, ShapedGlyph, ShapedRun, point};

    fn line() -> ShapedLine {
        let mut line = ShapedLine::default();
        line.text = "e\u{301} あ".into();
        let glyphs = [(0, 0.), (0, 4.), (3, 10.), (4, 15.)]
            .into_iter()
            .map(|(index, x)| ShapedGlyph {
                id: GlyphId(0),
                position: point(px(x), px(0.)),
                index,
                is_emoji: false,
            })
            .collect();
        *line = std::sync::Arc::new(LineLayout {
            width: px(25.),
            len: line.text.len(),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            ..Default::default()
        });
        line
    }

    fn offsets(line: &ShapedLine) -> Vec<f32> {
        line.runs[0]
            .glyphs
            .iter()
            .map(|g| g.position.x.into())
            .collect()
    }

    #[test]
    fn padding_is_per_cluster_and_preserves_cached_glyphs() {
        let cached = line();
        let spaced = apply(cached.clone(), 2., None);
        assert_eq!(offsets(&spaced), [1., 5., 13., 20.]);
        assert_eq!(spaced.width(), px(31.));
        assert_eq!(offsets(&cached), [0., 4., 10., 15.]);
        assert_eq!(cached.width(), px(25.));
    }

    #[test]
    fn justification_distributes_room_after_tracking_without_shrinking() {
        let expanded = apply(line(), 2., Some(36.));
        assert_eq!(offsets(&expanded), [1., 5., 13., 25.]);
        assert_eq!(expanded.width(), px(36.));
        assert_eq!(apply(line(), 2., Some(20.)).width(), px(31.));
        assert_eq!(offsets(&apply(line(), 0., None)), [0., 4., 10., 15.]);
    }
}
