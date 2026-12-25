use crate::theme;
use gpui::{prelude::*, *};

const HEIGHT: f32 = 32.;
const CONTROL_WIDTH: f32 = 46.;

pub fn enabled() -> bool {
    crate::language::is_rtl()
}

pub fn prepare(title: &str, options: &mut WindowOptions) {
    if !enabled() {
        return;
    }
    options.titlebar = Some(TitlebarOptions {
        title: Some(title.to_owned().into()),
        appears_transparent: true,
        ..Default::default()
    });
    if let Some(WindowBounds::Windowed(bounds)) = options.window_bounds.as_mut() {
        bounds.origin.y -= px(HEIGHT / 2.);
        bounds.size.height += px(HEIGHT);
    }
    if let Some(min) = options.window_min_size.as_mut() {
        min.height += px(HEIGHT);
    }
}

pub fn render(title: impl Into<SharedString>, window: &Window, maximizable: bool) -> Stateful<Div> {
    let mut bar = div()
        .id("custom-titlebar")
        .h(px(HEIGHT))
        .w_full()
        .flex_none()
        .flex()
        .items_center()
        .bg(rgb(theme::panel()))
        .border_b_1()
        .border_color(rgb(theme::border()))
        .font_family("Yu Gothic UI")
        .text_size(px(13.))
        .line_height(px(18.))
        .text_color(rgb(theme::text()))
        .child(control(
            "titlebar-close",
            WindowControlArea::Close,
            div().text_size(px(20.)).line_height(px(20.)).child("×"),
            true,
        ));
    if maximizable {
        bar = bar.child(control(
            "titlebar-max",
            WindowControlArea::Max,
            maximize_icon(window.is_maximized()),
            false,
        ));
    }
    bar.child(control(
        "titlebar-min",
        WindowControlArea::Min,
        div().w(px(10.)).h(px(1.)).bg(rgb(theme::text())),
        false,
    ))
    .child(
        div()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .flex()
            .items_center()
            .justify_end()
            .px(px(12.))
            .truncate()
            .text_align(TextAlign::Right)
            .window_control_area(WindowControlArea::Drag)
            .child(title.into()),
    )
}

fn control(id: &'static str, area: WindowControlArea, icon: Div, close: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(CONTROL_WIDTH))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(rgb(theme::text()))
        .cursor_pointer()
        .window_control_area(area)
        .hover(|style| {
            let style = style.bg(rgb(if close { 0xC42B1C } else { theme::hover() }));
            if close {
                style.text_color(rgb(0xFFFFFF))
            } else {
                style
            }
        })
        .active(|style| {
            let style = style.bg(rgb(if close { 0xA52A1F } else { theme::pressed() }));
            if close {
                style.text_color(rgb(0xFFFFFF))
            } else {
                style
            }
        })
        .child(icon)
}

fn maximize_icon(maximized: bool) -> Div {
    if maximized {
        div()
            .relative()
            .w(px(10.))
            .h(px(10.))
            .child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(0.))
                    .w(px(8.))
                    .h(px(8.))
                    .border_1()
                    .border_color(rgb(theme::text())),
            )
            .child(
                div()
                    .absolute()
                    .top(px(2.))
                    .left(px(2.))
                    .w(px(8.))
                    .h(px(8.))
                    .border_1()
                    .border_color(rgb(theme::text())),
            )
    } else {
        div()
            .w(px(10.))
            .h(px(10.))
            .border_1()
            .border_color(rgb(theme::text()))
    }
}
