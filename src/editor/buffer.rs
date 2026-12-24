use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default, Clone)]
pub struct Buffer {
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
    pub marked: Option<Range<usize>>,
    pub limit: usize,
    pub numeric: bool,
    pub multiline: bool,
    pub newline_units: usize,
}

fn byte_at(text: &str, units: usize) -> usize {
    let mut count = 0;
    for (offset, c) in text.char_indices() {
        count += c.len_utf16();
        if count > units {
            return offset;
        }
    }
    text.len()
}

impl Buffer {
    fn units(&self, c: char) -> usize {
        if c == '\n' {
            self.newline_units.max(1)
        } else {
            1
        }
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn utf16(&self, range: Range<usize>) -> Range<usize> {
        let offset = |i| self.text[..i].encode_utf16().count();
        offset(range.start)..offset(range.end)
    }

    pub fn bytes(&self, range: Range<usize>) -> Range<usize> {
        byte_at(&self.text, range.start)..byte_at(&self.text, range.end.max(range.start))
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, input: &str) {
        let range = range
            .map(|r| self.bytes(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let mut content: String = input
            .chars()
            .filter(|c| !c.is_control() || self.multiline && *c == '\n')
            .collect();
        if self.limit > 0 {
            let existing = self.text[..range.start]
                .chars()
                .map(|c| self.units(c))
                .sum::<usize>()
                + self.text[range.end..]
                    .chars()
                    .map(|c| self.units(c))
                    .sum::<usize>();
            let available = self.limit.saturating_sub(existing);
            let mut used = 0;
            let mut end = content.len();
            for (index, c) in content.char_indices() {
                let units = self.units(c);
                if used + units > available {
                    end = index;
                    break;
                }
                used += units;
            }
            if end < content.len() {
                content.truncate(end);
            }
        }
        if self.numeric {
            let mut next = self.text.clone();
            next.replace_range(range.clone(), &content);
            let unsigned = next.strip_prefix('-').unwrap_or(&next);
            if unsigned.matches('.').count() > 1
                || !unsigned.chars().all(|c| c == '.' || c.is_ascii_digit())
            {
                return;
            }
        }
        self.caret = range.start + content.len();
        self.anchor = self.caret;
        self.marked = None;
        self.text.replace_range(range, &content);
    }

    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        input: &str,
        selected: Option<Range<usize>>,
    ) {
        let start = range
            .clone()
            .map(|r| self.bytes(r).start)
            .or_else(|| self.marked.as_ref().map(|r| r.start))
            .unwrap_or_else(|| self.selection().start);
        self.replace(range, input);
        if self.caret <= start {
            return;
        }
        let span = start..self.caret;
        if let Some(range) = selected {
            let text = &self.text[span.clone()];
            self.anchor = start + byte_at(text, range.start);
            self.caret = start + byte_at(text, range.end);
        }
        self.marked = Some(span);
    }

    pub fn move_caret(&mut self, index: usize, extend: bool) {
        self.caret = self.text.floor_char_boundary(index.min(self.text.len()));
        if !extend {
            self.anchor = self.caret;
        }
        self.marked = None;
    }

    pub fn navigate(&mut self, left: bool, extend: bool) {
        let range = self.selection();
        let index = if !extend && !range.is_empty() {
            if left { range.start } else { range.end }
        } else if left {
            self.text[..self.caret]
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(index, _)| index)
        } else {
            self.caret
                + self.text[self.caret..]
                    .graphemes(true)
                    .next()
                    .map_or(0, str::len)
        };
        self.move_caret(index, extend);
    }

    pub fn delete(&mut self, backward: bool) {
        if self.selection().is_empty() {
            self.navigate(backward, true);
        }
        self.replace(None, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_replaces_composition_after_surrogate_pair() {
        let mut buf = Buffer::default();
        buf.replace(None, "A𠮷");
        buf.compose(None, "にほん", Some(1..2));
        assert_eq!(buf.utf16(buf.selection()), 4..5);
        buf.compose(None, "日本", None);
        buf.replace(None, "日本語");
        assert_eq!(buf.text, "A𠮷日本語");
        assert_eq!(buf.utf16(buf.selection()), 6..6);
        buf.replace(Some(1..3), "B");
        assert_eq!(buf.text, "AB日本語");
    }

    #[test]
    fn deletion_treats_combining_marks_as_one_cluster() {
        let mut buf = Buffer::default();
        buf.replace(None, "aか\u{3099}");
        buf.delete(true);
        assert_eq!(buf.text, "a");
        buf.move_caret(0, false);
        buf.delete(false);
        assert_eq!(buf.text, "");
    }

    #[test]
    fn limit_counts_characters_and_numeric_mode_rejects_bad_edits() {
        let mut buf = Buffer {
            limit: 2,
            ..Default::default()
        };
        buf.replace(None, "日本語");
        assert_eq!(buf.text, "日本");
        buf = Buffer {
            numeric: true,
            ..Default::default()
        };
        buf.replace(None, "-2.5");
        buf.replace(None, ".");
        assert_eq!(buf.text, "-2.5");
    }

    #[test]
    fn newline_units_count_crlf_for_input_text() {
        let mut buf = Buffer {
            multiline: true,
            newline_units: 2,
            limit: 5,
            ..Default::default()
        };
        buf.replace(None, "ab\r\ncd");
        assert_eq!(buf.text, "ab\nc");
    }
}
