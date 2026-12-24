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

fn quit_if_idle(cx: &mut App) {
    if !pending(cx) && dispatch::idle(cx) && cx.windows().is_empty() {
        crate::measure::save_network_stats();
        cx.quit();
    }
}

pub fn install(cx: &mut App) {
    cx.set_quit_mode(QuitMode::Explicit);
    system::install(cx);
    cx.set_global(Opening::default());
    cx.set_global(dispatch::Dispatcher::default());
    cx.set_global(desktop::selection::Selection::default());
    cx.on_window_closed(|cx, _| quit_if_idle(cx)).detach();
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
    pub(crate) fn sync_selection_registration(&self, window: &Window, cx: &mut Context<Self>) {
        let Ok(hwnd) = desktop::handle(window) else {
            return;
        };
        desktop::selection::register(
            cx,
            &self.path,
            hwnd.0 as isize,
            &self.skin.drag_groups,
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
        let zoom = settings.factor(percent);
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
        let mut skin = Skin::load_in(&path, library).with_context(|| path.display().to_string())?;
        skin.measures.background_files = true;
        let background = background::load(&skin).with_context(|| path.display().to_string())?;
        let mut presentation = desktop::Presentation::new(flags);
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
            timers: Default::default(),
            editor: None,
            fields: Default::default(),
            jobs: Default::default(),
            pings: Default::default(),
            runs: Default::default(),
        })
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
        self.skin.measures.allow_scripts(self.flags.allow_script);
        self.skin.measures.allow_writes = self.flags.allow_write;
        self.skin.measures.allow_launch = self.flags.allow_launch;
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
            window.set_window_title("Stellarmeter");
            cx.new(|cx| {
                self.focus = Some(cx.focus_handle());
                match desktop::setup(
                    window,
                    &self.path,
                    &mut self.presentation,
                    position,
                    &self.skin.ini.displays,
                ) {
                    Ok(file) => {
                        let mut scale = window.scale_factor();
                        cx.observe_window_bounds(window, move |this: &mut Widget, window, cx| {
                            if scale != window.scale_factor() {
                                scale = window.scale_factor();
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
                                desktop::save(
                                    window,
                                    &file,
                                    this.presentation.zoom_override,
                                    this.presentation.snap_edges_override,
                                    this.presentation.auto_select_screen_override,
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
                        cx.defer_in(window, |_, window, _| window.remove_window());
                    }
                }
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
                cx.defer_in(window, |this, window, cx| {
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
