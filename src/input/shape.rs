use super::*;
use crate::vector::Drawing;
use gpui::{Bounds, HitboxBehavior, MouseExitEvent, canvas, point, size};
use std::{rc::Rc, sync::Arc};

pub(crate) struct Area {
    pub index: usize,
    pub drawing: Arc<Drawing>,
    pub origin: (f32, f32),
    pub clip: Option<[f32; 4]>,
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
        let at = self.logical_point(at);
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
        drawing,
        origin,
        clip,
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
            for &[dx, dy, w, h] in drawing.hitboxes.iter().flatten() {
                let (mut x, mut y) = ((origin.0 + dx) * scale, (origin.1 + dy) * scale);
                let (mut right, mut bottom) = (x + w * scale, y + h * scale);
                if let Some([cx, cy, cw, ch]) = clip {
                    x = x.max(cx * scale);
                    y = y.max(cy * scale);
                    right = right.min((cx + cw) * scale);
                    bottom = bottom.min((cy + ch) * scale);
                }
                if right <= x || bottom <= y {
                    continue;
                }
                let rect = Bounds::new(
                    bounds.origin + point(px(x), px(y)),
                    size(px(right - x), px(bottom - y)),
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
