use crate::Widget;
use gpui::{
    Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px, size,
};
use std::ops::Range;

fn window_bounds(rect: Bounds<Pixels>, matrix: tiny_skia::Transform) -> Option<Bounds<Pixels>> {
    let transformed = tiny_skia::Rect::from_xywh(
        rect.origin.x.into(),
        rect.origin.y.into(),
        rect.size.width.into(),
        rect.size.height.into(),
    )?
    .transform(matrix)?;
    Some(Bounds::new(
        point(px(transformed.x()), px(transformed.y())),
        size(px(transformed.width()), px(transformed.height())),
    ))
}

impl Widget {
    fn field_transform(&self, index: usize) -> Option<tiny_skia::Transform> {
        let meter = &self.skin.layers.get(index)?.meter;
        let zoom = self.presentation.zoom;
        Some(meter.content_matrix().post_scale(zoom, zoom))
    }

    pub(super) fn field_byte_at(
        &self,
        index: usize,
        position: Point<Pixels>,
    ) -> Option<(usize, bool)> {
        let mut local = tiny_skia::Point::from_xy(position.x.into(), position.y.into());
        self.field_transform(index)?.invert()?.map_point(&mut local);
        let layer = self.skin.layers.get(index)?;
        let layout = self.input.fields.layouts.get(&layer.section.name)?;
        Some(layout.hit(
            point(px(local.x), px(local.y)),
            layer.meter.edit.as_deref()?,
        ))
    }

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
        let field = self.active_field()?;
        let b = &field.state.buffer;
        let bytes = b.bytes(range);
        *adjusted = Some(b.utf16(bytes.clone()));
        if field.password {
            return Some(field.masked(&b.text[bytes]));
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
        let mut rect = layout.input_bounds(field, span);
        rect.origin += layout.rect.origin;
        window_bounds(rect, self.field_transform(self.skin.focused?)?)
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let field = self.active_field()?;
        let (byte, _) = self.field_byte_at(self.skin.focused?, position)?;
        Some(field.state.buffer.utf16(0..byte).end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_bounds_rotate_about_the_meter_before_zoom() {
        let rect = Bounds::new(point(px(20.), px(12.)), size(px(1.), px(24.)));
        let matrix = tiny_skia::Transform::from_row(0., 1., -1., 0., 80., 4.).post_scale(1.5, 1.5);
        let actual = window_bounds(rect, matrix).unwrap();
        assert_eq!(actual.origin, point(px(66.), px(36.)));
        assert_eq!(actual.size, size(px(36.), px(1.5)));
    }
}
