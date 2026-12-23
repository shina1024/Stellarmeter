use crate::Widget;
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point};
use std::ops::Range;

impl Widget {
    fn input_buffer(&self) -> Option<&super::Buffer> {
        self.editor
            .as_ref()
            .map(|e| &e.buffer)
            .or_else(|| self.active_field().map(|f| &f.state.buffer))
    }
}

impl EntityInputHandler for Widget {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let b = self.input_buffer()?;
        let bytes = b.bytes(range);
        *adjusted = Some(b.utf16(bytes.clone()));
        if self.editor.as_ref().is_some_and(|editor| editor.password) {
            return Some("*".repeat(b.text[bytes].encode_utf16().count()));
        }
        if self.editor.is_none() && self.active_field().is_some_and(|field| field.password) {
            return Some("●".repeat(b.text[bytes].encode_utf16().count()));
        }
        Some(b.text[bytes].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let b = self.input_buffer()?;
        Some(UTF16Selection {
            range: b.utf16(b.selection()),
            reversed: b.caret < b.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let b = self.input_buffer()?;
        b.marked.clone().map(|range| b.utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.marked = None;
            cx.notify();
        } else if let Some(field) = self.active_field_mut() {
            field.state.buffer.marked = None;
            self.field_edited(window, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.replace(range, text);
            cx.notify();
        } else {
            self.edit_field(|field| field.replace(range, text), window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.compose(range, text, selected);
            cx.notify();
        } else {
            self.edit_field(|field| field.compose(range, text, selected), window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.editor.is_none() {
            let field = self.active_field()?;
            let span = field.state.buffer.bytes(range);
            let layout = self.field_layout()?;
            let mut rect =
                layout.bounds(field.display_index(span.start)..field.display_index(span.end));
            rect.origin += layout.rect.origin;
            return Some(rect);
        }
        let editor = self.editor.as_ref()?;
        let bytes = editor.buffer.bytes(range);
        let layout = editor.layout.as_ref()?;
        let x = bounds.left() + gpui::px(2.) - editor.scroll;
        Some(Bounds::from_corners(
            point(
                x + layout.x_for_index(editor.display_index(bytes.start)),
                bounds.top(),
            ),
            point(
                x + layout.x_for_index(editor.display_index(bytes.end)),
                bounds.bottom(),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.editor.is_none() {
            let field = self.active_field()?;
            let byte = field.buffer_index(self.field_layout()?.hit(point));
            return Some(field.state.buffer.utf16(0..byte).end);
        }
        let editor = self.editor.as_ref()?;
        let index = editor
            .layout
            .as_ref()?
            .closest_index_for_x(point.x - editor.x - gpui::px(2.) + editor.scroll);
        let index = editor.buffer_index(index);
        Some(editor.buffer.utf16(0..index).end)
    }
}
