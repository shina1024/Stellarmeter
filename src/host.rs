mod dispatch;

use crate::{Widget, background, cli::Flags, desktop, skin::Skin, system_locale};
use anyhow::{Context as _, Result};
use gpui::{prelude::*, *};
use std::path::{Path, PathBuf};

pub fn install(cx: &mut App) {
    cx.set_global(dispatch::Dispatcher::default());
    cx.on_window_closed(|cx| {
        if cx.windows().is_empty() && dispatch::idle(cx) {
            cx.quit();
        }
    })
    .detach();
}

pub fn open_all(widgets: Vec<Widget>, cx: &mut App) {
    let screen = cx.primary_display().map(|d| d.bounds()).unwrap_or_default();
    let sizes: Vec<_> = widgets
        .iter()
        .map(|w| size(px(w.skin.width), px(w.skin.height)))
        .collect();
    let origins = arrange(screen, &sizes);
    for (widget, origin) in widgets.into_iter().zip(origins) {
        if let Err(error) = widget.open(origin, cx) {
            eprintln!("Failed to open widget: {error:#}");
        }
    }
    if cx.windows().is_empty() {
        cx.quit();
    }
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
    pub fn load(path: PathBuf, flags: Flags) -> Result<Self> {
        Self::load_in(path, flags, None)
    }

    fn load_in(path: PathBuf, flags: Flags, library: Option<&Path>) -> Result<Self> {
        let path = std::path::absolute(path)?;
        let skin = Skin::load_in(&path, library).with_context(|| path.display().to_string())?;
        let background = background::load(&skin).with_context(|| path.display().to_string())?;
        Ok(Self {
            skin,
            path,
            flags,
            background,
            textures: Default::default(),
            locale: system_locale(),
            timer: None,
            timers: Default::default(),
            editor: None,
            jobs: Default::default(),
        })
    }

    pub fn open(self, origin: Point<Pixels>, cx: &mut App) -> Result<WindowHandle<Self>> {
        self.open_at(origin, None, cx)
    }

    fn open_at(
        mut self,
        origin: Point<Pixels>,
        position: Option<(i32, i32)>,
        cx: &mut App,
    ) -> Result<WindowHandle<Self>> {
        let bounds = Bounds::new(origin, size(px(self.skin.width), px(self.skin.height)));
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
        cx.open_window(options, move |window, cx| {
            window.set_window_title("Stellarmeter");
            cx.new(|cx| {
                match desktop::setup(
                    window,
                    &self.path,
                    self.flags.desktop,
                    self.flags.through,
                    position,
                ) {
                    Ok(file) => {
                        cx.observe_window_bounds(window, move |this: &mut Widget, window, _| {
                            let position = desktop::bounds(window).and_then(|area| {
                                this.skin.ini.window_position(area);
                                desktop::save(area, &file)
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
                cx.observe_window_activation(window, |this: &mut Widget, window, cx| {
                    if !window.is_window_active() {
                        this.cancel_buttons(cx);
                        this.dismiss_editor(window, cx);
                    }
                })
                .detach();

                if let Ok(area) = desktop::bounds(window) {
                    self.skin.ini.window_position(area);
                }
                self.start_timer(window, cx);
                cx.defer_in(window, Widget::refresh);
                self
            })
        })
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
