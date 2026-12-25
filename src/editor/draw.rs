use super::{
    Editor, EditorWindow,
    layout::{MultiLayout, Segment},
};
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
}

impl EditorWindow {
    pub(super) fn draw(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(editor) = self.editor.as_mut() else {
            return div().size_full().into_any_element();
        };
        let mut font = font(editor.family.clone());
        if editor.bold {
            font.weight = FontWeight::BOLD;
        }
        if editor.italic {
            font.style = FontStyle::Italic;
        }
        let display = if editor.password {
            "*".repeat(editor.buffer.text.encode_utf16().count())
        } else {
            editor.buffer.text.clone()
        };
        let color: Hsla = rgba(editor.foreground).into();
        let run = TextRun {
            font,
            len: display.len(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let inset = px(2.);
        let right = editor.right();
        let range = editor.buffer.selection();
        let display_range = (
            editor.display_index(range.start),
            editor.display_index(range.end),
        );
        let mark_range = editor.buffer.marked.as_ref().map(|span| {
            (
                editor.display_index(span.start),
                editor.display_index(span.end),
            )
        });
        let caret_index = editor.display_index(editor.buffer.caret);
        let selection_color = rgba(0x3388ff00 | ((editor.background & 255) * 176 / 255));
        let background = editor.background;
        let (painted, selection, marked, caret, scroll, scroll_y) = if editor.buffer.multiline {
            let lines = match window.text_system().shape_text(
                display.into(),
                editor.font_size,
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
            let layout = Arc::new(MultiLayout::new(lines.into_vec(), editor.font_size));
            let caret =
                layout.position_for_index(caret_index, editor.caret_line, right, editor.alignment);
            let max_scroll = (layout.content_height - editor.height).max(px(0.));
            if caret.y < editor.scroll_y {
                editor.scroll_y = caret.y;
            }
            if caret.y + layout.line_height > editor.scroll_y + editor.height {
                editor.scroll_y = caret.y + layout.line_height - editor.height;
            }
            editor.scroll_y = editor.scroll_y.max(px(0.)).min(max_scroll);
            let selection =
                layout.segments(display_range.0..display_range.1, right, editor.alignment);
            let marked = mark_range
                .map(|(start, end)| layout.segments(start..end, right, editor.alignment))
                .unwrap_or_default();
            editor.layout = None;
            editor.multi = Some(layout.clone());
            editor.scroll = px(0.);
            (
                PaintedText::Multi(layout.clone()),
                selection,
                marked,
                caret,
                px(0.),
                editor.scroll_y,
            )
        } else {
            let line =
                window
                    .text_system()
                    .shape_line(display.into(), editor.font_size, &[run], None);
            let caret_x = line.x_for_index(caret_index);
            editor.scroll = (caret_x - right)
                .max(editor.scroll.max(px(0.)).min(caret_x))
                .min((line.width - right).max(px(0.)));
            if line.width < right {
                editor.scroll = -(right - line.width) * editor.alignment;
            }
            let scroll = editor.scroll;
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
            editor.layout = Some(line.clone());
            editor.multi = None;
            editor.scroll_y = px(0.);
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
            PaintedText::Single(_) => editor.height,
            PaintedText::Multi(layout) => layout.line_height,
        };
        let align = editor.text_align();
        let focus = editor.focus.clone();
        let entity = cx.entity();
        div()
            .id("input-text")
            .size_full()
            .occlude()
            .overflow_hidden()
            .bg(rgba(background))
            .cursor_text()
            .track_focus(&focus)
            .on_key_down(cx.listener(EditorWindow::edit_key))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.dismiss(window, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(editor) = &mut this.editor {
                        window.focus(&editor.focus, cx);
                        let (offset, line) = if let Some(layout) = &editor.multi {
                            let right = editor.right();
                            let local = point(
                                event.position.x - px(2.),
                                event.position.y + editor.scroll_y,
                            );
                            let (offset, line) =
                                layout.hit_position(local, right, editor.alignment);
                            (offset, Some(line))
                        } else if let Some(layout) = &editor.layout {
                            (
                                layout
                                    .closest_index_for_x(event.position.x - px(2.) + editor.scroll),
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
            .into_any_element()
    }
}
