use unicode_linebreak::linebreaks;
use unicode_segmentation::UnicodeSegmentation;

pub(super) struct Line {
    pub text: String,
    pub start: usize,
    pub elided: bool,
    pub justify: bool,
}

pub(super) fn paragraph(
    raw: &str,
    limit: f32,
    rows: usize,
    ellipsis: Option<f32>,
    x: impl Fn(usize) -> f32,
    out: &mut Vec<Line>,
) {
    let mut breaks = linebreaks(raw).map(|(i, _)| i).peekable();
    let mut start = 0;
    while start < raw.len() && out.len() < rows {
        let left = x(start);
        let mut end = start;
        let mut next = start;
        if rows == 1 {
            end = raw.len();
            next = end;
        } else {
            while let Some(&at) = breaks.peek() {
                let visible = raw[..at].trim_end_matches([' ', '\t']).len().max(start);
                if next > start && x(visible) - left > limit {
                    break;
                }
                breaks.next();
                end = visible;
                next = at;
            }
        }
        if next <= start {
            break;
        }
        let width = x(end) - left;
        let text = &raw[start..end];
        if ellipsis.is_none() {
            let mut begin = start;
            for (at, cluster) in raw[start..next].grapheme_indices(true) {
                let at = start + at;
                if at > begin && x(at + cluster.len()) - x(begin) > limit {
                    out.push(Line {
                        text: raw[begin..at].to_owned(),
                        start: begin,
                        elided: false,
                        justify: false,
                    });
                    begin = at;
                }
            }
            out.push(Line {
                text: raw[begin..next].to_owned(),
                start: begin,
                elided: false,
                justify: next < raw.len(),
            });
        } else if width > limit || (next < raw.len() && out.len() + 1 == rows) {
            let cut = text
                .grapheme_indices(true)
                .map(|(i, s)| i + s.len())
                .take_while(|&i| x(start + i) - left + ellipsis.unwrap_or_default() <= limit)
                .last()
                .unwrap_or(0);
            let prefix = text[..cut].trim_end_matches([' ', '\t']);
            out.push(Line {
                text: format!("{prefix}…"),
                start,
                elided: true,
                justify: false,
            });
        } else {
            out.push(Line {
                text: text.to_owned(),
                start,
                elided: false,
                justify: next < raw.len(),
            });
        }
        start = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(text: &str, width: usize, count: usize) -> Vec<Line> {
        let mut lines = Vec::new();
        paragraph(
            text,
            width as f32,
            count,
            Some(1.),
            |i| text[..i].graphemes(true).count() as f32,
            &mut lines,
        );
        lines
    }

    #[test]
    fn editing_keeps_every_cluster_of_long_words_and_trailing_spaces() {
        let raw = "aか\u{3099}𠮷xyz  end ";
        let mut lines = Vec::new();
        paragraph(
            raw,
            3.,
            usize::MAX,
            None,
            |i| raw[..i].graphemes(true).count() as f32,
            &mut lines,
        );
        assert_eq!(lines[0].text, "aか\u{3099}𠮷");
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<String>(),
            raw
        );
        for line in lines {
            assert!(raw[line.start..].starts_with(&line.text));
        }
    }

    #[test]
    fn line_break_excludes_trailing_spaces_and_leaves_final_line_unjustified() {
        let lines = wrap("one two three four", 7, 5);
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["one two", "three", "four"]
        );
        assert!(lines[0].justify);
        assert!(!lines[2].justify);
    }

    #[test]
    fn ellipsis_clips_a_single_long_word_and_the_last_visible_line() {
        let lines = wrap("unbreakable and more", 5, 2);
        assert_eq!(lines[0].text, "unbr…");
        assert_eq!(lines[1].text, "and…");
        assert!(!lines[1].justify);
        assert_eq!(wrap("e\u{301}clair", 2, 1)[0].text, "e\u{301}…");
        assert_eq!(wrap("日本語の文字列", 3, 2)[1].text, "の文…");
    }
}
