use gpui::{LineLayout, ShapedGlyphs, ShapedLine, px};

pub(super) fn apply(
    line: ShapedLine,
    [leading, trailing, minimum]: [f32; 3],
    space: f32,
) -> ShapedLine {
    if [leading, trailing, minimum, space] == [0.; 4] || line.text.is_empty() {
        return line;
    }
    let mut clusters = line
        .runs
        .iter()
        .flat_map(|run| &run.glyphs)
        .map(|g| (g.index, f32::from(g.position.x)))
        .collect::<Vec<_>>();
    clusters.dedup_by_key(|g| g.0);
    clusters.push((usize::MAX, f32::from(line.width())));
    let mut runs = line.runs.clone();
    let mut cluster = 0;
    let mut offset = 0.;
    let mut adjustment = 0.;
    for run in &mut runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            if clusters[cluster].0 == glyph.index {
                let advance = clusters[cluster + 1].1 - clusters[cluster].1;
                let padding = (minimum - advance).max(0.);
                offset = adjustment + leading + padding / 2.;
                adjustment += leading + trailing + padding;
                if line.text.as_bytes().get(glyph.index) == Some(&b' ') {
                    adjustment += space;
                }
                cluster += 1;
            }
            glyph.position.x += px(offset);
        }
        run.glyphs = ShapedGlyphs::from_vec(glyphs);
    }
    let mut line = line;
    *line = std::sync::Arc::new(LineLayout {
        font_size: line.font_size,
        width: line.width() + px(adjustment),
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
        let spaced = apply(cached.clone(), [1., 1., 0.], 0.);
        assert_eq!(offsets(&spaced), [1., 5., 13., 20.]);
        assert_eq!(spaced.width(), px(31.));
        assert_eq!(offsets(&cached), [0., 4., 10., 15.]);
        assert_eq!(cached.width(), px(25.));
    }

    #[test]
    fn leading_and_trailing_spacing_extend_the_minimum_advance() {
        let spaced = apply(line(), [1., 2., 12.], 0.);
        assert_eq!(offsets(&spaced), [2., 6., 19.5, 32.]);
        assert_eq!(spaced.width(), px(45.));
    }

    #[test]
    fn justification_distributes_room_after_tracking_without_shrinking() {
        let expanded = apply(line(), [1., 1., 0.], 5.);
        assert_eq!(offsets(&expanded), [1., 5., 13., 25.]);
        assert_eq!(expanded.width(), px(36.));
        assert_eq!(apply(line(), [1., 1., 0.], 0.).width(), px(31.));
        assert_eq!(offsets(&apply(line(), [0.; 3], 0.)), [0., 4., 10., 15.]);
    }
}
