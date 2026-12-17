mod ini;
mod skin;

use anyhow::{Context as _, Result};
use chrono::{Local, Locale};
use gpui::{Context, prelude::*, *};
use skin::{Align, Skin};
use std::{env, path::PathBuf};

struct Widget {
    skin: Skin,
    locale: Locale,
    values: Vec<String>,
}

impl Widget {
    fn refresh(&mut self) -> bool {
        let now = Local::now();
        let mut changed = false;
        for (meter, value) in self.skin.meters.iter().zip(&mut self.values) {
            if let Some(label) = &meter.label {
                let next = label.text(now, self.locale);
                if next != *value {
                    *value = next;
                    changed = true;
                }
            }
        }
        changed
    }

    fn new(skin: Skin, cx: &mut Context<Self>) -> Self {
        let locale = sys_locale::get_locale()
            .and_then(|s| Locale::try_from(s.replace('-', "_").as_str()).ok())
            .unwrap_or(Locale::en_US);
        let interval = skin.update;
        let mut widget = Self {
            values: vec![String::new(); skin.meters.len()],
            skin,
            locale,
        };
        widget.refresh();
        cx.spawn(async move |this, cx| {
            loop {
                Timer::after(interval).await;
                if this
                    .update(cx, |widget, cx| {
                        if widget.refresh() {
                            cx.notify()
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        widget
    }
}

impl Render for Widget {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .window_control_area(WindowControlArea::Drag);
        if let Some(path) = &self.skin.background {
            root = root.child(img(path.clone()).absolute().top_0().left_0());
        }
        for (meter, value) in self.skin.meters.iter().zip(&self.values) {
            let mut layer = div()
                .absolute()
                .left(px(meter.x))
                .top(px(meter.y))
                .w(px(meter.w))
                .h(px(meter.h))
                .bg(rgba(meter.color))
                .overflow_hidden();
            if let Some(label) = &meter.label {
                let text = |offset: f32, color: u32| {
                    div()
                        .absolute()
                        .top(px(offset))
                        .left(px(offset))
                        .w_full()
                        .font_family(label.face.clone())
                        .text_size(px(label.size))
                        .line_height(px(meter.h))
                        .font_weight(if label.bold {
                            FontWeight::BOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_align(match label.align {
                            Align::Left => TextAlign::Left,
                            Align::Center => TextAlign::Center,
                            Align::Right => TextAlign::Right,
                        })
                        .whitespace_nowrap()
                        .text_color(rgba(color))
                        .child(value.clone())
                };
                if let Some(color) = label.shadow {
                    layer = layer.child(text(1., color));
                }
                layer = layer.child(text(0., label.color));
            }
            root = root.child(layer);
        }
        root
    }
}

fn skin_path() -> Result<PathBuf> {
    if let Some(path) = env::args_os().nth(1) {
        return Ok(path.into());
    }
    [
        ("USERPROFILE", "Documents/Rainmeter/Skins"),
        ("ProgramFiles", "Rainmeter/Defaults/Skins"),
    ]
    .into_iter()
    .filter_map(|(var, dir)| {
        env::var_os(var).map(|base| {
            PathBuf::from(base)
                .join(dir)
                .join("illustro/Clock/Clock.ini")
        })
    })
    .chain([PathBuf::from("examples/Clock.ini")])
    .find(|p| p.is_file())
    .context("Clock.ini not found. Run Stellarmeter.exe <path-to-skin.ini>")
}

fn main() -> Result<()> {
    let path = skin_path()?;
    let skin = Skin::load(&path).with_context(|| path.display().to_string())?;
    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(|cx| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(skin.width), px(skin.height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        if let Err(error) = cx.open_window(options, |window, cx| {
            window.set_window_title("Stellarmeter");
            cx.new(|cx| Widget::new(skin, cx))
        }) {
            eprintln!("Failed to open widget: {error:#}");
            cx.quit();
        }
    });
    Ok(())
}
