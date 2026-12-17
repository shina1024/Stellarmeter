mod background;
mod bang;
mod desktop;
mod editor;
mod fetch;
mod formula;
mod ini;
mod input;
mod launch;
mod layer;
mod measure;
mod meter;
mod metrics;
mod runtime;
mod section;
mod skin;
mod view;

use anyhow::{Context as _, Result};
use chrono::{Local, Locale};
use gpui::{Context, prelude::*, *};
use skin::Skin;
use std::{env, path::PathBuf, sync::Arc};

struct Widget {
    skin: Skin,
    path: PathBuf,
    locale: Locale,
    background: Option<Arc<RenderImage>>,
    timer: Option<Task<()>>,
    allow_web: bool,
    allow_launch: bool,
    editor: Option<editor::Editor>,
    jobs: std::collections::HashMap<String, (Arc<measure::Request>, Task<()>)>,
}

impl Widget {
    fn clock(&self) -> measure::Clock {
        measure::Clock {
            now: Local::now(),
            locale: self.locale,
        }
    }

    fn refresh(&mut self, cx: &mut Context<Self>) -> Result<bool> {
        let changed = self.skin.tick(self.clock())?;
        self.fetch(cx);
        Ok(changed)
    }

    fn new(
        skin: Skin,
        path: PathBuf,
        allow_web: bool,
        allow_launch: bool,
        background: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = sys_locale::get_locale()
            .and_then(|s| Locale::try_from(s.replace('-', "_").as_str()).ok())
            .unwrap_or(Locale::en_US);
        let mut widget = Self {
            skin,
            path,
            background,
            locale,
            timer: None,
            allow_web,
            allow_launch,
            editor: None,
            jobs: Default::default(),
        };
        if let Err(error) = widget.refresh(cx) {
            eprintln!("Measure failed: {error:#}");
        }
        widget.start_timer(cx);
        widget
    }

    fn start_timer(&mut self, cx: &mut Context<Self>) {
        self.timer = self.skin.update.map(|interval| {
            cx.spawn(async move |this, cx| {
                loop {
                    Timer::after(interval).await;
                    if this
                        .update(cx, |widget, cx| match widget.refresh(cx) {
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
        });
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let mut skin = Skin::load(&self.path)?;
        skin.measures.counter = self.skin.measures.counter;
        skin.tick(self.clock())?;
        let image = background::load(&skin)?;
        window.resize(size(px(skin.width), px(skin.height)));
        self.background = image;
        self.editor = None;
        self.skin = skin;
        self.jobs.clear();
        self.fetch(cx);
        self.start_timer(cx);
        cx.notify();
        Ok(())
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
    let mut allow_web = false;
    let mut allow_launch = false;
    for arg in env::args_os().skip(1) {
        if arg == "--desktop" {
            desktop_mode = true;
        } else if arg == "--click-through" {
            through = true;
        } else if arg == "--allow-web" {
            allow_web = true;
        } else if arg == "--allow-launch" {
            allow_launch = true;
        } else if arg == "--help" {
            println!(
                "Stellarmeter [--desktop] [--click-through] [--allow-web] [--allow-launch] [skin.ini]"
            );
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
                cx.observe_window_activation(window, |this: &mut Widget, window, cx| {
                    if !window.is_window_active() {
                        this.dismiss_editor(window, cx);
                    }
                })
                .detach();
                Widget::new(skin, path, allow_web, allow_launch, background, cx)
            })
        }) {
            eprintln!("Failed to open widget: {error:#}");
            cx.quit();
        }
    });
    Ok(())
}
