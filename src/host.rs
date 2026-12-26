mod dispatch;
mod lifecycle;
mod system;

use crate::{Widget, background, cli::Flags, desktop, skin::Skin, system_locale};
use anyhow::{Context as _, Result};
use gpui::{prelude::*, *};
use std::path::{Path, PathBuf};

#[derive(Default)]
struct Opening(std::collections::HashSet<PathBuf>);

impl Global for Opening {}

fn pending(cx: &App) -> bool {
    !cx.global::<Opening>().0.is_empty()
}

pub(crate) fn quit_if_idle(cx: &mut App) {
    if !pending(cx)
        && dispatch::idle(cx)
        && cx.windows().is_empty()
        && !crate::gamemode::blocks_quit()
    {
        crate::measure::save_network_stats();
        cx.quit();
    }
}

pub fn install(cx: &mut App, flags: Flags) {
    cx.set_quit_mode(QuitMode::Explicit);
    crate::config::refresh_runtime_settings();
    crate::language::refresh();
    crate::theme::refresh(cx);
    system::install(cx);
    crate::gamemode::install(cx);
    crate::tray::install(cx, flags);
    cx.set_global(Opening::default());
    cx.set_global(dispatch::Dispatcher::default());
    cx.set_global(desktop::selection::Selection::default());
    cx.on_window_closed(|cx, _| quit_if_idle(cx)).detach();
}

pub fn refresh_all(cx: &mut App) {
    dispatch::refresh_all(cx);
}

pub fn quit(cx: &mut App) {
    crate::gamemode::force_exit(cx);
    dispatch::quit(cx);
}

pub fn restart_app() -> Result<()> {
    dispatch::restart()
}

pub(crate) struct ActiveLayout {
    pub library: Option<PathBuf>,
    pub flags: Option<Flags>,
    pub skins: Vec<crate::layout::SkinEntry>,
}

pub(crate) fn active_layout(cx: &mut App) -> ActiveLayout {
    let mut result = ActiveLayout {
        library: None,
        flags: None,
        skins: Vec::new(),
    };
    let handles = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .collect::<Vec<_>>();
    for handle in handles {
        let state = handle.update(cx, |widget, window, _| {
            result.flags.get_or_insert(widget.flags);
            if result.library.is_none()
                && let Some(library) = widget.skin.ini.library()
            {
                result.library = Some(library.to_path_buf());
            }
            let order = result.skins.len() as i32;
            widget.layout_state(window, order)
        });
        if let Ok(Some(state)) = state {
            result.skins.push(state);
        }
    }
    result
}

pub fn load_layout(
    name: &str,
    flags: Option<Flags>,
    fallback_library: Option<&Path>,
    cx: &mut App,
) -> Result<()> {
    let layout = crate::layout::load(name)?;
    let active = active_layout(cx);
    let flags = flags.or(active.flags).unwrap_or_default();
    let library = layout
        .skin_path
        .clone()
        .or_else(|| fallback_library.map(Path::to_path_buf))
        .or(active.library)
        .or_else(crate::config::default_skin_path);
    open_layout(layout.skins, library, flags, layout.wallpaper, cx)
}

pub(crate) fn restore_layout(active: &ActiveLayout, flags: Flags, cx: &mut App) -> Result<()> {
    open_layout(
        active.skins.clone(),
        active.library.clone(),
        flags,
        None,
        cx,
    )
}

fn open_layout(
    states: Vec<crate::layout::SkinEntry>,
    library: Option<PathBuf>,
    flags: Flags,
    wallpaper: Option<PathBuf>,
    cx: &mut App,
) -> Result<()> {
    let mut widgets = Vec::new();
    if !states.is_empty() {
        let library = library.context("missing skin library for layout")?;
        for entry in &states {
            let result = (|| -> Result<Widget> {
                let variants = crate::config::variants(&library, &entry.config)
                    .with_context(|| format!("cannot open config {}", entry.config))?;
                let selected = variants.get(entry.active - 1).with_context(|| {
                    format!(
                        "missing variant {} for config {}",
                        entry.active, entry.config
                    )
                })?;
                let mut widget = Widget::load_in(selected.clone(), flags, Some(&library))?;
                widget.apply_layout_state(&entry.options);
                Ok(widget)
            })();
            match result {
                Ok(widget) => widgets.push(widget),
                Err(error) => eprintln!("Layout skin: {error:#}"),
            }
        }
    }
    let current = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .collect::<Vec<_>>();
    for handle in current {
        if let Err(error) = handle.update(cx, |widget, window, cx| widget.close(window, cx)) {
            eprintln!("Closing skin: {error:#}");
        }
    }
    if let Some(wallpaper) = wallpaper {
        if !flags.allow_write {
            eprintln!("Layout wallpaper blocked. Enable --allow-write for trusted skins.");
        } else if let Err(error) =
            crate::desktop::wallpaper::apply(&crate::desktop::wallpaper::Request {
                file: wallpaper,
                style: None,
            })
        {
            eprintln!("LoadLayout wallpaper: {error:#}");
        }
    }
    for widget in widgets {
        widget.open_at(point(px(0.), px(0.)), None, cx, |result, _| {
            if let Err(error) = result {
                eprintln!("Layout skin open: {error:#}");
            }
        });
    }
    Ok(())
}

pub fn refresh_zoom_settings(cx: &mut App) {
    let handles = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .collect::<Vec<_>>();
    for handle in handles {
        let _ = handle.update(cx, |widget, window, cx| {
            widget.load_persisted_state();
            if let Err(error) = widget.reload(window, cx) {
                eprintln!("Zoom update: {error:#}");
            }
        });
    }
}

pub fn refresh_config_editor(cx: &mut App) {
    let editor = crate::config::config_editor();
    let handles = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .collect::<Vec<_>>();
    for handle in handles {
        let _ = handle.update(cx, |widget, _, cx| {
            widget.skin.ini.set_config_editor(editor.clone());
            cx.notify();
        });
    }
}

pub fn unload_all(cx: &mut App) {
    let handles = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .collect::<Vec<_>>();
    for handle in handles {
        if let Err(error) = handle.update(cx, |widget, window, cx| widget.close(window, cx)) {
            eprintln!("Closing skin: {error:#}");
        }
    }
}

pub fn open_all(mut widgets: Vec<Widget>, cx: &mut App) {
    for widget in &mut widgets {
        widget.load_persisted_state();
    }
    let screen = cx.primary_display().map(|d| d.bounds()).unwrap_or_default();
    let sizes: Vec<_> = widgets.iter().map(Widget::window_size).collect();
    let origins = arrange(screen, &sizes);
    for (widget, origin) in widgets.into_iter().zip(origins) {
        widget.open_at(origin, None, cx, |result, _| {
            if let Err(error) = result {
                eprintln!("Failed to open widget: {error:#}");
            }
        });
    }
    quit_if_idle(cx);
}

fn arrange(screen: Bounds<Pixels>, sizes: &[Size<Pixels>]) -> Vec<Point<Pixels>> {
    let gap = px(16.);
    let mut rows = Vec::new();
    let mut start = 0;
    let (mut width, mut height) = (px(0.), px(0.));
    for (i, s) in sizes.iter().enumerate() {
        if i > start && width + gap + s.width > screen.size.width {
            rows.push((start..i, width, height));
            start = i;
            width = px(0.);
            height = px(0.);
        }
        if i > start {
            width += gap;
        }
        width += s.width;
        height = height.max(s.height);
    }
    rows.push((start..sizes.len(), width, height));
    let total = rows
        .iter()
        .fold(-gap, |sum, (_, _, height)| sum + *height + gap);
    let mut y = screen.top() + ((screen.size.height - total) / 2.).max(px(0.));
    let mut result = Vec::with_capacity(sizes.len());
    for (range, width, height) in rows {
        let mut x = screen.left() + ((screen.size.width - width) / 2.).max(px(0.));
        for s in &sizes[range] {
            result.push(point(
                x,
                (y + (height - s.height) / 2.)
                    .min(screen.bottom() - s.height)
                    .max(screen.top()),
            ));
            x += s.width + gap;
        }
        y += height + gap;
    }
    result
}

impl Widget {
    pub(crate) fn layout_state(
        &self,
        window: &Window,
        load_order: i32,
    ) -> Option<crate::layout::SkinEntry> {
        let library = self.skin.ini.library()?;
        let config = self.skin.ini.variable("currentconfig")?.to_owned();
        let current = self.skin.ini.variable("currentfile")?;
        let active = crate::config::variants(library, &config)
            .ok()?
            .iter()
            .position(|path| {
                path.file_name()
                    .is_some_and(|name| crate::config::same_name(&name.to_string_lossy(), current))
            })
            .map_or(1, |index| index + 1);
        let mut options = self.presentation.layout_options();
        if let Ok(area) = desktop::bounds(window) {
            options.insert("windowx".into(), area.x.to_string());
            options.insert("windowy".into(), area.y.to_string());
        }
        Some(crate::layout::SkinEntry {
            config,
            active,
            load_order,
            options,
        })
    }

    pub(crate) fn sync_selection_registration(&self, window: &Window, cx: &mut Context<Self>) {
        let Ok(hwnd) = desktop::handle(window) else {
            return;
        };
        desktop::selection::register(
            cx,
            &self.path,
            hwnd.0 as isize,
            &self.skin.drag_groups,
            self.presentation.save_position,
            cx.weak_entity(),
        );
    }

    pub fn load(path: PathBuf, flags: Flags) -> Result<Self> {
        Self::load_in(path, flags, None)
    }

    pub fn load_persisted_state(&mut self) {
        let settings = crate::config::zoom_settings();
        let saved = crate::desktop::saved_state(&self.path);
        let percent = saved.zoom;
        let skin_default = self
            .skin
            .config
            .get("defaultzoom")
            .and_then(|raw| crate::formula::number(raw).ok())
            .filter(|value| value.is_finite())
            .map(|value| value.trunc().clamp(10., 500.) as u16)
            .unwrap_or(settings.default_zoom);
        self.presentation.default_zoom = skin_default;
        let zoom = if settings.force_default_zoom {
            settings.factor(None)
        } else {
            percent.unwrap_or(skin_default) as f32 / 100.0
        };
        self.presentation.zoom_override = percent;
        self.presentation.zoom = zoom;
        self.presentation.snap_edges_override = saved.snap_edges;
        if let Some(value) = saved.snap_edges {
            self.presentation.snap_edges = value;
        }
        self.presentation.auto_select_screen_override = saved.auto_select_screen;
        if let Some(value) = saved.auto_select_screen {
            self.presentation.auto_select_screen = value;
        }
        self.skin.ini.set_zoom_factor(zoom);
    }

    pub(crate) fn apply_layout_state(&mut self, layout: &crate::ini::Options) {
        self.presentation.apply_layout(layout, &self.skin.config);
        let settings = crate::config::zoom_settings();
        let skin_default = self
            .skin
            .config
            .get("defaultzoom")
            .and_then(|raw| crate::formula::number(raw).ok())
            .filter(|value| value.is_finite())
            .map(|value| value.trunc().clamp(10., 500.) as u16)
            .unwrap_or(settings.default_zoom);
        let layout_zoom = layout
            .get("zoom")
            .and_then(|raw| crate::formula::number(raw).ok())
            .filter(|value| value.is_finite())
            .map(|value| value.trunc().clamp(10., 500.) as u16);
        let zoom = if settings.force_default_zoom {
            settings.factor(None)
        } else {
            layout_zoom.unwrap_or(skin_default) as f32 / 100.0
        };
        self.presentation.default_zoom = skin_default;
        self.presentation.zoom_override = layout_zoom;
        self.presentation.zoom = zoom;
        self.skin.ini.set_zoom_factor(zoom);
    }

    pub fn window_dimensions(&self) -> (f32, f32) {
        let zoom = self.presentation.zoom;
        (self.skin.width * zoom, self.skin.height * zoom)
    }

    pub fn window_size(&self) -> Size<Pixels> {
        let (width, height) = self.window_dimensions();
        size(px(width), px(height))
    }

    fn load_in(path: PathBuf, flags: Flags, library: Option<&Path>) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let mut skin =
            Skin::prepare_window(&path, library).with_context(|| path.display().to_string())?;
        skin.measures.background_files = true;
        let background = background::load(&skin).with_context(|| path.display().to_string())?;
        let mut presentation = desktop::Presentation::new(flags);
        presentation.normal_stay_desktop =
            crate::config::GlobalSettings::load().normal_stay_desktop;
        presentation.configure(&skin.config);
        Ok(Self {
            skin,
            closing: false,
            active: false,
            path,
            flags,
            presentation,
            selection_drag: None,
            selection_pending: false,
            focus: None,
            tooltips: Default::default(),
            mouse_capture: None,
            file_drop: Default::default(),
            background,
            textures: Default::default(),
            composites: Default::default(),
            zoom: Default::default(),
            locale: system_locale(),
            timer: None,
            hotkeys: None,
            timers: Default::default(),
            editor: None,
            fields: Default::default(),
            jobs: Default::default(),
            pings: Default::default(),
            runs: Default::default(),
        })
    }

    pub(crate) fn finish_loading(&mut self) -> Result<bool> {
        let size = self.window_size();
        self.skin.finish_loading()?;
        if size != self.window_size() {
            self.background = background::load(&self.skin)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn open_at(
        mut self,
        origin: Point<Pixels>,
        position: Option<(i32, i32)>,
        cx: &mut App,
        complete: impl FnOnce(Result<WindowHandle<Self>>, &mut App) + 'static,
    ) {
        let path = self.path.clone();
        if !cx.global_mut::<Opening>().0.insert(path.clone()) {
            return;
        }
        self.skin.ini.set_zoom_factor(self.presentation.zoom);
        crate::fonts::load(&self.skin, cx);
        let bounds = Bounds::new(origin, self.window_size());
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: !self.flags.desktop && !self.flags.through,
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            window.set_window_title(&self.path.to_string_lossy());
            cx.new(|cx| {
                self.focus = Some(cx.focus_handle());
                match desktop::setup(
                    window,
                    &self.path,
                    &mut self.presentation,
                    position,
                    &self.skin.ini,
                )
                .and_then(|file| {
                    self.presentation.dpi_scale = window.scale_factor();
                    self.skin.ini.window_settings = Some(self.window_settings());
                    if self.finish_loading()? {
                        window.resize(self.window_size());
                    }
                    Ok(file)
                }) {
                    Ok(file) => {
                        cx.observe_window_bounds(window, move |this: &mut Widget, window, cx| {
                            if this.presentation.dpi_scale != window.scale_factor() {
                                this.presentation.dpi_scale = window.scale_factor();
                                this.notify_setting_change(crate::measure::RMG_SETTING_SCALE);
                                cx.defer(system::refresh_displays);
                            }
                            let selected = desktop::selection::is_selected(cx, &this.path);
                            let position = desktop::bounds(window).and_then(|previous| {
                                let mut area = if selected {
                                    previous
                                } else {
                                    this.presentation
                                        .placement
                                        .resize(previous, window.scale_factor())
                                };
                                if this.presentation.effective_keep_on_screen() {
                                    area = this.skin.ini.displays.constrain(area);
                                }
                                if previous != area {
                                    desktop::move_to(window, area.x, area.y)?;
                                    area = desktop::bounds(window)?;
                                }
                                this.presentation.position_vars(area, &mut this.skin.ini);
                                if !this.presentation.save_position {
                                    return Ok(());
                                }
                                desktop::save(
                                    window,
                                    &file,
                                    this.presentation.zoom_override,
                                    this.presentation.snap_edges_override,
                                    this.presentation.auto_select_screen_override,
                                    true,
                                )
                            });
                            if let Err(error) = position {
                                eprintln!("Position: {error}")
                            }
                        })
                        .detach();
                    }
                    Err(error) => {
                        eprintln!("Window configuration failed: {error:#}");
                        if let Ok(hwnd) = desktop::handle(window) {
                            desktop::unregister_window(hwnd);
                        }
                        cx.defer_in(window, |_, window, _| window.remove_window());
                        return self;
                    }
                }
                self.skin.measures.allow_scripts(self.flags.allow_script);
                self.skin.measures.allow_writes = self.flags.allow_write;
                self.skin.measures.allow_web = self.flags.allow_web;
                self.skin.measures.allow_launch = self.flags.allow_launch;
                let widget = cx.weak_entity();
                window.on_window_should_close(cx, move |window, cx| {
                    if let Some(entity) = widget.upgrade() {
                        entity.update(cx, |this, cx| this.unload(window, cx));
                    }
                    true
                });
                cx.observe_window_activation(window, Widget::activation_changed)
                    .detach();

                if let Ok(area) = desktop::bounds(window) {
                    self.presentation.position_vars(area, &mut self.skin.ini);
                }
                self.start_timer(window, cx);
                self.start_hover(window, cx);
                cx.defer_in(window, |this, window, cx| {
                    if let Ok(hwnd) = desktop::handle(window)
                        && let Err(error) = this.presentation.initial_visibility(hwnd)
                    {
                        eprintln!("Window visibility: {error:#}");
                    }
                    this.refresh(window, cx);
                    this.activation_changed(window, cx);
                });
                self
            })
        });
        cx.spawn(async move |cx| {
            let result = opening.await;
            cx.update(|cx| {
                cx.global_mut::<Opening>().0.remove(&path);
                complete(result, cx);
                crate::debug::refresh(cx);
                dispatch::resume(cx);
                quit_if_idle(cx);
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::arrange;
    use gpui::{Bounds, point, px, size};

    #[test]
    fn separate_widgets_wrap_and_center_on_the_display() {
        let screen = Bounds::new(point(px(100.), px(50.)), size(px(400.), px(500.)));
        let small = size(px(144.), px(64.));
        let items = [small, small, size(px(300.), px(100.))];
        let [a, b, c]: [_; 3] = arrange(screen, &items).try_into().unwrap();
        assert_eq!(a, point(px(148.), px(210.)));
        assert_eq!(b.x, a.x + small.width + px(16.));
        assert_eq!(c, point(px(150.), px(290.)));
    }
}
