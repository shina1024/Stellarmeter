use super::{Manager, Tab, TextTarget};
use crate::{Widget, config, gamemode, host, layout};
use anyhow::Result;
use gpui::{
    ClipboardItem, Context, KeyDownEvent, PathPromptOptions, Pixels, Point, ScrollStrategy, Window,
    point, px,
};
use std::{
    path::Path,
    sync::mpsc::{TryRecvError, channel},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::EnableWindow,
            WindowsAndMessaging::{
                IDOK, MB_DEFBUTTON1, MB_ICONQUESTION, MB_OKCANCEL, MB_RTLREADING, MB_TOPMOST,
                MessageBoxW,
            },
        },
    },
    core::PCWSTR,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    All,
    Active,
    List,
    Folder,
    Scan,
    Reload,
    Toggle,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

impl Manager {
    pub(super) fn refresh_tab(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Skins => {}
            Tab::Layouts => {
                self.refresh_layouts();
            }
            Tab::GameMode => {
                self.refresh_layouts();
                self.game = gamemode::Settings::load();
                self.game_error = None;
            }
            Tab::Settings => {
                self.settings = config::GlobalSettings::load();
                self.settings_zoom = self.settings.default_zoom.to_string();
                self.settings_editor = self.settings.config_editor.clone();
                self.settings_error = None;
                self.settings_notice = None;
            }
        }
        cx.notify();
    }

    pub(super) fn switch_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.commit_text(cx);
        self.tab = tab;
        self.keyboard = None;
        self.refresh_tab(cx);
        window.focus(&self.focus, cx);
    }

    fn refresh_layouts(&mut self) {
        let previous = self
            .selected_layout
            .and_then(|index| self.layouts.get(index))
            .cloned();
        self.layouts = layout::list();
        self.selected_layout = previous
            .and_then(|name| {
                self.layouts
                    .iter()
                    .position(|layout| layout.eq_ignore_ascii_case(&name))
            })
            .or_else(|| (!self.layouts.is_empty()).then_some(0));
        self.layout_confirm_delete = None;
        self.layout_confirm_overwrite = None;
        self.layout_error = None;
    }

    pub(super) fn select_layout(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected_layout = Some(index);
        self.layout_confirm_delete = None;
        self.layout_error = None;
        cx.notify();
    }

    pub(super) fn load_selected_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let Some(name) = self
            .selected_layout
            .and_then(|index| self.layouts.get(index))
            .cloned()
        else {
            return;
        };
        let fallback = self.sources.first().map(|source| source.directory.clone());
        match host::load_layout(&name, Some(self.flags), fallback.as_deref(), cx) {
            Ok(()) => self.layout_error = None,
            Err(error) => self.layout_error = Some(format!("{error:#}")),
        }
        self.sync(window, cx);
    }

    pub(super) fn edit_selected_layout(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let Some(name) = self
            .selected_layout
            .and_then(|index| self.layouts.get(index))
            .cloned()
        else {
            return;
        };
        match layout::path(&name) {
            Ok(path) => crate::launch::open_editor(&path),
            Err(error) => self.layout_error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    pub(super) fn request_delete_layout(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.layout_confirm_delete = self
            .selected_layout
            .and_then(|index| self.layouts.get(index))
            .cloned();
        cx.notify();
    }

    pub(super) fn cancel_delete_layout(&mut self, cx: &mut Context<Self>) {
        self.layout_confirm_delete = None;
        cx.notify();
    }

    pub(super) fn confirm_delete_layout(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let Some(name) = self.layout_confirm_delete.take() else {
            return;
        };
        match layout::delete(&name) {
            Ok(()) => {
                self.refresh_layouts();
                if let Err(error) = gamemode::update(gamemode::Settings::load(), cx) {
                    eprintln!("GameMode validation: {error:#}");
                }
            }
            Err(error) => self.layout_error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    pub(super) fn request_save_layout(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let name = self.field_text(TextTarget::LayoutName);
        if name.is_empty() || name.eq_ignore_ascii_case("@Backup") {
            self.layout_error = Some(crate::language::text(
                crate::language::id::LAYOUT_NAME_REQUIRED,
            ));
            cx.notify();
            return;
        }
        if layout::exists(&name) {
            self.layout_confirm_overwrite = Some(name);
            self.layout_error = None;
            cx.notify();
            return;
        }
        self.save_layout_now(cx);
    }

    pub(super) fn cancel_overwrite_layout(&mut self, cx: &mut Context<Self>) {
        self.layout_confirm_overwrite = None;
        cx.notify();
    }

    pub(super) fn confirm_overwrite_layout(&mut self, cx: &mut Context<Self>) {
        let Some(name) = self.layout_confirm_overwrite.take() else {
            return;
        };
        self.layout_name = name;
        self.save_layout_now(cx);
    }

    fn save_layout_now(&mut self, cx: &mut Context<Self>) {
        let name = self.field_text(TextTarget::LayoutName);
        let active = host::active_layout(cx);
        let unused = self.unused_configs(&active.skins);
        let skin_path = active
            .library
            .clone()
            .or_else(|| self.sources.first().map(|source| source.directory.clone()))
            .or_else(config::default_skin_path);
        let options = layout::SaveOptions {
            empty: self.layout_empty,
            exclude_unused: self.layout_exclude_unused,
            include_wallpaper: self.layout_include_wallpaper,
        };
        match layout::save(&name, skin_path.as_deref(), &active.skins, &unused, options) {
            Ok(_) => {
                self.refresh_layouts();
                self.selected_layout = self
                    .layouts
                    .iter()
                    .position(|layout| layout.eq_ignore_ascii_case(&name));
                self.layout_error = None;
            }
            Err(error) => self.layout_error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    fn unused_configs(&self, active: &[layout::SkinEntry]) -> Vec<String> {
        let active = active
            .iter()
            .map(|entry| entry.config.to_lowercase())
            .collect::<Vec<_>>();
        let mut configs = Vec::new();
        for entry in &self.entries {
            let Some(parent) = Path::new(&entry.relative).parent() else {
                continue;
            };
            if parent.as_os_str().is_empty() {
                continue;
            }
            let config = parent.to_string_lossy().into_owned();
            if !active.iter().any(|name| name == &config.to_lowercase()) {
                configs.push(config);
            }
        }
        configs
    }

    pub(super) fn toggle_game_fullscreen(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.game.full_screen = !self.game.full_screen;
        self.apply_game(cx);
    }

    pub(super) fn toggle_game_process_list(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.game.process_list_mode = !self.game.process_list_mode;
        self.apply_game(cx);
    }

    pub(super) fn cycle_game_action(&mut self, on_start: bool, delta: i32, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let mut choices = vec![String::new()];
        choices.extend(layout::list());
        let current = if on_start {
            &self.game.on_start
        } else {
            &self.game.on_stop
        };
        let index = choices
            .iter()
            .position(|choice| choice.eq_ignore_ascii_case(current))
            .unwrap_or(0) as i32;
        let next = (index + delta).rem_euclid(choices.len() as i32) as usize;
        if on_start {
            self.game.on_start = choices[next].clone();
        } else {
            self.game.on_stop = choices[next].clone();
        }
        self.apply_game(cx);
    }

    pub(super) fn apply_game(&mut self, cx: &mut Context<Self>) {
        match gamemode::update(self.game.clone(), cx) {
            Ok(()) => {
                self.game = gamemode::Settings::load();
                self.game_error = None;
            }
            Err(error) => self.game_error = Some(format!("{error:#}")),
        }
        cx.notify();
    }

    pub(super) fn toggle_settings_force(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.settings.force_default_zoom = !self.settings.force_default_zoom;
        self.apply_settings(true, cx);
    }

    pub(super) fn toggle_settings_dragging(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.settings.disable_dragging = !self.settings.disable_dragging;
        self.apply_settings(false, cx);
    }

    pub(super) fn toggle_settings_auto_update(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.settings.disable_auto_update = !self.settings.disable_auto_update;
        self.apply_settings(false, cx);
    }

    pub(super) fn toggle_settings_tray(&mut self, cx: &mut Context<Self>) {
        self.commit_text(cx);
        self.settings.tray_icon = !self.settings.tray_icon;
        self.apply_settings(false, cx);
    }

    pub(super) fn toggle_settings_hardware(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let previous = self.settings.hardware_acceleration;
        self.settings.hardware_acceleration = !previous;
        if let Err(error) = self.settings.save() {
            self.settings.hardware_acceleration = previous;
            self.settings_error = Some(format!("{error:#}"));
            self.settings_notice = None;
            cx.notify();
            return;
        }
        let message = wide(&crate::language::text(crate::language::id::RESTART_CONFIRM));
        let caption = wide(&crate::language::text(
            crate::language::id::MANAGE_RAINMETER,
        ));
        let owner = crate::desktop::handle(window)
            .ok()
            .map(|hwnd| hwnd.0 as isize);
        if let Some(owner) = owner {
            // SAFETY: owner is the live manager window and disabling it keeps the prompt modal.
            unsafe {
                let _ = EnableWindow(HWND(owner as *mut _), false);
            }
        }
        let (sender, receiver) = channel();
        std::thread::spawn(move || {
            let flags = MB_ICONQUESTION
                | MB_OKCANCEL
                | MB_DEFBUTTON1
                | MB_TOPMOST
                | if crate::language::is_rtl() {
                    MB_RTLREADING
                } else {
                    windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_STYLE(0)
                };
            // SAFETY: message and caption are NUL-terminated and remain live until the dialog closes.
            let result = unsafe {
                MessageBoxW(
                    None,
                    PCWSTR(message.as_ptr()),
                    PCWSTR(caption.as_ptr()),
                    flags,
                )
            };
            let _ = sender.send(result.0);
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = loop {
                match receiver.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                    }
                    Err(TryRecvError::Disconnected) => break 0,
                }
            };
            let _ = this.update_in(cx, |this, _, cx| {
                if let Some(owner) = owner {
                    // SAFETY: owner is the manager window disabled above and still live here.
                    unsafe {
                        let _ = EnableWindow(HWND(owner as *mut _), true);
                    }
                }
                if result == IDOK.0 {
                    if let Err(error) = host::restart_app() {
                        this.settings.hardware_acceleration = previous;
                        let _ = this.settings.save();
                        this.settings_error = Some(format!("{error:#}"));
                        this.settings_notice = None;
                        cx.notify();
                        return;
                    }
                    cx.defer(host::quit);
                    return;
                }
                this.settings.hardware_acceleration = previous;
                let _ = this.settings.save();
                this.settings_error = None;
                this.settings_notice = None;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn choose_settings_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let Ok(owner) = crate::desktop::handle(window) else {
            return;
        };
        let current = self.settings.ui_theme;
        cx.spawn_in(window, async move |this, cx| {
            let chosen = crate::desktop::menu::choose_theme(owner.0 as isize, u32::from(current));
            if let Some(theme) = chosen {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.settings.ui_theme = theme as u8;
                    this.apply_settings(false, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn choose_settings_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let languages = crate::language::available();
        let Ok(owner) = crate::desktop::handle(window) else {
            return;
        };
        let current = crate::language::lcid();
        cx.spawn_in(window, async move |this, cx| {
            let chosen =
                crate::desktop::menu::choose_language(owner.0 as isize, current, &languages);
            if let Some(lcid) = chosen {
                let _ = this.update_in(cx, |this, _, cx| {
                    this.settings.language = lcid.to_string();
                    this.apply_settings(false, cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn browse_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_text(cx);
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(crate::language::text(crate::language::id::CHOOSE_EDITOR).into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = selection.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(path) = paths.pop() {
                            this.settings_editor = path.to_string_lossy().into_owned();
                            this.settings.config_editor = this.settings_editor.clone();
                            this.apply_settings(false, cx);
                        }
                    }
                    Ok(Err(error)) => this.settings_error = Some(format!("{error:#}")),
                    _ => {}
                }
                window.focus(&this.focus, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn apply_settings(&mut self, refresh_zoom: bool, cx: &mut Context<Self>) {
        match self.settings.save() {
            Ok(()) => {
                config::set_disable_dragging(self.settings.disable_dragging);
                host::refresh_config_editor(cx);
                crate::tray::set_enabled(self.settings.tray_icon);
                let rtl = crate::language::is_rtl();
                crate::language::refresh();
                if rtl != crate::language::is_rtl() {
                    let sources = self.sources.clone();
                    let flags = self.flags;
                    let tab = self.tab;
                    cx.defer(move |cx| {
                        crate::manager::reopen_for_language(sources, flags, tab, cx);
                        crate::debug::reopen_for_language(cx);
                    });
                } else {
                    crate::manager::refresh_language(cx);
                    crate::debug::refresh_language(cx);
                }
                if crate::theme::refresh(cx) {
                    crate::debug::refresh(cx);
                    crate::manager::apply_theme(cx);
                    crate::debug::apply_theme(cx);
                }
                if refresh_zoom {
                    host::refresh_zoom_settings(cx);
                }
                self.settings_error = None;
                self.settings_notice = Some(crate::language::text(crate::language::id::SAVED));
            }
            Err(error) => {
                self.settings_error = Some(format!("{error:#}"));
                self.settings_notice = None;
            }
        }
        cx.notify();
    }

    pub(super) fn enabled(&self, control: Control) -> bool {
        match control {
            Control::Scan | Control::Folder => !self.scanning,
            Control::List => !self.visible.is_empty(),
            Control::All | Control::Active => !self.entries.is_empty(),
            Control::Reload => self.current().is_some(),
            Control::Toggle => self
                .current()
                .is_some_and(|e| self.active.contains_key(&e.path) || self.preview.is_some()),
        }
    }

    pub(super) fn action(&mut self, control: Control, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled(control) {
            return;
        }
        match control {
            Control::All | Control::Active => {
                self.scan_error = None;
                self.only_active = control == Control::Active;
                self.sync(window, cx);
                self.reveal();
            }
            Control::Scan => self.scan(None, window, cx),
            Control::Folder => self.pick_folder(window, cx),
            Control::List | Control::Toggle => {
                if !self.enabled(Control::Toggle) {
                    return;
                }
                if let Err(error) = self.toggle(window, cx) {
                    self.error = Some(format!("{error:#}"));
                }
                self.sync(window, cx);
            }
            Control::Reload => {
                self.preview_selected(window, cx);
                if self.error.is_none()
                    && let Some(active) = self
                        .current()
                        .and_then(|e| self.active.get(&e.path))
                        .copied()
                    && let Err(error) = active.update(cx, Widget::reload).and_then(|r| r)
                {
                    self.error = Some(format!("{error:#}"));
                }
                self.sync(window, cx);
            }
        }
        cx.notify();
    }

    fn pick_folder(&self, window: &Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(crate::language::text(crate::language::id::ADD_FOLDER).into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = selection.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(Ok(Some(mut paths))) => {
                        if let Some(folder) = paths.pop() {
                            this.scan(Some(folder), window, cx);
                        }
                    }
                    Ok(Err(error)) => this.scan_error = Some(format!("{error:#}")),
                    _ => {}
                }
                window.focus(&this.focus, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle(&mut self, window: &Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(entry) = self.current() else {
            return Ok(());
        };
        if let Some(handle) = self.active.get(&entry.path).copied() {
            handle.update(cx, Widget::close)?;
        } else {
            let mut widget = Widget::load(entry.path.clone(), self.flags)?;
            widget.load_persisted_state();
            let origin = self.origin(window, &widget, cx);
            let manager = window.window_handle().downcast::<Self>();
            let path = entry.path.clone();
            widget.open_at(origin, None, cx, move |result, cx| {
                if let Some(manager) = manager {
                    let _ = manager.update(cx, |this, window, cx| {
                        if let Err(error) = result
                            && this.current().is_some_and(|e| e.path == path)
                        {
                            this.error = Some(format!("{error:#}"));
                        }
                        this.sync(window, cx);
                    });
                }
            });
        }
        Ok(())
    }

    fn origin(&self, window: &Window, widget: &Widget, cx: &mut Context<Self>) -> Point<Pixels> {
        let manager = window.bounds();
        let Some(display) = window.display(cx).or_else(|| cx.primary_display()) else {
            return manager.origin;
        };
        let area = display.bounds();
        let gap = px(16.);
        let (widget_width, widget_height) = widget.window_dimensions();
        let width = px(widget_width);
        let mut x = area.left() + gap;
        if x + width > manager.left() && manager.right() + gap + width <= area.right() {
            x = manager.right() + gap;
        }
        let mut y = area.top() + gap;
        let occupied = self
            .active
            .values()
            .filter_map(|h| h.update(cx, |_, w, _| w.bounds()).ok())
            .collect::<Vec<_>>();
        while let Some(above) = occupied.iter().find(|b| {
            x < b.right()
                && x + width > b.left()
                && y < b.bottom()
                && y + px(widget_height) > b.top()
        }) {
            y = above.bottom() + gap;
            if y + px(widget_height) > area.bottom() {
                y = area.top() + gap;
                x = (above.right() + gap).max(x + gap);
                if x + width > area.right() {
                    x = area.left() + gap;
                    break;
                }
            }
        }
        point(x, y)
    }

    pub(super) fn reveal(&self) {
        if let Some(row) = self.visible.iter().position(|i| Some(*i) == self.selected) {
            self.scroll.scroll_to_item(row, ScrollStrategy::Center);
        }
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if let Some(target) = self.text_target {
            let modifiers = event.keystroke.modifiers;
            let shift = modifiers.shift;
            match (modifiers.control, key) {
                (false, "enter") if target == TextTarget::GameProcessList => {
                    self.text_buffer.replace(None, "\n");
                }
                (false, "enter") => self.commit_text(cx),
                (false, "escape") => self.cancel_text(),
                (false, "backspace" | "delete") => {
                    self.text_buffer.delete(key == "backspace");
                }
                (false, "left" | "right") => {
                    self.text_buffer.navigate(key == "left", shift);
                }
                (false, "home") => {
                    let caret = self.text_buffer.caret;
                    let index = self.text_buffer.text[..caret]
                        .rfind('\n')
                        .map_or(0, |index| index + 1);
                    self.text_buffer.move_caret(index, shift);
                }
                (false, "end") => {
                    let caret = self.text_buffer.caret;
                    let index = self.text_buffer.text[caret..]
                        .find('\n')
                        .map_or(self.text_buffer.text.len(), |index| caret + index);
                    self.text_buffer.move_caret(index, shift);
                }
                (true, "home") => self.text_buffer.move_caret(0, shift),
                (true, "end") => {
                    self.text_buffer
                        .move_caret(self.text_buffer.text.len(), shift);
                }
                (true, "a") => {
                    self.text_buffer.anchor = 0;
                    self.text_buffer.caret = self.text_buffer.text.len();
                }
                (true, "c" | "x") if !self.text_buffer.selection().is_empty() => {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.text_buffer.text[self.text_buffer.selection()].to_owned(),
                    ));
                    if key == "x" {
                        self.text_buffer.replace(None, "");
                    }
                }
                (true, "v") => {
                    if let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        let value = Self::sanitize(target, &value);
                        self.text_buffer.replace(None, &value);
                    }
                }
                (false, "tab") => self.commit_text(cx),
                _ => return,
            }
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        if self.tab != Tab::Skins {
            return;
        }
        match key {
            "up" | "down" | "home" | "end" if !self.visible.is_empty() => {
                let at = self
                    .visible
                    .iter()
                    .position(|i| Some(*i) == self.selected)
                    .unwrap_or(0);
                let last = self.visible.len() - 1;
                let next = match key {
                    "up" => at.saturating_sub(1),
                    "down" => (at + 1).min(last),
                    "end" => last,
                    _ => 0,
                };
                self.keyboard = Some(Control::List);
                self.select(self.visible[next], window, cx);
                self.reveal();
            }
            "tab" => {
                let mut order = [
                    Control::All,
                    Control::Active,
                    Control::List,
                    Control::Folder,
                    Control::Scan,
                    Control::Reload,
                    Control::Toggle,
                ];
                if event.keystroke.modifiers.shift {
                    order.reverse();
                }
                let at = order
                    .iter()
                    .position(|s| Some(*s) == self.keyboard)
                    .map_or(0, |i| i + 1);
                self.keyboard = order
                    .iter()
                    .copied()
                    .cycle()
                    .skip(at)
                    .take(order.len())
                    .find(|c| self.enabled(*c));
                if self.keyboard == Some(Control::List) {
                    self.reveal();
                }
            }
            "enter" | "space" => self.action(self.keyboard.unwrap_or(Control::Toggle), window, cx),
            "o" if event.keystroke.modifiers.control => self.action(Control::Folder, window, cx),
            "f5" => self.action(
                if event.keystroke.modifiers.shift || self.current().is_none() {
                    Control::Scan
                } else {
                    Control::Reload
                },
                window,
                cx,
            ),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
