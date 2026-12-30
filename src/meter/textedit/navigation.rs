use super::State;

impl super::Field {
    pub fn horizontal_target(&self, left: bool, word: bool) -> Option<usize> {
        let buffer = &self.state.buffer;
        let pos = buffer.caret;
        if self.password {
            Some(match (word, left) {
                (true, true) => 0,
                (true, false) => buffer.text.len(),
                (false, true) => buffer.text.floor_char_boundary(pos.saturating_sub(1)),
                (false, false) => buffer.text.ceil_char_boundary(pos + 1),
            })
        } else {
            word.then(|| self.state.boundary(pos, left))
        }
    }

    pub fn select_word(&mut self) {
        if self.password {
            self.state.select(0, usize::MAX);
        } else {
            self.state.select_word();
        }
    }
}

fn class(c: char) -> u8 {
    if c.is_whitespace() {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

impl State {
    pub fn navigate(&mut self, left: bool, extend: bool, target: Option<usize>) {
        if let Some(index) = target
            && (extend || self.buffer.selection().is_empty())
        {
            self.buffer.move_caret(index, extend);
        } else {
            self.buffer.navigate(left, extend);
        }
        self.trailing = !left;
        self.moved();
    }

    pub fn select_word(&mut self) {
        let mut i = self.buffer.caret;
        if i > 0
            && self.buffer.text[i..]
                .chars()
                .next()
                .is_none_or(char::is_whitespace)
        {
            i = self.buffer.text.floor_char_boundary(i - 1);
        }
        let mut start = i;
        let mut end = i;
        let text = &self.buffer.text;
        let kind = text[i..]
            .chars()
            .next()
            .or_else(|| text[..i].chars().next_back())
            .map(class);
        for (offset, c) in text[..i].char_indices().rev() {
            if Some(class(c)) != kind {
                break;
            }
            start = offset;
        }
        for (offset, c) in text[i..].char_indices() {
            if Some(class(c)) != kind {
                break;
            }
            end = i + offset + c.len_utf8();
        }
        self.buffer.move_caret(start, false);
        self.buffer.move_caret(end, true);
        self.trailing = true;
        self.moved();
    }

    fn boundary(&self, index: usize, left: bool) -> usize {
        let text = &self.buffer.text;
        if left {
            let mut chars = text[..index].char_indices().rev().peekable();
            while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                chars.next();
            }
            let Some((mut start, c)) = chars.next() else {
                return 0;
            };
            let kind = class(c);
            for (i, c) in chars {
                if class(c) != kind {
                    break;
                }
                start = i;
            }
            start
        } else {
            let mut chars = text[index..].char_indices().peekable();
            let Some((_, c)) = chars.next() else {
                return text.len();
            };
            let kind = class(c);
            while chars.peek().is_some_and(|(_, c)| class(*c) == kind) {
                chars.next();
            }
            while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                chars.next();
            }
            chars.next().map_or(text.len(), |(i, _)| index + i)
        }
    }
}
