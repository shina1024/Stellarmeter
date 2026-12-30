use crate::{Widget, bang::TextEdit};
use gpui::{prelude::*, *};

pub fn bind(
    element: Stateful<Div>,
    index: usize,
    focus: Option<FocusHandle>,
    cx: &mut Context<Widget>,
) -> Stateful<Div> {
    element
        .cursor_text()
        .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
            if cx.has_active_drag() {
                return;
            }
            if this.skin.focused == Some(index)
                && this.input.fields.dragging
                && e.pressed_button == Some(MouseButton::Left)
            {
                this.field_point(e.position, true, window, cx);
                cx.stop_propagation();
            }
        }))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !cx.has_active_drag() {
                    this.input.fields.dragging = false;
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !cx.has_active_drag() {
                    this.input.fields.dragging = false;
                }
            }),
        )
        .when_some(focus, |element, focus| {
            let entity = cx.entity();
            element
                .track_focus(&focus)
                .on_key_down(cx.listener(Widget::field_key))
                .on_mouse_down_out(cx.listener(move |this, _, window, cx| {
                    if this.skin.focused == Some(index) {
                        this.field_command("", TextEdit::Dismiss, window, cx);
                    }
                }))
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            );
                        },
                    )
                    .size_full(),
                )
        })
}

impl Widget {
    pub fn field_release(
        &mut self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.fields.dragging = false;
        if self.skin.focused != Some(index) {
            self.place_field_caret(index, position, false);
            let name = self.skin.layers[index].section.name.clone();
            self.field_command(&name, TextEdit::Focus, window, cx);
        }
    }

    pub fn field_click(
        &mut self,
        index: usize,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.has_active_drag() {
            return;
        }
        self.input.fields.dragging = false;
        if e.click_count == 3 {
            if let Some(field) = self.active_field()
                && let Some(layout) = self.field_layout()
            {
                let range = layout.line_range(field);
                if let Some(field) = self.active_field_mut() {
                    field.state.buffer.move_caret(range.start, false);
                    field.state.buffer.move_caret(range.end, true);
                    field.state.trailing = true;
                    field.state.moved();
                }
                self.field_edited(window, cx);
            }
        } else if e.click_count == 2 {
            self.place_field_caret(index, e.position, false);
            let layer = &mut self.skin.layers[index];
            if let Some(field) = &mut layer.meter.edit {
                field.select_word();
            }
            if self.skin.focused == Some(index) {
                self.field_edited(window, cx);
            } else {
                let name = layer.section.name.clone();
                self.field_command(&name, TextEdit::Focus, window, cx);
            }
        } else {
            self.field_point(e.position, e.modifiers.shift, window, cx);
            self.input.fields.dragging = true;
        }
    }

    fn place_field_caret(&mut self, index: usize, at: Point<Pixels>, extend: bool) {
        if let Some((byte, trailing)) = self.field_byte_at(index, at)
            && let Some(field) = &mut self.skin.layers[index].meter.edit
        {
            field.state.buffer.move_caret(byte, extend);
            field.state.trailing = trailing;
            field.state.moved();
        }
    }

    fn field_point(
        &mut self,
        at: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(index) = self.skin.focused {
            self.place_field_caret(index, at, extend);
            self.field_edited(window, cx);
        }
    }
}
