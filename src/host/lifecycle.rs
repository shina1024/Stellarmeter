use crate::{Widget, runtime::WindowEvent};
use gpui::{AppContext, Context, Window};

impl Widget {
    fn external_effects(
        &self,
        effects: &mut crate::runtime::Effects,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !effects.writes.is_empty() {
            if self.flags.allow_write {
                crate::persist::save(&self.skin.ini, std::mem::take(&mut effects.writes));
            } else {
                eprintln!("File write blocked. Enable --allow-write for trusted skins.");
            }
        }
        if let Some(text) = effects.clipboard.take() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
        if let Some(request) = effects.wallpaper.take() {
            if !self.flags.allow_write {
                eprintln!("Wallpaper action blocked. Enable --allow-write for trusted skins.");
            } else if let Err(error) = crate::desktop::wallpaper::apply(&request) {
                eprintln!("SetWallpaper: {error:#}");
            }
        }
        if !effects.host.is_empty() {
            self.post(std::mem::take(&mut effects.host), window, cx);
        }
        for args in effects.open.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("External action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::launch::open(&args, &self.path, cx) {
                eprintln!("Launch: {error:#}");
            }
        }
        for command in effects.sounds.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("Sound action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::desktop::sound::execute(command) {
                eprintln!("Play: {error:#}");
            }
        }
        for path in effects.properties.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("External action blocked. Enable --allow-launch for trusted skins.");
            } else {
                let path = match crate::launch::resolve(&path, &self.path) {
                    Ok(path) => path,
                    Err(error) => {
                        eprintln!("Properties: {error:#}");
                        continue;
                    }
                };
                cx.background_spawn(async move {
                    if let Err(error) = crate::launch::properties(&path) {
                        eprintln!("Properties: {error:#}");
                    }
                })
                .detach();
            }
        }
        for path in effects.context_menus.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("External action blocked. Enable --allow-launch for trusted skins.");
            } else {
                let path = match crate::launch::resolve(&path, &self.path) {
                    Ok(path) => path,
                    Err(error) => {
                        eprintln!("ContextMenu: {error:#}");
                        continue;
                    }
                };
                let Ok(hwnd) = crate::desktop::handle(window) else {
                    continue;
                };
                let Ok(area) = crate::desktop::bounds(window) else {
                    continue;
                };
                cx.spawn(async move |_, _| {
                    if let Err(error) = crate::launch::context_menu(&path, hwnd, area) {
                        eprintln!("ContextMenu: {error:#}");
                    }
                })
                .detach();
            }
        }
        for key in effects.keys.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("Key action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::desktop::keys::send(key) {
                eprintln!("SendKey: {error:#}");
            }
        }
        for request in effects.window_messages.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("Window message blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = request.send() {
                eprintln!("WindowMessage: {error:#}");
            }
        }
        for command in effects.udisk.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("UDisk action blocked. Enable --allow-launch for trusted skins.");
            } else if command.background {
                cx.background_spawn(async move {
                    if let Err(error) = command.execute() {
                        eprintln!("UDisk: {error:#}");
                    }
                })
                .detach();
            } else if let Err(error) = command.execute() {
                eprintln!("UDisk: {error:#}");
            }
        }
        for command in effects.recycle.drain(..) {
            if !self.flags.allow_launch {
                eprintln!("Recycle Bin action blocked. Enable --allow-launch for trusted skins.");
            } else if let Err(error) = crate::recycle::execute(command, &self.path, cx) {
                eprintln!("RecycleManager: {error:#}");
            }
        }
    }
    pub fn apply_effects(
        &mut self,
        mut effects: crate::runtime::Effects,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.external_effects(&mut effects, window, cx);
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
        for action in effects.window {
            if let Err(error) = self.apply_window(action, window, cx) {
                eprintln!("Window: {error:#}");
            }
        }
        if let Some(change) = effects.force_visible.take() {
            self.apply_visibility_change(change, window, cx);
        }
        for request in effects.timers {
            self.schedule(request, window, cx);
        }
        self.apply_mouse_capture(std::mem::take(&mut effects.mouse_capture), window, cx);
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
        if let Some(kind) = effects.context_menu {
            crate::desktop::menu::show_skin_menu(self, kind, window, cx);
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

    fn apply_visibility_change(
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
        self.timer = None;
        self.hotkeys = None;
        self.timers.clear();
        self.close_editor_silent(window, cx);
        self.jobs.clear();
        self.fields = Default::default();
        self.tooltips = Default::default();
        self.mouse_capture = None;
        self.selection_drag = None;
        self.selection_pending = false;
        crate::input::clear_drop_effect(window);
        self.file_drop = Default::default();
        self.pings.clear();
        self.runs.clear();
        self.skin.measures.stop_runs();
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
