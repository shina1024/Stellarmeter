mod background;
mod bang;
mod check;
mod cli;
mod com;
mod config;
mod debug;
mod desktop;
mod displays;
mod editor;
mod fetch;
mod fonts;
mod formula;
mod gamemode;
mod host;
mod ini;
mod input;
mod language;
mod launch;
mod layer;
mod layout;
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
mod restart;
mod runtime;
mod section;
mod skin;
mod textedit;
mod theme;
mod timer;
mod tray;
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
    background: Option<background::Background>,
    textures: view::Textures,
    composites: view::Composites,
    zoom: view::Zoom,
    timer: Option<Task<()>>,
    hotkeys: Option<Task<()>>,
    timers: timer::Timers,
    flags: cli::Flags,
    presentation: desktop::Presentation,
    selection_drag: Option<desktop::selection::Drag>,
    selection_pending: bool,
    focus: Option<FocusHandle>,
    tooltips: desktop::Tooltips,
    mouse_capture: Option<input::ActiveMouseCapture>,
    file_drop: input::FileDropState,
    editor: Option<editor::Session>,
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
        self.skin
            .measures
            .sample_clipboard(self.flags.allow_clipboard, || {
                cx.read_from_clipboard().and_then(|item| item.text())
            });
        let result = {
            let measure = |label: &meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> Result<(f32, f32)> {
                Ok(view::measure_text(window, label, text, wrap, accurate))
            };
            self.skin
                .tick_scheduled_measured(clock, std::time::Instant::now(), Some(&measure))
        };
        match result {
            Ok(Some(effects)) => self.apply_effects(effects, window, cx),
            Ok(None) => {}
            Err(error) => eprintln!("Update failed: {error:#}"),
        }
    }
    fn start_timer(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.hotkeys = self.skin.measures.has_hotkeys().then(|| {
            cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(16))
                        .await;
                    if this
                        .update_in(cx, |widget, window, cx| {
                            for (name, action) in widget
                                .skin
                                .measures
                                .hotkey_actions(std::time::Instant::now())
                            {
                                if widget.closing {
                                    break;
                                }
                                widget.run_action(&name, &action, window, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
        });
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
        let mut skin = Skin::prepare_window(&self.path, self.skin.ini.library())?;
        let area = desktop::bounds(window)?;
        skin.ini.set_zoom_factor(zoom);
        self.presentation.position_vars(area, &mut skin.ini);
        skin.ini.window_settings = Some(self.window_settings());
        skin.finish_loading()?;
        fonts::load(&mut skin, cx);
        skin.measures.counter = self.skin.measures.counter;
        skin.measures.background_files = true;
        skin.measures.allow_scripts(self.flags.allow_script);
        skin.measures.allow_writes = self.flags.allow_write;
        skin.measures.allow_web = self.flags.allow_web;
        skin.measures.allow_launch = self.flags.allow_launch;
        if self.flags.allow_clipboard {
            skin.measures.restore_clipboard(&self.skin.measures);
            skin.measures.sample_clipboard(true, || {
                cx.read_from_clipboard().and_then(|item| item.text())
            });
        }
        let mut effects = {
            let measure = |label: &meter::Label,
                           text: &str,
                           wrap: Option<f32>,
                           accurate: bool|
             -> Result<(f32, f32)> {
                Ok(view::measure_text(window, label, text, wrap, accurate))
            };
            skin.tick_measured(self.clock(), Some(&measure))?
        };
        if effects.refresh {
            effects.refresh = false;
            crate::debug::push_log(
                "Warning",
                self.path.display().to_string(),
                "Ignored a second !Refresh while reloading the skin",
            );
        }
        skin.layout(window)?;
        let image = background::load(&skin)?;
        let (width, height) = (skin.width * zoom, skin.height * zoom);
        raster::check_size(width.ceil() as u32, height.ceil() as u32)?;
        window.resize(size(px(width), px(height)));
        self.background = image;
        self.close_editor_silent(window, cx);
        self.fields = Default::default();
        self.tooltips = Default::default();
        self.mouse_capture = None;
        crate::input::clear_drop_effect(window);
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

fn configure_software_rendering() {
    let software = !config::GlobalSettings::load().hardware_acceleration;
    // SAFETY: this runs on the main thread before the GPUI runtime or any worker threads start.
    unsafe {
        std::env::set_var(
            "STELLARMETER_SOFTWARE_RENDERING",
            if software { "1" } else { "0" },
        );
    }
}

fn run_app(flags: cli::Flags, start: impl FnOnce(&mut gpui::App) + 'static) {
    gpui_platform_windows::drop_effect::set_drop_effect_provider(Some(Box::new(
        input::drop_effect_for_window,
    )));
    let platform = gpui_platform::current_platform(false);
    let fonts = platform.text_system();
    gpui::Application::with_platform(platform).run(move |cx| {
        cx.set_global(view::Fonts(fonts));
        cx.set_global(view::Devices::current());
        host::install(cx, flags);
        start(cx);
    });
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).collect::<Vec<_>>();
    restart::wait_if_requested(&mut args)?;
    let cli = cli::Command::parse(args)?;
    let _devices = view::Devices::current();
    match cli {
        cli::Command::Help => println!("{}", cli::USAGE),
        cli::Command::Check(path) => check::run(&path)?,
        cli::Command::Manage(folder, flags) => {
            configure_software_rendering();
            run_app(flags, move |cx| {
                manager::open(folder, flags, cx);
            });
        }
        cli::Command::Show(paths, flags) => {
            configure_software_rendering();
            let widgets = paths
                .into_iter()
                .map(|path| Widget::load(path, flags))
                .collect::<Result<Vec<_>>>()?;
            run_app(flags, move |cx| {
                host::open_all(widgets, cx);
            });
        }
    }
    Ok(())
}
