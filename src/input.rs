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
    Bounds, Context, CursorStyle, DispatchPhase, Div, DragMoveEvent, ExternalPaths, FileDropEvent,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection,
    Pixels, Point, ScrollEvent, Window, canvas, div, fill, point, prelude::*, px, rgba, size,
};
pub(crate) use mouse::validate_cursor_name;
pub use mouse::{cursor, cursor_handle, load_cursor_file};
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static DROP_EFFECTS: RefCell<HashMap<isize, u32>> = RefCell::new(HashMap::new());
}

pub fn drop_effect_for_window(hwnd: isize) -> Option<u32> {
    DROP_EFFECTS.with(|effects| effects.borrow().get(&hwnd).copied())
}

fn set_drop_effect(window: &Window, effect: u32) {
    if let Ok(hwnd) = crate::desktop::handle(window) {
        DROP_EFFECTS.with(|effects| {
            effects.borrow_mut().insert(hwnd.0 as isize, effect);
        });
    }
}

pub(crate) fn clear_drop_effect(window: &Window) {
    if let Ok(hwnd) = crate::desktop::handle(window) {
        DROP_EFFECTS.with(|effects| {
            effects.borrow_mut().remove(&(hwnd.0 as isize));
        });
    }
}

#[derive(Default)]
pub struct FileDropState {
    paths: Vec<std::path::PathBuf>,
    active: bool,
}

fn drop_screen(window: &Window, position: Point<Pixels>) -> [i32; 2] {
    let origin = window.bounds().origin;
    let scale = window.scale_factor();
    [
        (f32::from(origin.x + position.x) * scale).round() as i32,
        (f32::from(origin.y + position.y) * scale).round() as i32,
    ]
}

fn scroll_action(event: &ScrollEvent) -> &'static str {
    let delta = event.delta.pixel_delta(px(1.));
    let vertical = if event.modifiers.shift && delta.y == px(0.) {
        delta.x
    } else {
        delta.y
    };
    if vertical > px(0.) {
        "mousescrollupaction"
    } else if vertical < px(0.) {
        "mousescrolldownaction"
    } else if delta.x < px(0.) {
        "mousescrollrightaction"
    } else {
        "mousescrollleftaction"
    }
}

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
    pub(crate) fn logical_point(&self, position: Point<Pixels>) -> Point<Pixels> {
        let zoom = self.presentation.zoom;
        if zoom == 1.0 {
            position
        } else {
            point(
                px(f32::from(position.x) / zoom),
                px(f32::from(position.y) / zoom),
            )
        }
    }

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
        if cx.has_active_drag() {
            return;
        }
        let point = self.logical_point(point);
        let inside = index < self.skin.layers.len()
            && self.skin.hit_test(index, point.x.into(), point.y.into());
        let Some(layer) = self.skin.layers.get_mut(index) else {
            return;
        };
        let meter = &mut layer.meter;
        let Kind::Button(button) = &mut meter.kind else {
            return;
        };
        let x = f32::from(point.x) - meter.x - meter.padding[0];
        let y = f32::from(point.y) - meter.y - meter.padding[1];
        let (changed, execute) = if inside {
            button.pointer(event, x, y)
        } else {
            button.pointer(event, -1., -1.)
        };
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
        if cx.has_active_drag() {
            return;
        }
        if e.button == MouseButton::Left
            && self.skin.measures.has_mouse_drag_action()
            && let Ok(hwnd) = crate::desktop::handle(window)
        {
            // SAFETY: hwnd belongs to the live widget window on this UI thread.
            unsafe {
                windows::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            }
        }
        if e.button == MouseButton::Left && !e.modifiers.control {
            let actions: &[&str] = if e.click_count == 2 {
                &["leftmousedoubleclickaction", "leftmousedownaction"]
            } else {
                &["leftmousedownaction"]
            };
            if let Some(field) =
                mouse::field_at(&self.skin, self.logical_point(e.position), actions)
            {
                cx.stop_propagation();
                if self.skin.focused == Some(field) || e.click_count == 2 {
                    self.field_click(field, e, window, cx);
                }
                return;
            }
            if self.skin.focused.is_some() {
                self.field_command("", crate::bang::TextEdit::Dismiss, window, cx);
            }
        }
        let button = button_name(e.button);
        if e.click_count == 2
            && self.dispatch(
                index,
                &format!("{button}mousedoubleclickaction"),
                e.position,
                window,
                cx,
            )
        {
            return;
        }
        self.dispatch(
            index,
            &format!("{button}mousedownaction"),
            e.position,
            window,
            cx,
        );
    }

    fn mouse_up(
        &mut self,
        index: Option<usize>,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.has_active_drag() {
            return;
        }
        if e.button == MouseButton::Left
            && !e.modifiers.control
            && let Some(field) = mouse::field_at(
                &self.skin,
                self.logical_point(e.position),
                &["leftmouseupaction"],
            )
        {
            cx.stop_propagation();
            self.field_release(field, e.position, window, cx);
            return;
        }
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
        if right && (bypass || (!executed && !self.has_right_click_action(e.position))) {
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
        if cx.has_active_drag() {
            return;
        }
        self.dispatch(index, scroll_action(e), e.position, window, cx);
    }

    fn hover_at(
        &mut self,
        position: Point<Pixels>,
        exited: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cx.has_active_drag() || self.presentation.selected || self.closing {
            return;
        }
        let local = self.logical_point(position);
        let (x, y) = (f32::from(local.x).floor(), f32::from(local.y).floor());
        let at = (!exited && x >= 0. && y >= 0. && x < self.skin.width && y < self.skin.height)
            .then_some((x, y));
        for index in (0..self.skin.layers.len()).rev() {
            if mouse::hover_changed(&mut self.skin, index, at, false) {
                self.dispatch(Some(index), "mouseleaveaction", position, window, cx);
            }
        }
        if self.skin.hovered != at.is_some() {
            self.skin.hovered = at.is_some();
            let action = if self.skin.hovered {
                "mouseoveraction"
            } else {
                "mouseleaveaction"
            };
            self.dispatch(None, action, position, window, cx);
        }
        if at.is_some() {
            for index in (0..self.skin.layers.len()).rev() {
                if mouse::hover_changed(&mut self.skin, index, at, true) {
                    self.dispatch(Some(index), "mouseoveraction", position, window, cx);
                }
            }
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if cx.has_active_drag() {
            return;
        }
        let pressed = crate::desktop::mouse_capture::held_mouse_buttons();
        let events = self
            .skin
            .measures
            .mouse_move_events(&pressed, std::time::Instant::now());
        self.run_mouse_events(events, e.position, window, cx);
    }

    fn mouse_measure_event(
        &mut self,
        event: &str,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if cx.has_active_drag() {
            return false;
        }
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
        if cx.has_active_drag() {
            return false;
        }
        if events.is_empty() {
            return false;
        }
        let position = self.logical_point(position);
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
        if cx.has_active_drag() {
            return false;
        }
        let position = self.logical_point(position);
        let hover = matches!(event, "mouseoveraction" | "mouseleaveaction");
        let target = if hover {
            index
                .and_then(|i| self.skin.layers.get(i))
                .and_then(|layer| {
                    layer
                        .mouse_actions
                        .action(&layer.section.options, event)
                        .map(|raw| (layer, raw))
                })
        } else {
            mouse::action_at(&self.skin, event, position)
        };
        let (name, raw, bounds) = if let Some((layer, raw)) = target {
            (layer.section.name.clone(), raw.to_owned(), layer.bounds())
        } else if hover && index.is_some() {
            return false;
        } else if let Some(raw) = self.skin.mouse_actions.action(&self.skin.config, event) {
            (
                "rainmeter".to_owned(),
                raw.to_owned(),
                [0, 0, self.skin.width as i32, self.skin.height as i32],
            )
        } else {
            return false;
        };
        let command = mouse::expand(&raw, position, bounds);
        if index.is_some() && !hover {
            cx.stop_propagation();
        }
        self.run_action(&name, &command, window, cx);
        true
    }

    fn has_right_click_action(&self, position: Point<Pixels>) -> bool {
        let keys = [
            "rightmouseupaction",
            "rightmousedownaction",
            "rightmousedoubleclickaction",
        ];
        let position = self.logical_point(position);
        let measure = self.skin.measures.has_mouse_action(&[
            "rightmouseupaction",
            "rightmousedownaction",
            "rightmousedoubleclickaction",
            "rightmousedragaction",
        ]);
        measure
            || keys
                .iter()
                .any(|key| mouse::action_at(&self.skin, key, position).is_some())
            || self
                .skin
                .mouse_actions
                .has_action(&self.skin.config, &keys, true)
    }

    pub fn run_action(
        &mut self,
        name: &str,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = {
            let measure = |label: &crate::meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> anyhow::Result<(f32, f32)> {
                Ok(crate::view::measure_text(
                    window, label, text, wrap, accurate,
                ))
            };
            self.skin
                .execute_measured(command, name, self.clock(), Some(&measure))
        };
        match result {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("[{name}] action: {error:#}"),
        }
    }

    fn file_drop_move(
        &mut self,
        paths: &[std::path::PathBuf],
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing {
            return;
        }
        let enter_only = !self.input.file_drop.active;
        self.input.file_drop.active = true;
        self.input.file_drop.paths.clear();
        self.input.file_drop.paths.extend_from_slice(paths);
        let local = self.logical_point(position);
        let local = [f32::from(local.x), f32::from(local.y)];
        let screen = drop_screen(window, position);
        if let Ok(effect) = self.skin.dragdrop_effect(local) {
            set_drop_effect(window, effect);
        }
        let result = {
            let measure = |label: &crate::meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> anyhow::Result<(f32, f32)> {
                Ok(crate::view::measure_text(
                    window, label, text, wrap, accurate,
                ))
            };
            self.skin.dragdrop_move_measured(
                paths,
                local,
                screen,
                enter_only,
                self.clock(),
                Some(&measure),
            )
        };
        match result {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("DragDrop: {error:#}"),
        }
    }

    fn file_drop_submit(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        clear_drop_effect(window);
        if !self.input.file_drop.active {
            return;
        }
        if !cx.has_active_drag() {
            self.file_drop_exit(window, cx);
            return;
        }
        let paths = std::mem::take(&mut self.input.file_drop.paths);
        self.input.file_drop.active = false;
        cx.stop_propagation();
        if self.closing {
            return;
        }
        let local = self.logical_point(position);
        let local = [f32::from(local.x), f32::from(local.y)];
        let screen = drop_screen(window, position);
        let result = {
            let measure = |label: &crate::meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> anyhow::Result<(f32, f32)> {
                Ok(crate::view::measure_text(
                    window, label, text, wrap, accurate,
                ))
            };
            self.skin
                .dragdrop_drop_measured(&paths, local, screen, self.clock(), Some(&measure))
        };
        match result {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("DragDrop: {error:#}"),
        }
    }

    pub(crate) fn file_drop_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        clear_drop_effect(window);
        if !self.input.file_drop.active {
            return;
        }
        let paths = std::mem::take(&mut self.input.file_drop.paths);
        self.input.file_drop.active = false;
        if self.closing {
            return;
        }
        let result = {
            let measure = |label: &crate::meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> anyhow::Result<(f32, f32)> {
                Ok(crate::view::measure_text(
                    window, label, text, wrap, accurate,
                ))
            };
            self.skin
                .dragdrop_leave_measured(&paths, self.clock(), Some(&measure))
        };
        match result {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("DragDrop: {error:#}"),
        }
    }

    fn selection_mouse_down(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if e.button == MouseButton::Left && e.modifiers.control && e.modifiers.alt {
            self.input.selection_pending = true;
            cx.stop_propagation();
            return true;
        }
        self.input.selection_pending = false;
        if !crate::desktop::selection::is_selected(cx, &self.path)
            && crate::desktop::selection::deselect_all(cx)
        {
            crate::desktop::selection::refresh_windows(cx);
        }
        false
    }

    fn selection_mouse_up(
        &mut self,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if e.button == MouseButton::Left && e.modifiers.control && e.modifiers.alt {
            self.input.selection_pending = false;
            self.select_with_group(window, cx);
            cx.stop_propagation();
            return true;
        }
        if e.button == MouseButton::Left {
            self.input.selection_pending = false;
        }
        false
    }

    fn select_with_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.editor.is_some() {
            self.dismiss_editor(window, cx);
        }
        crate::desktop::selection::select_with_group(cx, &self.path, &self.skin.drag_groups);
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
        crate::desktop::selection::refresh_windows(cx);
        cx.notify();
    }

    fn deselect_self(&mut self, cx: &mut Context<Self>) {
        crate::desktop::selection::deselect(cx, &self.path);
        crate::desktop::selection::refresh_windows(cx);
        cx.notify();
    }

    fn selection_overlay_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.button != MouseButton::Left {
            return;
        }
        if e.modifiers.control && e.modifiers.alt {
            self.input.selection_pending = true;
            return;
        }
        self.input.selection_pending = false;
        let Ok(hwnd) = crate::desktop::handle(window) else {
            return;
        };
        self.input.selection_drag = crate::desktop::selection::Drag::begin(cx, hwnd.0 as isize);
    }

    fn finish_selection_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.input.selection_drag.take() {
            drag.update();
            crate::desktop::selection::persist(cx);
            cx.notify();
        }
    }

    fn selection_overlay_move(
        &mut self,
        e: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.pressed_button != Some(MouseButton::Left) {
            self.finish_selection_drag(cx);
            return;
        }
        if let Some(drag) = &self.input.selection_drag
            && drag.update()
        {
            cx.notify();
        }
    }

    fn selection_overlay_up(
        &mut self,
        e: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.button == MouseButton::Left {
            if e.modifiers.control && e.modifiers.alt {
                self.input.selection_pending = false;
                self.input.selection_drag = None;
                self.deselect_self(cx);
            } else {
                self.input.selection_pending = false;
                self.finish_selection_drag(cx);
            }
        } else if e.button == MouseButton::Right {
            crate::desktop::menu::show_skin_menu(
                self,
                crate::desktop::menu::Kind::Selection,
                window,
                cx,
            );
        }
    }

    pub(crate) fn selection_key(
        &mut self,
        e: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !crate::desktop::selection::is_selected(cx, &self.path) {
            return;
        }
        let delta = if e.keystroke.modifiers.control { 10 } else { 1 };
        let (dx, dy) = match e.keystroke.key.as_str() {
            "left" => (-delta, 0),
            "right" => (delta, 0),
            "up" => (0, -delta),
            "down" => (0, delta),
            _ => return,
        };
        if crate::desktop::selection::nudge(cx, dx, dy) {
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub(crate) fn selection_overlay(&self, cx: &mut Context<Self>) -> Div {
        let color = self.skin.selected_color;
        let fill_color = with_alpha(color, 80);
        let dash_color = with_alpha(color, 240);
        let alternate = 0x000000F0;
        let down = cx.listener(Widget::selection_overlay_down);
        let moved = cx.listener(Widget::selection_overlay_move);
        let up = cx.listener(Widget::selection_overlay_up);
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .cursor(CursorStyle::Arrow)
            .bg(rgba(fill_color))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        paint_selection_overlay(bounds, window, dash_color, alternate);
                        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                down(e, window, cx);
                                cx.stop_propagation();
                            }
                        });
                        window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                moved(e, window, cx);
                                cx.stop_propagation();
                            }
                        });
                        window.on_mouse_event(move |e: &MouseUpEvent, phase, window, cx| {
                            if phase == DispatchPhase::Capture {
                                up(e, window, cx);
                                cx.stop_propagation();
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}

fn with_alpha(color: u32, alpha: u8) -> u32 {
    (color & 0xffff_ff00) | u32::from(alpha)
}

fn paint_selection_overlay(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    dash_color: u32,
    alternate: u32,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0. || height <= 0. {
        return;
    }
    let dash = 6_f32;
    let thickness = 2_f32.min(width).min(height);
    let mut index = 0usize;
    let mut offset = 0_f32;
    while offset < width {
        let length = (width - offset).min(dash);
        let color = if index.is_multiple_of(2) {
            dash_color
        } else {
            alternate
        };
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(offset), px(0.)),
                size(px(length), px(thickness)),
            ),
            rgba(color),
        ));
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(offset), px(height - thickness)),
                size(px(length), px(thickness)),
            ),
            rgba(color),
        ));
        offset += dash;
        index += 1;
    }
    index = 0;
    offset = 0_f32;
    while offset < height {
        let length = (height - offset).min(dash);
        let color = if index.is_multiple_of(2) {
            dash_color
        } else {
            alternate
        };
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(0.), px(offset)),
                size(px(thickness), px(length)),
            ),
            rgba(color),
        ));
        window.paint_quad(fill(
            Bounds::new(
                bounds.origin + point(px(width - thickness), px(offset)),
                size(px(thickness), px(length)),
            ),
            rgba(color),
        ));
        offset += dash;
        index += 1;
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
            .on_hover(cx.listener(move |this, inside: &bool, window, cx| {
                let event = if *inside {
                    ButtonEvent::Move
                } else {
                    ButtonEvent::Leave
                };
                this.button_event(index, event, window.mouse_position(), window, cx);
            }))
        })
        .on_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, window, cx| {
            if this.selection_mouse_down(e, cx) {
                return;
            }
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
                if this.selection_mouse_up(e, window, cx) {
                    return;
                }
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

pub fn bind_pointer_events(
    element: gpui::Stateful<Div>,
    has_mouse: bool,
    cx: &mut Context<Widget>,
) -> gpui::Stateful<Div> {
    let moved = cx.listener(move |this, e: &MouseMoveEvent, window, cx| {
        this.hover_at(e.position, false, window, cx);
        if has_mouse {
            this.mouse_move(e, window, cx);
        }
    });
    let exited = cx.listener(|this, e: &gpui::MouseExitEvent, window, cx| {
        this.hover_at(e.position, true, window, cx);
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
        this.mouse_measure_event(scroll_action(e), e.position, window, cx);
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
                window.on_mouse_event(move |e: &gpui::MouseExitEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        exited(e, window, cx);
                    }
                });
                if !has_mouse {
                    return;
                }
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

pub fn bind_file_drop(
    element: gpui::Stateful<Div>,
    cx: &mut Context<Widget>,
) -> gpui::Stateful<Div> {
    let moved = cx.listener(|this, event: &DragMoveEvent<ExternalPaths>, window, cx| {
        let paths = event.drag(cx).paths().to_vec();
        this.file_drop_move(&paths, event.event.position, window, cx);
    });
    let submitted = cx.listener(|this, event: &MouseUpEvent, window, cx| {
        if event.button == MouseButton::Left {
            this.file_drop_submit(event.position, window, cx);
        }
    });
    let exited = cx.listener(|this, event: &FileDropEvent, window, cx| {
        if matches!(event, FileDropEvent::Exited | FileDropEvent::Ended) {
            this.file_drop_exit(window, cx);
        }
    });
    element.on_drag_move::<ExternalPaths>(moved).child(
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &FileDropEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        exited(event, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        submitted(event, window, cx);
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
    element
        .id("skin-menu")
        .on_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _window, cx| {
            this.selection_mouse_down(e, cx);
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, e: &MouseUpEvent, window, cx| {
                this.selection_mouse_up(e, window, cx);
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(|this, e: &MouseUpEvent, window, cx| {
                if cx.has_active_drag() {
                    return;
                }
                if !e.modifiers.control && this.has_right_click_action(e.position) {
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
