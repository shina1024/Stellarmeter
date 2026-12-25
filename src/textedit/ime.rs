use crate::Widget;
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use std::ops::Range;

impl Widget {
    fn input_buffer(&self) -> Option<&crate::editor::Buffer> {
        self.active_field().map(|field| &field.state.buffer)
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
        if self.active_field().is_some_and(|field| field.password) {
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
        if let Some(field) = self.active_field_mut() {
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
        self.edit_field(|field| field.replace(range, text), window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_field(|field| field.compose(range, text, selected), window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let field = self.active_field()?;
        let span = field.state.buffer.bytes(range);
        let layout = self.field_layout()?;
        let mut rect =
            layout.bounds(field.display_index(span.start)..field.display_index(span.end));
        rect.origin += layout.rect.origin;
        Some(rect)
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let field = self.active_field()?;
        let byte = field.buffer_index(self.field_layout()?.hit(position));
        Some(field.state.buffer.utf16(0..byte).end)
    }
}
