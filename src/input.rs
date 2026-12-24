mod capture;
mod mouse;
pub use capture::ActiveMouseCapture;
pub mod shape;
use crate::{
    Widget,
    ini::Options,
    meter::{ButtonEvent, Kind},
};
use gpui::{
    Context, CursorStyle, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, NavigationDirection, Pixels, Point, ScrollEvent, Window, canvas, prelude::*, px,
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
            && self.skin.measures.has_mouse_drag_action()
            && let Ok(hwnd) = crate::desktop::handle(window)
        {
            // SAFETY: hwnd belongs to the live widget window on this UI thread.
            unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
        }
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
        let right = e.button == MouseButton::Right;
        let bypass = right && e.modifiers.control;
        let executed = if bypass {
            false
        } else {
            self.dispatch(
                index,
                &format!("{}mouseupaction", button_name(e.button)),
                e.position,
                window,
                cx,
            )
        };
        if right && (bypass || (!executed && !self.has_right_click_action(index))) {
            cx.stop_propagation();
            crate::desktop::menu::show_skin_menu(
                self,
                crate::desktop::menu::Kind::Skin,
                window,
                cx,
            );
        }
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

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = e.pressed_button.map(button_name);
        let events = self
            .skin
            .measures
            .mouse_move_events(pressed, std::time::Instant::now());
        self.run_mouse_events(events, e.position, window, cx);
    }

    fn mouse_measure_event(
        &mut self,
        event: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let events = self.skin.measures.mouse_events(event);
        self.run_mouse_events(events, position, window, cx)
    }

    fn run_mouse_events(
        &mut self,
        events: Vec<crate::measure::MouseEvent>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if events.is_empty() {
            return false;
        }
        let origin = window.bounds().origin;
        let bounds = [0, 0, self.skin.width as i32, self.skin.height as i32];
        for event in events {
            let command = mouse::expand_mouse(
                &event.action,
                position,
                origin,
                bounds,
                event.relative_to_skin,
            );
            self.run_action(&event.name, &command, window, cx);
        }
        true
    }

    fn dispatch(
        &mut self,
        index: Option<usize>,
        event: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
                return false;
            } else {
                (
                    "rainmeter",
                    &self.skin.config,
                    [0, 0, self.skin.width as i32, self.skin.height as i32],
                )
            };
        let Some(raw) = options.get(event).filter(|s| !s.is_empty()) else {
            return false;
        };
        let command = mouse::expand(raw, position, bounds);
        let name = name.to_owned();
        if index.is_some() && !hover {
            cx.stop_propagation();
        }
        self.run_action(&name, &command, window, cx);
        true
    }

    fn has_right_click_action(&self, index: Option<usize>) -> bool {
        let has = |options: &Options| {
            [
                "rightmouseupaction",
                "rightmousedownaction",
                "rightmousedoubleclickaction",
            ]
            .iter()
            .any(|key| options.get(*key).is_some_and(|value| !value.is_empty()))
        };
        let measure = self.skin.measures.has_mouse_action(&[
            "rightmouseupaction",
            "rightmousedownaction",
            "rightmousedoubleclickaction",
            "rightmousedragaction",
        ]);
        measure
            || index
                .and_then(|index| self.skin.layers.get(index))
                .is_some_and(|layer| has(&layer.section.options))
            || has(&self.skin.config)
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

pub fn bind_mouse_measure(
    element: gpui::Stateful<Div>,
    cx: &mut Context<Widget>,
) -> gpui::Stateful<Div> {
    let moved = cx.listener(|this, e: &MouseMoveEvent, window, cx| {
        this.mouse_move(e, window, cx);
    });
    let down = cx.listener(|this, e: &MouseDownEvent, window, cx| {
        let button = button_name(e.button);
        let event = if e.click_count == 2 {
            format!("{button}mousedoubleclickaction")
        } else {
            format!("{button}mousedownaction")
        };
        this.mouse_measure_event(&event, e.position, window, cx);
    });
    let up = cx.listener(|this, e: &MouseUpEvent, window, cx| {
        if e.button == MouseButton::Right && e.modifiers.control {
            return;
        }
        this.mouse_measure_event(
            &format!("{}mouseupaction", button_name(e.button)),
            e.position,
            window,
            cx,
        );
    });
    let scrolled = cx.listener(|this, e: &ScrollEvent, window, cx| {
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
        this.mouse_measure_event(
            &format!("mousescroll{direction}action"),
            e.position,
            window,
            cx,
        );
    });
    element.child(
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        moved(e, window, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        down(e, window, cx);
                    }
                });
                window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        up(e, window, cx);
                    }
                });
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        scrolled(e, window, cx);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full(),
    )
}

pub fn bind_context(element: Div, cx: &mut Context<Widget>) -> gpui::Stateful<Div> {
    element.id("skin-menu").on_mouse_up(
        MouseButton::Right,
        cx.listener(|this, e: &MouseUpEvent, window, cx| {
            if !e.modifiers.control && this.has_right_click_action(None) {
                return;
            }
            cx.stop_propagation();
            crate::desktop::menu::show_skin_menu(
                this,
                crate::desktop::menu::Kind::Skin,
                window,
                cx,
            );
        }),
    )
}
