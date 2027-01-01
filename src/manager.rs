mod actions;
mod input;
mod library;
mod view;

use crate::{Widget, background, cli::Flags};
use anyhow::Result;
use gpui::{prelude::*, *};
use library::{Entry, Source};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Skins,
    Layouts,
    GameMode,
    Settings,
}

impl Tab {
    const ALL: [Self; 4] = [Self::Skins, Self::Layouts, Self::GameMode, Self::Settings];

    pub fn parse(name: Option<&str>) -> Self {
        match name {
            Some(name)
                if name.eq_ignore_ascii_case("layouts") || name.eq_ignore_ascii_case("themes") =>
            {
                Self::Layouts
            }
            Some(name) if name.eq_ignore_ascii_case("gamemode") => Self::GameMode,
            Some(name) if name.eq_ignore_ascii_case("settings") => Self::Settings,
            _ => Self::Skins,
        }
    }

    fn label(self) -> String {
        match self {
            Self::Skins => crate::language::text(crate::language::id::SKINS),
            Self::Layouts => crate::language::text(crate::language::id::LAYOUTS),
            Self::GameMode => crate::language::text(crate::language::id::GAME_MODE),
            Self::Settings => crate::language::text(crate::language::id::SETTINGS),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TextTarget {
    LayoutName,
    GameProcessList,
    SettingsZoom,
    SettingsEditor,
}

#[derive(Clone, Debug, Default)]
pub struct OpenTarget {
    pub tab: Tab,
    pub config: Option<String>,
    pub file: Option<String>,
}

struct Manager {
    flags: Flags,
    tab: Tab,
    sources: Vec<Source>,
    entries: Vec<Entry>,
    visible: Vec<usize>,
    selected: Option<usize>,
    pending_target: Option<OpenTarget>,
    pending_library: Option<PathBuf>,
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
    layouts: Vec<String>,
    selected_layout: Option<usize>,
    layout_name: String,
    layout_empty: bool,
    layout_exclude_unused: bool,
    layout_include_wallpaper: bool,
    layout_confirm_delete: Option<String>,
    layout_confirm_overwrite: Option<String>,
    layout_error: Option<String>,
    game: crate::gamemode::Settings,
    game_error: Option<String>,
    settings: crate::config::GlobalSettings,
    settings_zoom: String,
    settings_editor: String,
    settings_error: Option<String>,
    settings_notice: Option<String>,
    text_target: Option<TextTarget>,
    text_buffer: crate::editor::Buffer,
}

pub fn open(folder: Option<PathBuf>, flags: Flags, cx: &mut App) {
    open_target(folder, flags, OpenTarget::default(), None, cx);
}

fn title() -> String {
    format!(
        "Stellarmeter / {}",
        crate::language::text(crate::language::id::MANAGE_RAINMETER)
    )
}

pub fn open_target(
    folder: Option<PathBuf>,
    flags: Flags,
    target: OpenTarget,
    library: Option<PathBuf>,
    cx: &mut App,
) {
    let tab = target.tab;
    let target = (target.tab == Tab::Skins && target.config.is_some()).then_some(target);
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
        .next()
    {
        let _ = handle.update(cx, |this, window, cx| {
            this.request_target(target, library, window, cx);
            this.reveal();
            window.activate_window();
            window.focus(&this.focus, cx);
            cx.notify();
        });
        return;
    }
    let mut sources = library::sources(folder);
    if target.is_some()
        && let Some(library) = &library
        && !sources
            .iter()
            .any(|source| same_directory(&source.directory, library))
    {
        sources.extend(library::sources(Some(library.clone())));
    }
    let opening = open_window(sources, flags, tab, target, cx);
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok(manager) => observe_closed(manager, cx),
            Err(error) => {
                eprintln!("Failed to open the skin manager: {error:#}");
                cx.quit();
            }
        });
    })
    .detach();
}

fn open_window(
    sources: Vec<Source>,
    flags: Flags,
    tab: Tab,
    target: Option<OpenTarget>,
    cx: &mut App,
) -> Task<Result<WindowHandle<Manager>>> {
    let bounds = Bounds::centered(None, size(px(936.), px(630.)), cx);
    let title = title();
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(736.), px(484.))),
        ..Default::default()
    };
    crate::desktop::titlebar::prepare(&title, &mut options);
    cx.open_window(options, move |window, cx| {
        window.set_window_title(&title);
        crate::theme::observe(window);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let mut manager = Manager {
                flags,
                tab,
                sources,
                entries: Vec::new(),
                visible: Vec::new(),
                selected: None,
                pending_target: target,
                pending_library: None,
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
                layouts: Vec::new(),
                selected_layout: None,
                layout_name: String::new(),
                layout_empty: false,
                layout_exclude_unused: false,
                layout_include_wallpaper: false,
                layout_confirm_delete: None,
                layout_confirm_overwrite: None,
                layout_error: None,
                game: crate::gamemode::Settings::default(),
                game_error: None,
                settings: crate::config::GlobalSettings::default(),
                settings_zoom: String::new(),
                settings_editor: String::new(),
                settings_error: None,
                settings_notice: None,
                text_target: None,
                text_buffer: Default::default(),
            };
            manager.scan(None, window, cx);
            manager.refresh_tab(cx);
            manager
        })
    })
}

fn observe_closed(manager: WindowHandle<Manager>, cx: &mut App) {
    cx.on_window_closed(move |cx, _| {
        cx.defer(move |cx| {
            let _ = manager.update(cx, Manager::sync);
        });
    })
    .detach();
}

pub(crate) fn reopen_for_language(sources: Vec<Source>, flags: Flags, tab: Tab, cx: &mut App) {
    let old = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
        .collect::<Vec<_>>();
    let opening = open_window(sources, flags, tab, None, cx);
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok(manager) => {
                observe_closed(manager, cx);
                for handle in old {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            Err(error) => eprintln!("Failed to reopen the skin manager: {error:#}"),
        });
    })
    .detach();
}

pub fn refresh_theme(cx: &mut App) {
    for manager in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
    {
        let _ = manager.update(cx, |_, _, cx| cx.notify());
    }
}

pub fn refresh_language(cx: &mut App) {
    let managers = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
        .collect::<Vec<_>>();
    let title = format!(
        "Stellarmeter / {}",
        crate::language::text(crate::language::id::MANAGE_RAINMETER)
    );
    cx.defer(move |cx| {
        for manager in managers {
            let _ = manager.update(cx, |_, window, cx| {
                window.set_window_title(&title);
                cx.notify();
            });
        }
    });
}

pub fn apply_theme(cx: &mut App) {
    let managers = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
        .collect::<Vec<_>>();
    cx.defer(move |cx| {
        for manager in managers {
            let _ = manager.update(cx, |_, window, _| crate::theme::apply_window(window));
        }
    });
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

pub fn close_all(cx: &mut App) {
    for manager in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Manager>())
    {
        let _ = manager.update(cx, |_, window, _| window.remove_window());
    }
}

impl Manager {
    fn request_target(
        &mut self,
        target: Option<OpenTarget>,
        library: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(target) = &target {
            self.tab = target.tab;
        }
        self.pending_target = target
            .clone()
            .filter(|target| target.tab == Tab::Skins && target.config.is_some());
        self.pending_library = self.pending_target.as_ref().and(library);
        if self.pending_target.is_some() {
            self.only_active = false;
        }
        self.cancel_text();
        self.refresh_tab(cx);
        self.sync(window, cx);
        if self.pending_target.is_some() {
            if let Some(library) = self.pending_library.clone() {
                if !self
                    .sources
                    .iter()
                    .any(|source| same_directory(&source.directory, &library))
                {
                    if !self.scanning {
                        self.pending_library = None;
                        self.scan(Some(library), window, cx);
                    }
                } else if !self.scanning {
                    self.pending_target = None;
                    self.pending_library = None;
                }
            } else if !self.scanning {
                self.pending_target = None;
            }
        }
    }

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
                                this.scan_error = Some(crate::language::format(
                                    crate::language::id::INI_MISSING,
                                    &[&folder.display().to_string()],
                                ));
                                this.pending_target = None;
                                this.pending_library = None;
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
                        if this.pending_target.is_some() {
                            if let Some(library) = this.pending_library.take()
                                && !this
                                    .sources
                                    .iter()
                                    .any(|source| same_directory(&source.directory, &library))
                            {
                                this.sources.extend(library::sources(Some(library)));
                                this.scan(None, window, cx);
                                return;
                            }
                            this.pending_target = None;
                        }
                        this.reveal();
                    }
                    Err(error) => {
                        this.pending_target = None;
                        this.pending_library = None;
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
        if self.pending_target.is_some() {
            self.only_active = false;
        }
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
        if let Some(target) = self.pending_target.clone()
            && self.apply_target(&target)
        {
            self.pending_target = None;
            self.pending_library = None;
        }
        if reload || before.as_ref() != self.current().map(|e| &e.path) {
            self.preview_selected(window, cx);
        }
        cx.notify();
    }

    fn apply_target(&mut self, target: &OpenTarget) -> bool {
        let Some(config) = target.config.as_deref() else {
            return false;
        };
        let Some(index) = self.visible.iter().copied().find(|index| {
            let entry = &self.entries[*index];
            target_matches(&entry.relative, &entry.path, config, target.file.as_deref())
        }) else {
            return false;
        };
        self.selected = Some(index);
        true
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
        let mut flags = self.flags;
        flags.permissions = flags
            .permissions
            .for_mode(stellarmeter_policy::ExecutionMode::Preview);
        let result = Widget::load(entry.path.clone(), flags).and_then(|mut widget| {
            widget.skin.measures.services = cx.global::<crate::measure::RuntimeServices>().clone();
            widget.finish_loading()?;
            crate::fonts::load(&mut widget.skin, cx);
            render_preview(&mut widget, window, cx)?;
            Ok(widget)
        });
        match result {
            Ok(widget) => {
                if let Some(interval) = widget.skin.schedule.interval {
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
    let effects = {
        let measure = |label: &crate::meter::Label,
                       text: &str,
                       wrap: Option<f32>,
                       accurate: bool|
         -> Result<(f32, f32)> {
            Ok(crate::view::measure_text(
                window, label, text, wrap, accurate,
            ))
        };
        widget.skin.tick_measured(widget.clock(), Some(&measure))?
    };
    widget.poll_sources(window, cx, preview_scanned);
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
    let result = widget.finish_scan(scan, window).and_then(|effects| {
        let Some(effects) = effects else {
            return Ok(false);
        };
        widget.poll_sources(window, cx, preview_scanned);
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
        widget.rendering.background = background::load(&widget.skin)?;
    }
    Ok(effects.redraw)
}

fn same_directory(left: &Path, right: &Path) -> bool {
    left == right || crate::config::same_name(&left.to_string_lossy(), &right.to_string_lossy())
}

fn normalize_path(value: &str) -> String {
    value
        .replace('/', "\\")
        .trim_matches('\\')
        .to_ascii_lowercase()
}

fn suffix_matches(candidate: &str, suffix: &str) -> bool {
    candidate == suffix || candidate.ends_with(&format!("\\{suffix}"))
}

fn path_parent(value: &str) -> &str {
    value.rsplit_once('\\').map_or("", |(parent, _)| parent)
}

fn path_name(value: &str) -> &str {
    value.rsplit_once('\\').map_or(value, |(_, name)| name)
}

fn target_matches(relative: &str, path: &Path, config: &str, file: Option<&str>) -> bool {
    let config = normalize_path(config);
    if config.is_empty() {
        return false;
    }
    let relative = normalize_path(relative);
    let absolute = normalize_path(&path.to_string_lossy());
    if let Some(file) = file {
        let file = normalize_path(file);
        if file.is_empty() {
            return false;
        }
        let requested = format!("{config}\\{file}");
        return suffix_matches(&relative, &requested)
            || suffix_matches(&absolute, &requested)
            || (path_name(&relative) == file && suffix_matches(path_parent(&relative), &config))
            || (path_name(&absolute) == file && suffix_matches(path_parent(&absolute), &config));
    }
    suffix_matches(path_parent(&relative), &config)
        || suffix_matches(path_parent(&absolute), &config)
        || relative == config
        || absolute == config
}

#[cfg(test)]
mod tests {
    use super::{Tab, target_matches};
    use std::path::Path;

    #[test]
    fn targets_match_relative_configs_files_and_active_paths() {
        let path = Path::new(r"C:\Skins\illustro\Clock\Clock.ini");
        assert!(target_matches(
            r"illustro\Clock\Clock.ini",
            path,
            r"illustro\Clock",
            None
        ));
        assert!(target_matches(
            r"illustro\Clock\Clock.ini",
            path,
            r"illustro/clock",
            Some("clock.INI")
        ));
        assert!(target_matches(
            r"C:\Skins\illustro\Clock\Clock.ini",
            path,
            r"C:\Skins\illustro\Clock",
            Some("Clock.ini")
        ));
        assert!(!target_matches(
            r"illustro\Clock2\Clock.ini",
            Path::new(r"C:\Skins\illustro\Clock2\Clock.ini"),
            r"illustro\Clock",
            None
        ));
        assert!(!target_matches(
            r"illustro\Clock\Clock.ini",
            path,
            r"illustro\Clock",
            Some("Other.ini")
        ));
    }

    #[test]
    fn manage_tab_names_match_rainmeter_defaults_and_legacy_aliases() {
        assert_eq!(Tab::parse(None), Tab::Skins);
        assert_eq!(Tab::parse(Some("Skins")), Tab::Skins);
        assert_eq!(Tab::parse(Some("Layouts")), Tab::Layouts);
        assert_eq!(Tab::parse(Some("Themes")), Tab::Layouts);
        assert_eq!(Tab::parse(Some("GameMode")), Tab::GameMode);
        assert_eq!(Tab::parse(Some("Settings")), Tab::Settings);
        assert_eq!(Tab::parse(Some("Unknown")), Tab::Skins);
    }
}
