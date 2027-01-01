mod background;
mod bang;
mod check;
mod cli;
use stellarmeter_platform::com;
mod config;
mod debug;
mod desktop;
mod displays;
mod editor;
mod effect;
mod fetch;
mod fonts;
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
use std::{path::PathBuf, rc::Rc};
use stellarmeter_core::{formula, pattern};

struct Widget {
    skin: Skin,
    closing: bool,
    active: bool,
    path: PathBuf,
    locale: Locale,
    rendering: RenderState,
    input: InputState,
    jobs: fetch::BackgroundJobs,
    timer: Option<Task<()>>,
    hotkeys: Option<Task<()>>,
    timers: timer::Timers,
    flags: cli::Flags,
    presentation: desktop::Presentation,
    focus: Option<FocusHandle>,
}

#[derive(Default)]
struct RenderState {
    background: Option<background::Background>,
    textures: view::Textures,
    composites: view::Composites,
    zoom: view::Zoom,
}

#[derive(Default)]
struct InputState {
    selection_drag: Option<desktop::selection::Drag>,
    selection_pending: bool,
    tooltips: desktop::Tooltips,
    mouse_capture: Option<input::ActiveMouseCapture>,
    file_drop: input::FileDropState,
    editor: Option<editor::Session>,
    fields: textedit::Fields,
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
            .sample_clipboard(self.flags.permissions.allow_clipboard, || {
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
        self.timer = self.skin.schedule.interval.map(|interval| {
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

    fn reset_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.timer = None;
        self.hotkeys = None;
        self.timers.clear();
        self.close_editor_silent(window, cx);
        crate::input::clear_drop_effect(window);
        self.input = InputState::default();
        self.skin.measures.stop_runs();
        self.jobs = fetch::BackgroundJobs::default();
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let zoom = self.presentation.zoom;
        let mut skin =
            Skin::prepare_window(&self.path, self.skin.ini.library(), self.flags.permissions)?;
        let area = desktop::bounds(window)?;
        skin.measures.services = self.skin.measures.services.clone();
        skin.ini.set_zoom_factor(zoom);
        self.presentation.position_vars(area, &mut skin.ini);
        skin.ini.window_settings = Some(self.window_settings());
        skin.finish_loading()?;
        fonts::load(&mut skin, cx);
        skin.measures.counter = self.skin.measures.counter;
        skin.measures.warn_disabled_scripts();
        if self.flags.permissions.allow_clipboard {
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
        self.rendering.background = image;
        self.reset_sessions(window, cx);
        self.skin = skin;
        self.rendering.zoom = Default::default();
        self.rendering.composites = Default::default();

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
    let platform: Rc<dyn Platform> = Rc::new(
        gpui_platform_windows::WindowsPlatform::new(false)
            .expect("failed to initialize Windows platform"),
    );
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
        cli::Command::Check(path, permissions) => check::run(&path, permissions)?,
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
