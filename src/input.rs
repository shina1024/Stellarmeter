mod mouse;
use crate::{Widget, ini::Options};
use gpui::{
    Context, CursorStyle, Div, MouseButton, MouseDownEvent, MouseUpEvent, NavigationDirection,
    Pixels, Point, ScrollWheelEvent, Window, prelude::*, px,
};
pub use mouse::cursor;

fn button_name(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "left",
        MouseButton::Right => "right",
        MouseButton::Middle => "middle",
        MouseButton::Navigate(NavigationDirection::Back) => "x1",
        MouseButton::Navigate(NavigationDirection::Forward) => "x2",
    }
}

pub fn interactive(options: &Options) -> bool {
    options
        .keys()
        .any(|key| key.contains("mouse") && key.ends_with("action"))
}

impl Widget {
    fn dispatch(
        &mut self,
        index: Option<usize>,
        event: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hover = matches!(event, "mouseoveraction" | "mouseleaveaction");
        let layer = index.and_then(|i| self.skin.layers.get(i));
        let (name, options, bounds) =
            if let Some(layer) = layer.filter(|l| l.section.options.contains_key(event)) {
                (
                    layer.section.name.as_str(),
                    &layer.section.options,
                    layer.bounds(),
                )
            } else if hover && index.is_some() {
                return;
            } else {
                (
                    "rainmeter",
                    &self.skin.config,
                    [0, 0, self.skin.width as i32, self.skin.height as i32],
                )
            };
        let Some(raw) = options.get(event).filter(|s| !s.is_empty()) else {
            return;
        };
        let command = mouse::expand(raw, position, bounds);
        let name = name.to_owned();
        if index.is_some() && !hover {
            cx.stop_propagation();
        }
        self.run_action(&name, &command, window, cx);
    }

    pub fn run_action(
        &mut self,
        name: &str,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.skin.execute(command, name, self.clock()) {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("[{name}] action: {error:#}"),
        }
    }
    pub fn apply_effects(
        &mut self,
        effects: crate::runtime::Effects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !effects.host.is_empty() {
            self.post(effects.host, window.bounds(), cx);
        }
        if effects.close {
            window.remove_window();
            return;
        }
        for args in effects.open {
            if !self.flags.allow_launch {
                eprintln!("External action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::launch::open(&args, &self.path, cx) {
                eprintln!("Launch: {error:#}");
            }
        }
        if let Some((input, batch)) = effects.editor
            && let Err(error) = self.begin_edit(input, &batch, window, cx)
        {
            eprintln!("InputText: {error:#}");
        }
        if effects.refresh
            && let Err(error) = self.reload(window, cx)
        {
            eprintln!("Refresh: {error:#}");
        }
        self.fetch(window, cx);
        if effects.redraw || self.skin.first_layout() {
            if let Err(error) = self.update_layout(window) {
                eprintln!("Layout: {error:#}");
            }
            cx.notify();
        }
    }
}

pub fn bind(
    element: Div,
    index: Option<usize>,
    cursor: CursorStyle,
    cx: &mut Context<Widget>,
) -> impl IntoElement {
    let mut element = element
        .id(("mouse", index.map_or(0, |i| i + 1)))
        .cursor(cursor)
        .on_hover(cx.listener(move |this, inside: &bool, window, cx| {
            let event = if *inside {
                "mouseoveraction"
            } else {
                "mouseleaveaction"
            };
            this.dispatch(index, event, window.mouse_position(), window, cx);
        }))
        .on_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            let button = button_name(e.button);
            this.dispatch(
                index,
                &format!("{button}mousedownaction"),
                e.position,
                window,
                cx,
            );
            if e.click_count == 2 {
                this.dispatch(
                    index,
                    &format!("{button}mousedoubleclickaction"),
                    e.position,
                    window,
                    cx,
                );
            }
        }))
        .on_scroll_wheel(cx.listener(move |this, e: &ScrollWheelEvent, window, cx| {
            let delta = e.delta.pixel_delta(px(1.));
            let direction = if delta.y > px(0.) {
                "up"
            } else if delta.y < px(0.) {
                "down"
            } else if delta.x > px(0.) {
                "right"
            } else {
                "left"
            };
            this.dispatch(
                index,
                &format!("mousescroll{direction}action"),
                e.position,
                window,
                cx,
            );
        }));
    for button in MouseButton::all() {
        element = element.on_mouse_up(
            button,
            cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                this.dispatch(
                    index,
                    &format!("{}mouseupaction", button_name(e.button)),
                    e.position,
                    window,
                    cx,
                );
            }),
        );
    }
    element
}
