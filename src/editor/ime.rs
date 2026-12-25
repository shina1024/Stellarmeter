use super::EditorWindow;
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window, point, px};
use std::ops::Range;

impl EntityInputHandler for EditorWindow {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let editor = self.editor.as_ref()?;
        let b = &editor.buffer;
        let bytes = b.bytes(range);
        *adjusted = Some(b.utf16(bytes.clone()));
        if editor.password {
            return Some("*".repeat(b.text[bytes].encode_utf16().count()));
        }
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

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.marked = None;
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.replace(range, text);
            editor.caret_line = None;
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(editor) = &mut self.editor {
            editor.buffer.compose(range, text, selected);
            editor.caret_line = None;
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
        if let Some(layout) = &editor.multi {
            let right = editor.right();
            let start = layout.position_for_index(
                editor.display_index(bytes.start),
                None,
                right,
                editor.alignment,
            );
            let end = layout.position_for_index(
                editor.display_index(bytes.end),
                None,
                right,
                editor.alignment,
            );
            let origin = point(bounds.left() + px(2.), bounds.top() - editor.scroll_y);
            return Some(Bounds::from_corners(
                point(origin.x + start.x, origin.y + start.y),
                point(origin.x + end.x, origin.y + end.y + layout.line_height),
            ));
        }
        let layout = editor.layout.as_ref()?;
        let x = bounds.left() + px(2.) - editor.scroll;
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
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let editor = self.editor.as_ref()?;
        let index = if let Some(layout) = &editor.multi {
            let right = editor.right();
            let local = point(position.x - px(2.), position.y + editor.scroll_y);
            layout.hit_position(local, right, editor.alignment).0
        } else {
            editor
                .layout
                .as_ref()?
                .closest_index_for_x(position.x - px(2.) + editor.scroll)
        };
        let index = editor.buffer_index(index);
        Some(editor.buffer.utf16(0..index).end)
    }
}
