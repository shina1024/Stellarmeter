use super::{Case, Field};
use crate::editor::Buffer;
use anyhow::Result;
use std::{collections::VecDeque, ops::Range};

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Typing,
    Backspace,
    Delete,
    Separate,
}

#[derive(Default)]
pub struct State {
    pub buffer: Buffer,
    pub tracking: bool,
    pub submitted: bool,
    pending_scroll: Vec<i32>,
    pub scroll_x: f32,
    pub scroll_y: f32,
    pub reveal: bool,
    pub trailing: bool,
    undo: VecDeque<(Buffer, bool)>,
    redo: VecDeque<(Buffer, bool)>,
    last: Option<Edit>,
}

fn truncate(text: &mut String, units: usize) {
    let mut count = 0;
    for (i, c) in text.char_indices() {
        count += c.len_utf16();
        if count > units {
            text.truncate(i);
            break;
        }
    }
}

impl State {
    fn record(&mut self, next: Buffer, kind: Edit) {
        if self.buffer.marked.is_none() && (kind == Edit::Separate || self.last != Some(kind)) {
            if self.undo.len() >= 100 {
                self.undo.pop_front();
            }
            self.undo
                .push_back((std::mem::take(&mut self.buffer), self.trailing));
        }
        self.redo.clear();
        self.buffer = next;
        self.trailing = true;
        self.tracking = false;
        self.reveal = true;
        self.last = Some(kind);
    }

    pub fn moved(&mut self) {
        self.last = None;
        self.reveal = true;
    }

    pub fn scroll(&mut self, lines: Option<i32>) {
        if let Some(delta) = lines {
            if delta == 0 {
                return;
            }
            if let Some(last) = self.pending_scroll.last_mut()
                && last.signum() == delta.signum()
            {
                *last = last.saturating_add(delta);
            } else {
                self.pending_scroll.push(delta);
            }
        } else {
            self.scroll_x = 0.;
            self.scroll_y = 0.;
            self.pending_scroll.clear();
        }
        self.reveal = false;
    }

    pub fn take_scroll(&mut self) -> Vec<i32> {
        std::mem::take(&mut self.pending_scroll)
    }

    pub fn select(&mut self, start: usize, len: usize) {
        let bytes = self.buffer.bytes(start..start.saturating_add(len));
        self.buffer.move_caret(bytes.start, false);
        self.buffer.move_caret(bytes.end, true);
        self.trailing = true;
        self.moved();
    }
}

impl Field {
    fn normalize(&self, text: &str) -> String {
        let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
        text.retain(|c| !c.is_control() || (self.multiline && c == '\n'));
        text
    }

    fn prepared(&self, text: &str) -> String {
        let mut text = self.normalize(text);
        if self.max_length > 0 {
            truncate(&mut text, self.max_length);
        }
        self.case.apply(text)
    }

    pub fn reset(&mut self) {
        self.state = State {
            buffer: Buffer {
                text: self.prepared(&self.initial),
                multiline: self.multiline,
                ..Buffer::default()
            },
            submitted: self.state.submitted,
            tracking: true,
            ..State::default()
        };
    }

    pub fn inherit(&mut self, old: &mut Self) {
        if self.pattern == old.pattern {
            self.mask = std::mem::take(&mut old.mask);
        }
        if old.state.tracking && old.initial != self.initial {
            self.state.submitted = old.state.submitted;
            return;
        }
        self.state = std::mem::take(&mut old.state);
        let text = self.prepared(&self.state.buffer.text);
        let buffer = &mut self.state.buffer;
        buffer.multiline = self.multiline;
        if text != buffer.text {
            buffer.text = text;
            buffer.move_caret(buffer.caret, false);
            self.state.undo.clear();
            self.state.redo.clear();
        }
    }

    pub fn set_text(&mut self, text: &str, focused: bool) {
        self.state.tracking = false;
        let text = self.prepared(text);
        if text != self.state.buffer.text {
            let end = text.len();
            self.state.record(
                Buffer {
                    text,
                    caret: end,
                    anchor: end,
                    multiline: self.multiline,
                    ..Buffer::default()
                },
                Edit::Separate,
            );
            if !focused {
                self.state.scroll(None);
            }
        }
    }

    pub fn undo(&mut self, redo: bool) {
        if self.read_only {
            return;
        }
        let state = &mut self.state;
        let (from, to) = if redo {
            (&mut state.redo, &mut state.undo)
        } else {
            (&mut state.undo, &mut state.redo)
        };
        if let Some((mut prev, trailing)) = from.pop_back() {
            prev.marked = None;
            to.push_back((std::mem::replace(&mut state.buffer, prev), state.trailing));
            state.trailing = trailing;
            state.submitted = false;
            state.tracking = false;
            state.moved();
        }
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, input: &str) -> Result<()> {
        self.insert(range, input, None)
    }

    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        input: &str,
        selected: Option<Range<usize>>,
    ) -> Result<()> {
        self.insert(range, input, Some(selected))
    }

    fn insert(
        &mut self,
        range: Option<Range<usize>>,
        input: &str,
        marked: Option<Option<Range<usize>>>,
    ) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        let mut next = self.state.buffer.clone();
        let mut text = self.input_case.apply(self.normalize(input));
        if self.max_length > 0 {
            let span = range
                .clone()
                .map(|r| next.bytes(r))
                .or_else(|| next.marked.clone())
                .unwrap_or_else(|| next.selection());
            let kept = next.text[..span.start].encode_utf16().count()
                + next.text[span.end..].encode_utf16().count();
            truncate(&mut text, self.max_length.saturating_sub(kept));
        }
        if !input.is_empty() && text.is_empty() {
            return Ok(());
        }
        let kind = if marked.is_none()
            && next.marked.is_none()
            && range.is_none()
            && next.selection().is_empty()
            && text.chars().count() == 1
            && text != "\n"
        {
            Edit::Typing
        } else {
            Edit::Separate
        };
        if let Some(selected) = marked {
            next.compose(range, &text, selected);
        } else {
            next.replace(range, &text);
        }
        self.commit(next, kind)
    }

    pub fn delete(&mut self, backward: bool, adjacent: Option<usize>) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        let mut next = self.state.buffer.clone();
        let kind = if !next.selection().is_empty() {
            Edit::Separate
        } else if backward {
            Edit::Backspace
        } else {
            Edit::Delete
        };
        if next.selection().is_empty()
            && let Some(byte) = adjacent
        {
            if byte == next.caret {
                return Ok(());
            }
            next.move_caret(byte, true);
        }
        next.delete(backward);
        self.commit(next, kind)
    }

    fn commit(&mut self, mut next: Buffer, kind: Edit) -> Result<()> {
        if !matches!(self.case, Case::Literal) {
            let convert = |i| self.case.apply(next.text[..i].into()).len();
            next.anchor = convert(next.anchor);
            next.caret = convert(next.caret);
            next.marked = next.marked.map(|r| convert(r.start)..convert(r.end));
            next.text = self.case.apply(next.text);
        }
        if let Some(mask) = self.input_mask()
            && !mask.accepts(&next.text)?
        {
            return Ok(());
        }
        if self.state.buffer.text == next.text {
            self.state.buffer = next;
            self.state.moved();
        } else {
            self.state.record(next, kind);
            self.state.submitted = false;
        }
        Ok(())
    }
}
