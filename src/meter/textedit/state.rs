use super::{Case, Field};
use crate::editor::Buffer;
use anyhow::Result;
use std::{collections::VecDeque, ops::Range};

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Typing,
    Deleting,
    Cut,
    Paste,
    Separate,
}

enum Input {
    Text,
    Paste,
    Composition(Option<Range<usize>>),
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
        let merge = self.last == Some(kind)
            && matches!(kind, Edit::Typing | Edit::Deleting)
            && (kind != Edit::Typing || self.buffer.selection().is_empty());
        if self.buffer.marked.is_none() && !merge {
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
        if self.border_color & 255 == 0 {
            self.border = old.border;
        }
        if self.pattern == old.pattern {
            self.mask = std::mem::take(&mut old.mask);
        }
        if old.state.tracking {
            self.state.submitted = old.state.submitted;
            return;
        }
        self.state = std::mem::take(&mut old.state);
        let text = self.prepared(&self.state.buffer.text);
        let buffer = &mut self.state.buffer;
        buffer.multiline = self.multiline;
        if text != buffer.text {
            let caret = buffer.utf16(0..buffer.caret).end;
            let anchor = buffer.utf16(0..buffer.anchor).end;
            buffer.text = text;
            buffer.caret = buffer.bytes(0..caret).end;
            buffer.anchor = buffer.bytes(0..anchor).end;
            buffer.marked = None;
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
            prev.multiline = self.multiline;
            apply_case(&mut prev, self.case);
            to.push_back((std::mem::replace(&mut state.buffer, prev), state.trailing));
            state.trailing = trailing;
            state.submitted = false;
            state.tracking = false;
            state.moved();
        }
    }

    pub fn replace(&mut self, range: Option<Range<usize>>, input: &str) -> Result<()> {
        self.insert(range, input, Input::Text)
    }

    pub fn paste(&mut self, input: &str) -> Result<()> {
        self.insert(None, input, Input::Paste)
    }

    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        input: &str,
        selected: Option<Range<usize>>,
    ) -> Result<()> {
        self.insert(range, input, Input::Composition(selected))
    }

    fn insert(&mut self, range: Option<Range<usize>>, input: &str, source: Input) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        let mut next = self.state.buffer.clone();
        let mut text = if matches!(source, Input::Paste) {
            let mut text = input.replace("\r\n", "\n").replace('\r', "\n");
            if !self.multiline {
                text.retain(|c| c != '\n');
            }
            if text.is_empty() {
                return Ok(());
            }
            text
        } else {
            self.normalize(input)
        };
        text = self.input_case.apply(text);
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
        if !input.is_empty() && text.is_empty() && !matches!(source, Input::Paste) {
            return Ok(());
        }
        let kind = match source {
            Input::Paste => {
                let span = next.selection();
                let end = span.start + text.len();
                next.text.replace_range(span, &text);
                next.move_caret(end, false);
                Edit::Paste
            }
            Input::Composition(selected) => {
                next.compose(range, &text, selected);
                Edit::Separate
            }
            Input::Text => {
                let typing = next.marked.is_none()
                    && range.is_none()
                    && input.chars().count() == 1
                    && text != "\n";
                next.replace(range, &text);
                if input.is_empty() {
                    Edit::Cut
                } else if typing {
                    Edit::Typing
                } else {
                    Edit::Separate
                }
            }
        };
        self.commit(next, kind)
    }

    pub fn delete(&mut self, backward: bool, adjacent: Option<usize>) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        let mut next = self.state.buffer.clone();
        if next.selection().is_empty()
            && let Some(byte) = adjacent
        {
            if byte == next.caret {
                return Ok(());
            }
            next.move_caret(byte, true);
        }
        next.delete(backward);
        if next.text == self.state.buffer.text {
            return Ok(());
        }
        self.commit(next, Edit::Deleting)
    }

    fn commit(&mut self, mut next: Buffer, kind: Edit) -> Result<()> {
        apply_case(&mut next, self.case);
        if !matches!(kind, Edit::Deleting | Edit::Cut)
            && let Some(mask) = self.input_mask()
            && !mask.accepts(&next.text)?
        {
            return Ok(());
        }
        if self.state.buffer.text == next.text
            && (next.marked.is_some() || self.state.buffer.marked.is_some())
        {
            self.state.buffer = next;
            self.state.moved();
        } else {
            self.state.record(next, kind);
            self.state.submitted = false;
        }
        Ok(())
    }
}

fn apply_case(next: &mut Buffer, case: Case) {
    if !matches!(case, Case::Literal) {
        let convert = |i| case.apply(next.text[..i].into()).len();
        next.anchor = convert(next.anchor);
        next.caret = convert(next.caret);
        next.marked = next
            .marked
            .as_ref()
            .map(|r| convert(r.start)..convert(r.end));
        next.text = case.apply(std::mem::take(&mut next.text));
    }
}
