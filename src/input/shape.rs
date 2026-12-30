use super::*;
use gpui::{Bounds, HitboxBehavior, MouseExitEvent, canvas, point, size};
use std::rc::Rc;

pub(crate) struct Area {
    pub index: usize,
    pub regions: Vec<[f32; 4]>,
    pub scale: f32,
    pub cursor: CursorStyle,
}

impl Widget {
    fn shape_hover(
        &mut self,
        index: usize,
        inside: bool,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.has_active_drag() {
            return;
        }
        let Some(layer) = self.skin.layers.get_mut(index) else {
            return;
        };
        if layer.shape_hovered == inside {
            return;
        }
        layer.shape_hovered = inside;
        let event = if inside {
            "mouseoveraction"
        } else {
            "mouseleaveaction"
        };
        self.dispatch(Some(index), event, at, window, cx);
    }
}

pub(crate) fn bind(area: Area, cx: &mut Context<Widget>) -> impl IntoElement {
    let Area {
        index,
        regions,
        scale,
        cursor,
    } = area;
    let over = cx.listener(
        move |this, &(inside, at): &(bool, Point<Pixels>), window, cx| {
            this.shape_hover(index, inside, at, window, cx);
        },
    );
    let leave = cx.listener(move |this, e: &MouseExitEvent, window, cx| {
        this.shape_hover(index, false, e.position, window, cx);
    });
    let down = cx.listener(move |this, e: &MouseDownEvent, window, cx| {
        this.mouse_down(Some(index), e, window, cx)
    });
    let up = cx.listener(move |this, e: &MouseUpEvent, window, cx| {
        this.mouse_up(Some(index), e, window, cx)
    });
    let scroll = cx
        .listener(move |this, e: &ScrollEvent, window, cx| this.scroll(Some(index), e, window, cx));
    canvas(
        move |bounds, window, _| {
            let mut boxes = Vec::new();
            for &[x, y, w, h] in &regions {
                let rect = Bounds::new(
                    bounds.origin + point(px(x * scale), px(y * scale)),
                    size(px(w * scale), px(h * scale)),
                );
                boxes.push(window.insert_hitbox(rect, HitboxBehavior::BlockMouse));
            }
            boxes
        },
        move |_, boxes, window, _| {
            for hitbox in &boxes {
                window.set_cursor_style(cursor, hitbox);
            }
            let boxes = Rc::new(boxes);
            let moved = boxes.clone();
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase.bubble() {
                    over(
                        &(moved.iter().any(|b| b.is_hovered(window)), e.position),
                        window,
                        cx,
                    );
                }
            });
            window.on_mouse_event(move |e: &MouseExitEvent, phase, window, cx| {
                if phase.bubble() {
                    leave(e, window, cx);
                }
            });
            let press = boxes.clone();
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && press.iter().any(|b| b.is_hovered(window)) {
                    down(e, window, cx);
                }
            });
            let release = boxes.clone();
            window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                if phase.bubble() && release.iter().any(|b| b.is_hovered(window)) {
                    up(e, window, cx);
                }
            });
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase.bubble() && boxes.iter().any(|b| b.should_handle_scroll(window)) {
                    scroll(e, window, cx);
                }
            });
        },
    )
    .absolute()
    .size_full()
}
