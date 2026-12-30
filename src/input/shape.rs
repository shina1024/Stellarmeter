use super::*;
use gpui::{Bounds, HitboxBehavior, canvas, point, size};
use std::rc::Rc;

pub(crate) struct Area {
    pub index: usize,
    pub regions: Vec<[f32; 4]>,
    pub scale: f32,
    pub cursor: CursorStyle,
}

pub(crate) fn bind(area: Area, cx: &mut Context<Widget>) -> impl IntoElement {
    let Area {
        index,
        regions,
        scale,
        cursor,
    } = area;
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
