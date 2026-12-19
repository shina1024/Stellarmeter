use super::Editor;
use crate::Widget;
use gpui::{Context, prelude::*, *};

impl Editor {
    pub fn draw(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Widget>,
    ) -> impl IntoElement + use<> {
        let mut font = font(self.family.clone());
        if self.bold {
            font.weight = FontWeight::BOLD;
        }
        let color: Hsla = rgba(self.foreground).into();
        let run = TextRun {
            font,
            len: self.buffer.text.len(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            self.buffer.text.clone().into(),
            self.font_size,
            &[run],
            None,
        );
        let caret = line.x_for_index(self.buffer.caret);
        let inset = px(2.);
        let right = (self.width - inset * 2. - px(1.)).max(px(0.));
        self.scroll = (caret - right)
            .max(self.scroll.min(caret))
            .min((line.width - right).max(px(0.)));
        let range = self.buffer.selection();
        let (start, end) = (line.x_for_index(range.start), line.x_for_index(range.end));
        let mark = self
            .buffer
            .marked
            .as_ref()
            .map(|span| (line.x_for_index(span.start), line.x_for_index(span.end)));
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
                        editor.buffer.move_caret(offset, event.modifiers.shift);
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
                                rgba(0x3388ffb0),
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
