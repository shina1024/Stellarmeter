use crate::{Widget, ini::Options};
use gpui::{
    Context, Div, MouseButton, MouseDownEvent, MouseUpEvent, NavigationDirection, ScrollWheelEvent,
    Window, prelude::*, px,
};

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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = index
            .and_then(|i| self.skin.layers.get(i))
            .and_then(|layer| {
                layer
                    .section
                    .options
                    .get(event)
                    .map(|s| (layer.section.name.clone(), s.clone()))
            })
            .or_else(|| {
                self.skin
                    .config
                    .get(event)
                    .map(|s| ("rainmeter".into(), s.clone()))
            });
        let Some((name, command)) = action else {
            return;
        };
        if command.is_empty() {
            return;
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
        if effects.close {
            window.remove_window();
            return;
        }
        for args in effects.open {
            if !self.allow_launch {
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

pub fn bind(element: Div, index: Option<usize>, cx: &mut Context<Widget>) -> impl IntoElement {
    let mut element = element
        .id(("mouse", index.map_or(0, |i| i + 1)))
        .cursor_pointer()
        .on_hover(cx.listener(move |this, inside: &bool, window, cx| {
            let event = if *inside {
                "mouseoveraction"
            } else {
                "mouseleaveaction"
            };
            this.dispatch(index, event, window, cx);
        }))
        .on_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            let button = button_name(e.button);
            this.dispatch(index, &format!("{button}mousedownaction"), window, cx);
            if e.click_count == 2 {
                this.dispatch(
                    index,
                    &format!("{button}mousedoubleclickaction"),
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
            this.dispatch(index, &format!("mousescroll{direction}action"), window, cx);
        }));
    for button in MouseButton::all() {
        element = element.on_mouse_up(
            button,
            cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                this.dispatch(
                    index,
                    &format!("{}mouseupaction", button_name(e.button)),
                    window,
                    cx,
                );
            }),
        );
    }
    element
}
