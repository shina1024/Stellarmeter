mod background;
mod bang;
mod check;
mod cli;
mod com;
mod config;
mod desktop;
mod displays;
mod editor;
mod fetch;
mod fonts;
mod formula;
mod host;
mod ini;
mod input;
mod launch;
mod layer;
mod manager;
mod measure;
mod meter;
mod metrics;
mod mouse_actions;
mod pattern;
mod persist;
mod placement;
mod raster;
mod recycle;
mod runtime;
mod section;
mod skin;
mod textedit;
mod timer;
mod vector;
mod view;

use anyhow::Result;
use chrono::{Local, Locale};
use gpui::{Context, *};
use skin::Skin;
use std::{path::PathBuf, sync::Arc};

struct Widget {
    skin: Skin,
    closing: bool,
    active: bool,
    path: PathBuf,
    locale: Locale,
    background: Option<Arc<RenderImage>>,
    textures: view::Textures,
    composites: view::Composites,
    zoom: view::Zoom,
    timer: Option<Task<()>>,
    timers: timer::Timers,
    flags: cli::Flags,
    presentation: desktop::Presentation,
    selection_drag: Option<desktop::selection::Drag>,
    selection_pending: bool,
    focus: Option<FocusHandle>,
    tooltips: desktop::Tooltips,
    mouse_capture: Option<input::ActiveMouseCapture>,
    file_drop: input::FileDropState,
    editor: Option<editor::Editor>,
    fields: textedit::Fields,
    jobs: std::collections::HashMap<String, (Arc<measure::Request>, Task<()>)>,
    pings: std::collections::HashMap<String, (Arc<measure::PingJob>, Task<()>)>,
    runs: std::collections::HashMap<String, (Arc<measure::RunJob>, Task<()>)>,
}

impl Widget {
    fn clock(&self) -> measure::Clock {
        measure::Clock {
            now: Local::now(),
            locale: self.locale,
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let clock = self.clock();
        match self.skin.tick_scheduled(clock, std::time::Instant::now()) {
            Ok(Some(effects)) => self.apply_effects(effects, window, cx),
            Ok(None) => {}
            Err(error) => eprintln!("Update failed: {error:#}"),
        }
    }
    fn start_timer(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.timer = self.skin.update.map(|interval| {
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor().timer(interval).await;
                    if this.update_in(cx, Self::refresh).is_err() {
                        break;
                    }
                }
            })
        });
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let zoom = self.presentation.zoom;
        let mut skin = Skin::load_in(&self.path, self.skin.ini.library())?;
        let area = desktop::bounds(window)?;
        skin.ini.set_zoom_factor(zoom);
        self.presentation.position_vars(area, &mut skin.ini);
        skin.measures.counter = self.skin.measures.counter;
        skin.measures.background_files = true;
        skin.measures.allow_scripts(self.flags.allow_script);
        skin.measures.allow_writes = self.flags.allow_write;
        skin.measures.allow_launch = self.flags.allow_launch;
        let effects = skin.tick(self.clock())?;
        fonts::load(&skin, cx);
        skin.layout(window)?;
        let image = background::load(&skin)?;
        let (width, height) = (skin.width * zoom, skin.height * zoom);
        raster::check_size(width.ceil() as u32, height.ceil() as u32)?;
        window.resize(size(px(width), px(height)));
        self.background = image;
        self.presentation.end_editor(window)?;
        self.editor = None;
        self.fields = Default::default();
        self.tooltips = Default::default();
        self.mouse_capture = None;
        self.file_drop = Default::default();
        self.skin.measures.stop_runs();
        self.skin = skin;
        self.zoom = Default::default();
        self.composites = Default::default();
        self.jobs.clear();
        self.pings.clear();
        self.runs.clear();
        self.timers.clear();
        self.start_timer(window, cx);
        self.apply_effects(effects, window, cx);
        cx.notify();
        Ok(())
    }
}

fn system_locale() -> Locale {
    sys_locale::get_locale()
        .and_then(|s| Locale::try_from(s.replace('-', "_").as_str()).ok())
        .unwrap_or(Locale::en_US)
}

fn run_app(start: impl FnOnce(&mut gpui::App) + 'static) {
    let platform = gpui_platform::current_platform(false);
    let fonts = platform.text_system();
    gpui::Application::with_platform(platform).run(move |cx| {
        cx.set_global(view::Fonts(fonts));
        host::install(cx);
        start(cx);
    });
}

fn main() -> Result<()> {
    let cli = cli::Command::parse(std::env::args_os().skip(1))?;
    match cli {
        cli::Command::Help => println!("{}", cli::USAGE),
        cli::Command::Check(path) => check::run(&path)?,
        cli::Command::Manage(folder, flags) => run_app(move |cx| {
            manager::open(folder, flags, cx);
        }),
        cli::Command::Show(paths, flags) => {
            let widgets = paths
                .into_iter()
                .map(|path| Widget::load(path, flags))
                .collect::<Result<Vec<_>>>()?;
            run_app(move |cx| {
                host::open_all(widgets, cx);
            });
        }
    }
    Ok(())
}
