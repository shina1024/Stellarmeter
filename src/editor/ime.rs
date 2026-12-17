use crate::Widget;
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point};
use std::ops::Range;

impl EntityInputHandler for Widget {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let b = &self.editor.as_ref()?.buffer;
        let bytes = b.bytes(range);
        *adjusted = Some(b.utf16(bytes.clone()));
        Some(b.text[bytes].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let b = &self.editor.as_ref()?.buffer;
        Some(UTF16Selection {
            range: b.utf16(b.selection()),
            reversed: b.caret < b.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let b = &self.editor.as_ref()?.buffer;
        b.marked.clone().map(|range| b.utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.marked = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.replace(range, text);
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.compose(range, text, selected);
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let editor = self.editor.as_ref()?;
        let bytes = editor.buffer.bytes(range);
        let layout = editor.layout.as_ref()?;
        let x = bounds.left() - editor.scroll;
        Some(Bounds::from_corners(
            point(x + layout.x_for_index(bytes.start), bounds.top()),
            point(x + layout.x_for_index(bytes.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let editor = self.editor.as_ref()?;
        let index = editor
            .layout
            .as_ref()?
            .closest_index_for_x(point.x - editor.x + editor.scroll);
        let index = editor
            .buffer
            .text
            .floor_char_boundary(index.min(editor.buffer.text.len()));
        Some(editor.buffer.utf16(0..index).end)
    }
}
