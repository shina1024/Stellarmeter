use super::Editor;
use crate::Widget;
use gpui::{Context, prelude::*, *};

impl Editor {
    pub(super) fn display_index(&self, byte: usize) -> usize {
        if self.password {
            self.buffer.utf16(0..byte).end
        } else {
            byte
        }
    }

    pub(super) fn buffer_index(&self, offset: usize) -> usize {
        if self.password {
            self.buffer.bytes(0..offset).end
        } else {
            self.buffer
                .text
                .floor_char_boundary(offset.min(self.buffer.text.len()))
        }
    }

    pub fn draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Widget>,
    ) -> impl IntoElement + use<> {
        let mut font = font(self.family.clone());
        if self.bold {
            font.weight = FontWeight::BOLD;
        }
        if self.italic {
            font.style = FontStyle::Italic;
        }
        let display = if self.password {
            "*".repeat(self.buffer.text.encode_utf16().count())
        } else {
            self.buffer.text.clone()
        };
        let color: Hsla = rgba(self.foreground).into();
        let run = TextRun {
            font,
            len: display.len(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(display.into(), self.font_size, &[run], None);
        let caret = line.x_for_index(self.display_index(self.buffer.caret));
        let inset = px(2.);
        let right = (self.width - inset * 2. - px(1.)).max(px(0.));
        self.scroll = (caret - right)
            .max(self.scroll.max(px(0.)).min(caret))
            .min((line.width - right).max(px(0.)));
        if line.width < right {
            self.scroll = -(right - line.width) * self.alignment;
        }
        let range = self.buffer.selection();
        let (start, end) = (
            line.x_for_index(self.display_index(range.start)),
            line.x_for_index(self.display_index(range.end)),
        );
        let mark = self.buffer.marked.as_ref().map(|span| {
            (
                line.x_for_index(self.display_index(span.start)),
                line.x_for_index(self.display_index(span.end)),
            )
        });
        let selection_color = rgba(0x3388ff00 | ((self.background & 255) * 176 / 255));
        let scroll = self.scroll;
        self.layout = Some(line.clone());
        let focus = self.focus.clone();
        let entity = cx.entity();
        div()
            .id("input-text")
            .absolute()
            .left(self.x)
            .top(self.y)
            .w(self.width)
            .h(self.height)
            .occlude()
            .overflow_hidden()
            .bg(rgba(self.background))
            .cursor_text()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Widget::edit_key))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.dismiss_editor(window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(editor) = &mut this.editor
                        && let Some(layout) = &editor.layout
                    {
                        window.focus(&editor.focus, cx);
                        let offset = layout.closest_index_for_x(
                            event.position.x - editor.x - px(2.) + editor.scroll,
                        );
                        editor
                            .buffer
                            .move_caret(editor.buffer_index(offset), event.modifiers.shift);
                        cx.notify();
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        let x = bounds.left() + inset - scroll;
                        let height = bounds.size.height;
                        let rect = |left, right, top, h| {
                            Bounds::new(point(x + left, top), size(right - left, h))
                        };
                        if start != end {
                            window.paint_quad(fill(
                                rect(start, end, bounds.top(), height),
                                selection_color,
                            ));
                        }
                        if let Err(error) = line.paint(
                            point(x, bounds.top()),
                            height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        ) {
                            eprintln!("InputText: {error}");
                        }
                        if let Some((left, right)) = mark {
                            window.paint_quad(fill(
                                rect(left, right, bounds.bottom() - px(1.), px(1.)),
                                color,
                            ));
                        }
                        if focus.is_focused(window) {
                            window.paint_quad(fill(
                                rect(
                                    caret,
                                    caret + px(1.),
                                    bounds.top() + px(1.),
                                    height - px(2.),
                                ),
                                color,
                            ));
                        }
                    },
                )
                .size_full(),
            )
    }
}
