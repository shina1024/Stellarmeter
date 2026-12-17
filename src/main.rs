mod background;
mod desktop;
mod formula;
mod ini;
mod measure;
mod meter;
mod metrics;
mod skin;

use anyhow::{Context as _, Result};
use chrono::{Local, Locale};
use gpui::{Context, prelude::*, *};
use meter::{Align, Kind};
use skin::Skin;
use std::{env, path::PathBuf, sync::Arc};

struct Widget {
    skin: Skin,
    locale: Locale,
    background: Option<Arc<RenderImage>>,
}

impl Widget {
    fn refresh(&mut self) -> Result<bool> {
        self.skin.measures.update(Local::now(), self.locale)
    }

    fn new(skin: Skin, background: Option<Arc<RenderImage>>, cx: &mut Context<Self>) -> Self {
        let locale = sys_locale::get_locale()
            .and_then(|s| Locale::try_from(s.replace('-', "_").as_str()).ok())
            .unwrap_or(Locale::en_US);
        let interval = skin.update;
        let mut widget = Self {
            skin,
            background,
            locale,
        };
        if let Err(error) = widget.refresh() {
            eprintln!("Measure failed: {error:#}");
        }
        let Some(interval) = interval else {
            return widget;
        };
        cx.spawn(async move |this, cx| {
            loop {
                Timer::after(interval).await;
                if this
                    .update(cx, |widget, cx| match widget.refresh() {
                        Ok(true) => cx.notify(),
                        Ok(false) => {}
                        Err(error) => eprintln!("Measure failed: {error:#}"),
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
        if let Some(path) = &self.background {
            root = root.child(img(path.clone()).absolute().top_0().left_0());
        }
        for meter in &self.skin.meters {
            let mut layer = div()
                .absolute()
                .left(px(meter.x))
                .top(px(meter.y))
                .w(px(meter.w))
                .h(px(meter.h))
                .bg(rgba(meter.color))
                .overflow_hidden();
            match &meter.kind {
                Kind::Solid => {}
                Kind::Bar {
                    key,
                    color,
                    vertical,
                } => {
                    let fraction = self.skin.measures.values[key].fraction as f32;
                    let fill = div().absolute().left_0().bottom_0().bg(rgba(*color));
                    layer = layer.child(if *vertical {
                        fill.w_full().h(px(meter.h * fraction))
                    } else {
                        fill.w(px(meter.w * fraction)).h_full()
                    });
                }
                Kind::String(label) => {
                    let value = label.text(&self.skin.measures.values);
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
            }
            root = root.child(layer);
        }
        root
    }
}

fn skin_path() -> Result<PathBuf> {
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
    let (mut desktop_mode, mut through, mut input) = (false, false, None);
    for arg in env::args_os().skip(1) {
        if arg == "--desktop" {
            desktop_mode = true;
        } else if arg == "--click-through" {
            through = true;
        } else if arg == "--help" {
            println!("Stellarmeter [--desktop] [--click-through] [skin.ini]");
            return Ok(());
        } else if input.is_none() && !arg.to_string_lossy().starts_with("--") {
            input = Some(PathBuf::from(arg));
        } else {
            anyhow::bail!("unexpected argument {arg:?}")
        }
    }
    let path = match input {
        Some(path) => path,
        None => skin_path()?,
    };
    let skin = Skin::load(&path).with_context(|| path.display().to_string())?;
    let background = background::load(&skin)?;
    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(|cx| cx.quit()).detach();
        let bounds = Bounds::centered(None, size(px(skin.width), px(skin.height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            focus: !desktop_mode && !through,
            window_background: WindowBackgroundAppearance::Transparent,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        if let Err(error) = cx.open_window(options, |window, cx| {
            window.set_window_title("Stellarmeter");
            cx.new(|cx| {
                match desktop::setup(window, &path, desktop_mode, through) {
                    Ok(file) => {
                        cx.observe_window_bounds(window, move |_, window, _| {
                            if let Err(error) = desktop::save(window, &file) {
                                eprintln!("Position: {error}")
                            }
                        })
                        .detach();
                    }
                    Err(error) => {
                        eprintln!("Window configuration failed: {error:#}");
                        cx.quit();
                    }
                }
                Widget::new(skin, background, cx)
            })
        }) {
            eprintln!("Failed to open widget: {error:#}");
            cx.quit();
        }
    });
    Ok(())
}
