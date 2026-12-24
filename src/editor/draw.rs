use super::{
    Editor,
    layout::{MultiLayout, Segment},
};
use crate::Widget;
use gpui::{Context, prelude::*, *};
use std::sync::Arc;

enum PaintedText {
    Single(Box<ShapedLine>),
    Multi(Arc<MultiLayout>),
}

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

    pub(super) fn right(&self) -> Pixels {
        (self.width - px(5.)).max(px(0.))
    }

    fn text_align(&self) -> TextAlign {
        if self.alignment >= 0.75 {
            TextAlign::Right
        } else if self.alignment > 0.25 {
            TextAlign::Center
        } else {
            TextAlign::Left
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
        let inset = px(2.);
        let right = self.right();
        let range = self.buffer.selection();
        let display_range = (
            self.display_index(range.start),
            self.display_index(range.end),
        );
        let mark_range = self
            .buffer
            .marked
            .as_ref()
            .map(|span| (self.display_index(span.start), self.display_index(span.end)));
        let caret_index = self.display_index(self.buffer.caret);
        let selection_color = rgba(0x3388ff00 | ((self.background & 255) * 176 / 255));
        let (painted, selection, marked, caret, scroll, scroll_y) = if self.buffer.multiline {
            let lines = match window.text_system().shape_text(
                display.into(),
                self.font_size,
                &[run],
                Some(right),
                None,
            ) {
                Ok(lines) => lines,
                Err(error) => {
                    eprintln!("InputText: {error}");
                    Default::default()
                }
            };
            let layout = Arc::new(MultiLayout::new(lines.into_vec(), self.font_size));
            let caret =
                layout.position_for_index(caret_index, self.caret_line, right, self.alignment);
            let max_scroll = (layout.content_height - self.height).max(px(0.));
            if caret.y < self.scroll_y {
                self.scroll_y = caret.y;
            }
            if caret.y + layout.line_height > self.scroll_y + self.height {
                self.scroll_y = caret.y + layout.line_height - self.height;
            }
            self.scroll_y = self.scroll_y.max(px(0.)).min(max_scroll);
            let selection =
                layout.segments(display_range.0..display_range.1, right, self.alignment);
            let marked = mark_range
                .map(|(start, end)| layout.segments(start..end, right, self.alignment))
                .unwrap_or_default();
            self.layout = None;
            self.multi = Some(layout.clone());
            self.scroll = px(0.);
            (
                PaintedText::Multi(layout.clone()),
                selection,
                marked,
                caret,
                px(0.),
                self.scroll_y,
            )
        } else {
            let line =
                window
                    .text_system()
                    .shape_line(display.into(), self.font_size, &[run], None);
            let caret_x = line.x_for_index(caret_index);
            self.scroll = (caret_x - right)
                .max(self.scroll.max(px(0.)).min(caret_x))
                .min((line.width - right).max(px(0.)));
            if line.width < right {
                self.scroll = -(right - line.width) * self.alignment;
            }
            let scroll = self.scroll;
            let (start, end) = (
                line.x_for_index(display_range.0),
                line.x_for_index(display_range.1),
            );
            let selection = if start != end {
                vec![Segment {
                    left: start.min(end),
                    right: start.max(end),
                    y: px(0.),
                }]
            } else {
                Vec::new()
            };
            let marked = mark_range
                .map(|(start, end)| {
                    let (a, b) = (line.x_for_index(start), line.x_for_index(end));
                    vec![Segment {
                        left: a.min(b),
                        right: a.max(b),
                        y: px(0.),
                    }]
                })
                .unwrap_or_default();
            let caret = point(caret_x - scroll, px(0.));
            self.layout = Some(line.clone());
            self.multi = None;
            self.scroll_y = px(0.);
            (
                PaintedText::Single(Box::new(line)),
                selection,
                marked,
                caret,
                scroll,
                px(0.),
            )
        };
        let line_height = match &painted {
            PaintedText::Single(_) => self.height,
            PaintedText::Multi(layout) => layout.line_height,
        };
        let align = self.text_align();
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
                    if let Some(editor) = &mut this.editor {
                        window.focus(&editor.focus, cx);
                        let (offset, line) = if let Some(layout) = &editor.multi {
                            let right = editor.right();
                            let local = point(
                                event.position.x - editor.x - px(2.),
                                event.position.y - editor.y + editor.scroll_y,
                            );
                            let (offset, line) =
                                layout.hit_position(local, right, editor.alignment);
                            (offset, Some(line))
                        } else if let Some(layout) = &editor.layout {
                            (
                                layout.closest_index_for_x(
                                    event.position.x - editor.x - px(2.) + editor.scroll,
                                ),
                                None,
                            )
                        } else {
                            return;
                        };
                        editor
                            .buffer
                            .move_caret(editor.buffer_index(offset), event.modifiers.shift);
                        editor.caret_line = line;
                        cx.notify();
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        let height = bounds.size.height;
                        let origin = point(bounds.left() + inset, bounds.top() - scroll_y);
                        let rect = |left, right, top, h| {
                            Bounds::new(
                                point(origin.x + left, origin.y + top),
                                size(right - left, h),
                            )
                        };
                        for segment in &selection {
                            window.paint_quad(fill(
                                rect(segment.left, segment.right, segment.y, line_height),
                                selection_color,
                            ));
                        }
                        match &painted {
                            PaintedText::Single(line) => {
                                if let Err(error) = line.paint(
                                    point(origin.x - scroll, bounds.top()),
                                    height,
                                    TextAlign::Left,
                                    None,
                                    window,
                                    cx,
                                ) {
                                    eprintln!("InputText: {error}");
                                }
                            }
                            PaintedText::Multi(layout) => {
                                let align_bounds = Bounds::new(origin, size(right, height));
                                for (line, y) in layout.lines.iter().zip(&layout.line_ys) {
                                    if let Err(error) = line.paint(
                                        point(origin.x, origin.y + *y),
                                        layout.line_height,
                                        align,
                                        Some(align_bounds),
                                        window,
                                        cx,
                                    ) {
                                        eprintln!("InputText: {error}");
                                    }
                                }
                            }
                        }
                        for segment in &marked {
                            window.paint_quad(fill(
                                rect(
                                    segment.left,
                                    segment.right,
                                    segment.y + line_height - px(1.),
                                    px(1.),
                                ),
                                color,
                            ));
                        }
                        if focus.is_focused(window) {
                            window.paint_quad(fill(
                                rect(
                                    caret.x,
                                    caret.x + px(1.),
                                    caret.y + px(1.),
                                    line_height - px(2.),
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
