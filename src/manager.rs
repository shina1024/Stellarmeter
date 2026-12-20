mod actions;
mod library;
mod view;

use crate::{Widget, background, cli::Flags};
use anyhow::Result;
use gpui::{prelude::*, *};
use library::{Entry, Source};
use std::{collections::HashMap, path::PathBuf, time::Duration};

struct Manager {
    flags: Flags,
    sources: Vec<Source>,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: Option<usize>,
    active: HashMap<PathBuf, WindowHandle<Widget>>,
    only_active: bool,
    scanning: bool,
    scan_error: Option<String>,
    error: Option<String>,
    preview: Option<Widget>,
    textures: crate::view::Textures,
    timer: Option<Task<()>>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    keyboard: Option<actions::Control>,
}

pub fn open(folder: Option<PathBuf>, flags: Flags, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(936.), px(630.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(736.), px(484.))),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        window.set_window_title("Stellarmeter   /   スキン管理");
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let mut manager = Manager {
                flags,
                sources: library::sources(folder),
                entries: Vec::new(),
                visible: Vec::new(),
                selected: None,
                active: HashMap::new(),
                only_active: false,
                scanning: false,
                scan_error: None,
                error: None,
                preview: None,
                textures: Default::default(),
                timer: None,
                focus,
                scroll: UniformListScrollHandle::default(),
                keyboard: None,
            };
            manager.scan(None, window, cx);
            manager
        })
    });
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok(manager) => cx
                .on_window_closed(move |cx, _| {
                    cx.defer(move |cx| {
                        let _ = manager.update(cx, Manager::sync);
                    });
                })
                .detach(),
            Err(error) => {
                eprintln!("Failed to open the skin manager: {error:#}");
                cx.quit();
            }
        });
    })
    .detach();
}

pub fn synchronize(rescan: bool, cx: &mut App) {
    for manager in cx
        .windows()
        .into_iter()
        .filter_map(|h| h.downcast::<Manager>())
    {
        let _ = manager.update(cx, |this, window, cx| {
            this.sync(window, cx);
            if rescan {
                this.scan(None, window, cx);
            }
        });
    }
}

impl Manager {
    fn scan(&mut self, folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.scan_error = None;
        let sources = match &folder {
            Some(path) => library::sources(Some(path.clone())),
            None => self.sources.clone(),
        };
        let work = cx.background_spawn(async move { library::scan(&sources) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.scanning = false;
                match result {
                    Ok(entries) => {
                        if let Some(folder) = folder {
                            if entries.is_empty() {
                                this.scan_error =
                                    Some(format!("INI がありません。{}", folder.display()));
                                cx.notify();
                                return;
                            }
                            this.selected = library::append(&mut this.entries, entries);
                            this.only_active = false;
                            this.sources.retain(|s| s.directory.is_dir());
                            if !this.sources.iter().any(|s| s.directory == folder) {
                                this.sources.extend(library::sources(Some(folder)));
                            }
                        } else {
                            let last = this.current().map(|entry| entry.path.clone());
                            this.entries = entries;
                            this.selected =
                                last.and_then(|p| this.entries.iter().position(|e| e.path == p));
                        }
                        this.reconcile(true, window, cx);
                        this.reveal();
                    }
                    Err(error) => {
                        this.scan_error = Some(format!("{error:#}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn current(&self) -> Option<&Entry> {
        self.selected.and_then(|i| self.entries.get(i))
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reconcile(false, window, cx);
    }

    fn reconcile(&mut self, reload: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.active = cx
            .windows()
            .into_iter()
            .filter_map(|handle| handle.downcast::<Widget>())
            .filter_map(|handle| Some((handle.read(cx).ok()?.path.clone(), handle)))
            .collect();
        let before = self.current().map(|entry| entry.path.clone());
        library::include_active(&mut self.entries, self.active.keys());
        let current = before
            .as_ref()
            .and_then(|path| self.entries.iter().position(|e| e.path == *path));
        self.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| !self.only_active || self.active.contains_key(&entry.path))
            .map(|(i, _)| i)
            .collect();
        let selected = current
            .filter(|i| self.visible.contains(i))
            .or_else(|| self.visible.first().copied());
        self.selected = selected;
        if reload || before.as_ref() != self.current().map(|e| &e.path) {
            self.preview_selected(window, cx);
        }
        cx.notify();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.scan_error = None;
        if self.selected == Some(index) {
            cx.notify();
            return;
        }
        self.selected = Some(index);
        self.preview_selected(window, cx);
        cx.notify();
    }

    fn preview_selected(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.preview = None;
        self.timer = None;
        self.error = None;
        let Some(entry) = self.current() else {
            return;
        };
        let result = Widget::load(entry.path.clone(), self.flags).and_then(|mut widget| {
            crate::fonts::load(&widget.skin, cx);
            render_preview(&mut widget, window, cx)?;
            Ok(widget)
        });
        match result {
            Ok(widget) => {
                if let Some(interval) = widget.skin.update {
                    self.timer = Some(cx.spawn_in(window, async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(interval.max(Duration::from_millis(250)))
                                .await;
                            if !matches!(
                                this.update_in(cx, |this, window, cx| {
                                    let Some(widget) = &mut this.preview else {
                                        return false;
                                    };
                                    match render_preview(widget, window, cx) {
                                        Ok(true) => cx.notify(),
                                        Ok(false) => {}
                                        Err(error) => {
                                            this.error = Some(format!("{error:#}"));
                                            this.preview = None;
                                            cx.notify();
                                            return false;
                                        }
                                    }
                                    true
                                }),
                                Ok(true)
                            ) {
                                break;
                            }
                        }
                    }));
                }
                self.preview = Some(widget);
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }
}

fn render_preview(widget: &mut Widget, window: &Window, cx: &mut Context<Manager>) -> Result<bool> {
    let effects = widget.skin.tick(widget.clock())?;
    widget.scan_files(window, cx, preview_scanned);
    layout_preview(widget, effects, window)
}

fn preview_scanned(
    manager: &mut Manager,
    scan: crate::fetch::Scanned,
    window: &mut Window,
    cx: &mut Context<Manager>,
) {
    let Some(widget) = &mut manager.preview else {
        return;
    };
    let result = widget.finish_scan(scan).and_then(|effects| {
        let Some(effects) = effects else {
            return Ok(false);
        };
        widget.scan_files(window, cx, preview_scanned);
        layout_preview(widget, effects, window)
    });
    match result {
        Ok(true) => cx.notify(),
        Ok(false) => {}
        Err(error) => {
            manager.error = Some(format!("{error:#}"));
            manager.preview = None;
            manager.timer = None;
            cx.notify();
        }
    }
}

fn layout_preview(
    widget: &mut Widget,
    effects: crate::runtime::Effects,
    window: &Window,
) -> Result<bool> {
    if (effects.redraw || widget.skin.first_layout()) && widget.skin.layout(window)? {
        widget.background = background::load(&widget.skin)?;
    }
    Ok(effects.redraw)
}
