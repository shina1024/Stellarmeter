use crate::{Widget, runtime::WindowEvent};
use gpui::{Context, Window};

impl Widget {
    pub fn apply_effects(
        &mut self,
        mut effects: crate::runtime::Effects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_effects(&mut effects, window, cx);
        if self.closing {
            return;
        }
        if effects.close {
            self.close(window, cx);
            return;
        }
        if let Err(error) = self
            .presentation
            .sync_blur(window, self.skin.measures.window_blur())
        {
            eprintln!("FrostedGlass: {error:#}");
        }
        if let Some(prompt) = effects.editor
            && let Err(error) = self.begin_edit(*prompt, window, cx)
        {
            eprintln!("InputText: {error:#}");
        }
        self.cancel_inactive_mouse_capture();
        if effects.refresh
            && let Err(error) = self.reload(window, cx)
        {
            eprintln!("Refresh: {error:#}");
        }
        if effects.restart_timer {
            self.start_timer(window, cx);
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

    pub(super) fn window_event(
        &mut self,
        event: WindowEvent,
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
                .window_event_measured(event, self.clock(), Some(&measure))
        };
        match result {
            Ok(effects) => self.apply_effects(effects, window, cx),
            Err(error) => eprintln!("[{}] {event:?}: {error:#}", self.path.display()),
        }
    }

    pub(super) fn visibility_changed(
        &mut self,
        state: crate::skin::Visibility,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.closing || !self.skin.initialized {
            return;
        }
        let change = self.skin.set_visibility(state);
        self.apply_visibility_change(change, window, cx);
    }

    pub(super) fn apply_visibility_change(
        &mut self,
        change: crate::skin::VisibilityChange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if change.resume {
            self.refresh(window, cx);
        }
        if change.shown {
            cx.notify();
        }
        if change.action && !self.closing {
            self.window_event(WindowEvent::VisibilityChanged, window, cx);
        }
    }

    pub(super) fn activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        if self.closing || !self.skin.initialized || self.active == active {
            return;
        }
        self.active = active;
        if !active {
            self.file_drop_exit(window, cx);
            self.cancel_buttons(cx);
            if crate::desktop::selection::is_selected(cx, &self.path)
                && !crate::desktop::selection::ctrl_alt_down()
                && !crate::desktop::selection::foreground_is_selected(cx)
                && crate::desktop::selection::deselect_all(cx)
            {
                crate::desktop::selection::refresh_windows(cx);
            }
        }
        self.window_event(
            if active {
                WindowEvent::Focus
            } else {
                WindowEvent::Unfocus
            },
            window,
            cx,
        );
    }

    pub(super) fn unload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        self.closing = true;
        self.reset_sessions(window, cx);
        self.rendering.textures.sync(Vec::new(), window);
        if self.skin.initialized {
            self.window_event(WindowEvent::Close, window, cx);
        }
        self.skin.measures.stop_runs();
        if let Ok(hwnd) = crate::desktop::handle(window) {
            crate::desktop::unregister_window(hwnd);
        }
        crate::desktop::selection::unregister(cx, &self.path);
        crate::desktop::selection::refresh_windows(cx);
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unload(window, cx);
        window.remove_window();
    }
}
