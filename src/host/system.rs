use crate::{Widget, desktop, displays::Displays, runtime::WindowEvent};
use gpui::{App, Context, Window};
use std::time::Duration;

pub(super) fn install(cx: &App) {
    cx.observe_displays(|_, cx| cx.defer(refresh_displays))
        .detach();
    cx.on_system_wake(|cx| {
        cx.defer(|cx| {
            refresh_displays(cx);
            each_skin(cx, |widget, window, cx| {
                if widget.skin.config.contains_key("onwakeaction") {
                    widget.window_event(WindowEvent::Wake, window, cx);
                }
            });
        })
    })
    .detach();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            cx.update(refresh_visibility);
        }
    })
    .detach();
}

fn each_skin(cx: &mut App, mut apply: impl FnMut(&mut Widget, &mut Window, &mut Context<Widget>)) {
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|h| h.downcast::<Widget>())
    {
        if let Err(error) = handle.update(cx, |widget, window, cx| {
            if !widget.closing && widget.skin.initialized {
                apply(widget, window, cx);
            }
        }) {
            eprintln!("System event: {error:#}");
        }
    }
}

pub(super) fn refresh_displays(cx: &mut App) {
    let displays = match Displays::load() {
        Ok(displays) => displays,
        Err(error) => {
            eprintln!("Display configuration: {error:#}");
            return;
        }
    };
    each_skin(cx, |widget, window, cx| {
        let area = match desktop::bounds(window) {
            Ok(area) => area,
            Err(error) => {
                eprintln!("Skin position: {error:#}");
                return;
            }
        };
        if !widget.skin.ini.update_displays(&displays, area) {
            return;
        }
        widget.presentation.set_displays(&displays, area);
        let mut area = area;
        if widget.presentation.effective_keep_on_screen() {
            let next = displays.constrain(area);
            if next != area {
                match desktop::move_to(window, next.x, next.y) {
                    Ok(()) => area = desktop::bounds(window).unwrap_or(next),
                    Err(error) => eprintln!("Moving skin after display change: {error:#}"),
                }
            }
        }
        widget
            .presentation
            .position_vars(area, &mut widget.skin.ini);
        widget.window_event(WindowEvent::DisplayChanged, window, cx);
        cx.notify();
    });
}

fn refresh_visibility(cx: &mut App) {
    let mut tracked = Vec::new();
    let mut desktop_windows = Vec::new();
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
    {
        let Ok(info) = handle.update(cx, |widget, window, _| {
            if widget.closing || !widget.skin.initialized {
                return None;
            }
            let hwnd = desktop::handle(window).ok()?;
            Some((
                hwnd,
                widget.presentation.on_desktop(),
                widget.skin.schedule.force_visible,
            ))
        }) else {
            continue;
        };
        let Some((hwnd, on_desktop, force_visible)) = info else {
            continue;
        };
        if on_desktop {
            desktop_windows.push(hwnd);
        }
        if !force_visible {
            tracked.push((handle, hwnd));
        }
    }
    desktop::sync_desktop_windows(&desktop_windows);
    if tracked.is_empty() {
        return;
    }
    let handles: Vec<_> = tracked.iter().map(|(_, hwnd)| *hwnd).collect();
    let states = desktop::occlusion::classify(&handles);
    for ((handle, _), state) in tracked.into_iter().zip(states) {
        if let Err(error) = handle.update(cx, |widget, window, cx| {
            widget.visibility_changed(state, window, cx);
        }) {
            eprintln!("Visibility: {error:#}");
        }
    }
}
