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
                && this.fields.dragging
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
                    this.fields.dragging = false;
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if !cx.has_active_drag() {
                    this.fields.dragging = false;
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
        let name = self.skin.layers[index].section.name.clone();
        self.field_command(&name, TextEdit::Focus, window, cx);
        if self.skin.focused != Some(index) {
            return;
        }
        if self
            .skin
            .layers
            .get(index)
            .is_none_or(|layer| layer.section.name != name)
        {
            return;
        }
        self.prepare_fields(window);
        self.field_point(e.position, e.modifiers.shift, window, cx);
        if e.click_count >= 2 {
            if let Some(field) = self.active_field_mut() {
                field.state.select_word();
            }
            self.field_edited(window, cx);
        }
        self.fields.dragging = true;
        cx.stop_propagation();
    }

    fn field_point(
        &mut self,
        at: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layout) = self.field_layout() else {
            return;
        };
        let at = self.logical_point(at);
        let Some(field) = self.active_field() else {
            return;
        };
        let byte = layout.hit(at, field);
        if let Some(field) = self.active_field_mut() {
            field.state.buffer.move_caret(byte, extend);
            field.state.moved();
        }
        self.field_edited(window, cx);
    }
}
