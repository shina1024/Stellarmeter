mod mouse;
pub mod shape;
use crate::{
    Widget,
    ini::Options,
    meter::{ButtonEvent, Kind},
};
use gpui::{
    Context, CursorStyle, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    NavigationDirection, Pixels, Point, ScrollEvent, Window, prelude::*, px,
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
    pub fn cancel_buttons(&mut self, cx: &mut Context<Self>) {
        for layer in &mut self.skin.layers {
            if let Kind::Button(button) = &mut layer.meter.kind
                && button.pointer(ButtonEvent::Cancel, 0., 0.).0
            {
                cx.notify();
            }
        }
    }

    fn button_event(
        &mut self,
        index: usize,
        event: ButtonEvent,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(layer) = self.skin.layers.get_mut(index) else {
            return;
        };
        let meter = &mut layer.meter;
        let Kind::Button(button) = &mut meter.kind else {
            return;
        };
        let x = f32::from(point.x) - meter.x - meter.padding[0];
        let y = f32::from(point.y) - meter.y - meter.padding[1];
        let (changed, execute) = button.pointer(event, x, y);
        if changed {
            cx.notify();
        }
        if execute
            && let Some(raw) = layer
                .section
                .options
                .get("buttoncommand")
                .filter(|s| !s.is_empty())
        {
            let command = mouse::expand(raw, point, layer.bounds());
            let name = layer.section.name.clone();
            cx.stop_propagation();
            self.run_action(&name, &command, window, cx);
        }
    }

    fn mouse_down(
        &mut self,
        index: Option<usize>,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.button == MouseButton::Left
            && let Some(index) = index
            && self.skin.layers[index].meter.edit.is_some()
        {
            self.field_click(index, e, window, cx);
        }
        let button = button_name(e.button);
        self.dispatch(
            index,
            &format!("{button}mousedownaction"),
            e.position,
            window,
            cx,
        );
        if e.click_count == 2 {
            self.dispatch(
                index,
                &format!("{button}mousedoubleclickaction"),
                e.position,
                window,
                cx,
            );
        }
    }

    fn mouse_up(
        &mut self,
        index: Option<usize>,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch(
            index,
            &format!("{}mouseupaction", button_name(e.button)),
            e.position,
            window,
            cx,
        );
    }

    fn scroll(
        &mut self,
        index: Option<usize>,
        e: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = e.delta.pixel_delta(px(1.));
        if let Some(index) = index
            && self.skin.layers[index].meter.edit.is_some()
        {
            let name = self.skin.layers[index].section.name.clone();
            let lines = if delta.y > px(0.) { -3 } else { 3 };
            self.field_command(
                &name,
                crate::bang::TextEdit::Scroll(Some(lines)),
                window,
                cx,
            );
            cx.stop_propagation();
        }
        let direction = if delta.y > px(0.) {
            "up"
        } else if delta.y < px(0.) {
            "down"
        } else if delta.x > px(0.) {
            "right"
        } else {
            "left"
        };
        self.dispatch(
            index,
            &format!("mousescroll{direction}action"),
            e.position,
            window,
            cx,
        );
    }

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
        if !effects.writes.is_empty() {
            if self.flags.allow_write {
                crate::persist::save(&self.skin.ini, effects.writes);
            } else {
                eprintln!("File write blocked. Enable --allow-write for trusted skins.");
            }
        }
        if !effects.host.is_empty() {
            self.post(effects.host, window.bounds(), cx);
        }
        if effects.close {
            window.remove_window();
            return;
        }
        for action in effects.window {
            if let Err(error) = self.apply_window(action, window, cx) {
                eprintln!("Window: {error:#}");
            }
        }
        for request in effects.timers {
            self.schedule(request, window, cx);
        }
        for args in effects.open {
            if !self.flags.allow_launch {
                eprintln!("External action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::launch::open(&args, &self.path, cx) {
                eprintln!("Launch: {error:#}");
            }
        }
        if let Some(prompt) = effects.editor
            && let Err(error) = self.begin_edit(*prompt, window, cx)
        {
            eprintln!("InputText: {error:#}");
        }
        if effects.refresh
            && let Err(error) = self.reload(window, cx)
        {
            eprintln!("Refresh: {error:#}");
        }
        self.sync_field_focus(window, cx);
        self.fetch(window, cx);
        if effects.redraw || self.skin.first_layout() {
            if let Err(error) = self.update_layout(window) {
                eprintln!("Layout: {error:#}");
            }
            cx.notify();
        } else {
            self.sync_tooltips(window);
        }
    }
}

pub fn bind(
    element: Div,
    index: Option<usize>,
    button: bool,
    cursor: CursorStyle,
    cx: &mut Context<Widget>,
) -> gpui::Stateful<Div> {
    let button_index = index.filter(|_| button);
    let mut element = element
        .id(("mouse", index.map_or(0, |i| i + 1)))
        .cursor(cursor)
        .when_some(button_index, |d, index| {
            d.on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                    this.button_event(index, ButtonEvent::Move, event.position, window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    this.button_event(index, ButtonEvent::Cancel, event.position, window, cx);
                }),
            )
        })
        .on_hover(cx.listener(move |this, inside: &bool, window, cx| {
            if let Some(index) = button_index {
                let event = if *inside {
                    ButtonEvent::Move
                } else {
                    ButtonEvent::Leave
                };
                this.button_event(index, event, window.mouse_position(), window, cx);
            }
            let event = if *inside {
                "mouseoveraction"
            } else {
                "mouseleaveaction"
            };
            this.dispatch(index, event, window.mouse_position(), window, cx);
        }))
        .on_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            if let Some(index) = button_index
                && e.button == MouseButton::Left
            {
                this.button_event(index, ButtonEvent::Down, e.position, window, cx);
            }
            this.mouse_down(index, e, window, cx);
        }))
        .on_scroll(cx.listener(move |this, e: &ScrollEvent, window, cx| {
            this.scroll(index, e, window, cx);
        }));
    for button in MouseButton::all() {
        element = element.on_mouse_up(
            button,
            cx.listener(move |this, e: &MouseUpEvent, window, cx| {
                if let Some(index) = button_index
                    && e.button == MouseButton::Left
                {
                    this.button_event(index, ButtonEvent::Up, e.position, window, cx);
                }
                this.mouse_up(index, e, window, cx);
            }),
        );
    }
    element
}
