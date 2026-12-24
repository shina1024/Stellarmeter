use super::Manager;
use crate::Widget;
use anyhow::Result;
use gpui::{
    Context, KeyDownEvent, PathPromptOptions, Pixels, Point, ScrollStrategy, Window, point, px,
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

impl Manager {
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
            prompt: Some("フォルダーを追加".into()),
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
