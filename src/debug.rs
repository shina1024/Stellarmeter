use crate::theme;
use crate::{Widget, config, language};
use chrono::Local;
use gpui::{prelude::*, *};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Duration,
};

const MAX_LOG: usize = 200;

#[derive(Clone)]
struct LogEntry {
    level: &'static str,
    time: String,
    source: String,
    message: String,
}

static LOG: OnceLock<Mutex<VecDeque<LogEntry>>> = OnceLock::new();

fn logs() -> &'static Mutex<VecDeque<LogEntry>> {
    LOG.get_or_init(|| Mutex::new(VecDeque::new()))
}

pub fn push_log(level: &'static str, source: impl Into<String>, message: impl Into<String>) {
    let mut logs = logs().lock().unwrap_or_else(|error| error.into_inner());
    if logs.len() == MAX_LOG {
        logs.pop_front();
    }
    logs.push_back(LogEntry {
        level,
        time: Local::now().format("%H:%M:%S%.3f").to_string(),
        source: source.into(),
        message: message.into(),
    });
}

fn log_entries() -> Vec<LogEntry> {
    logs()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .iter()
        .cloned()
        .collect()
}

#[cfg(test)]
pub(crate) fn test_log_messages() -> Vec<String> {
    log_entries()
        .into_iter()
        .map(|entry| entry.message)
        .collect()
}

#[cfg(test)]
pub(crate) fn test_log_entries() -> Vec<(String, String)> {
    log_entries()
        .into_iter()
        .map(|entry| (entry.source, entry.message))
        .collect()
}

fn rtl_row<T: Styled + FluentBuilder>(row: T) -> T {
    row.when(language::is_rtl(), |row| row.flex_row_reverse())
}

fn level_color(level: &str) -> u32 {
    match level {
        "Error" => theme::error(),
        "Warning" => theme::warning(),
        "Debug" => theme::accent(),
        _ => theme::text(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Log,
    Skins,
    Display,
    Network,
    Plugins,
}

impl Tab {
    const ALL: [Self; 5] = [
        Self::Log,
        Self::Skins,
        Self::Display,
        Self::Network,
        Self::Plugins,
    ];

    fn parse(name: Option<&str>) -> Self {
        match name {
            Some(name)
                if name.eq_ignore_ascii_case("skin")
                    || name.eq_ignore_ascii_case("skins")
                    || name.eq_ignore_ascii_case("measures") =>
            {
                Self::Skins
            }
            Some(name) if name.eq_ignore_ascii_case("display") => Self::Display,
            Some(name) if name.eq_ignore_ascii_case("network") => Self::Network,
            Some(name) if name.eq_ignore_ascii_case("plugins") => Self::Plugins,
            _ => Self::Log,
        }
    }

    fn label(self) -> String {
        match self {
            Self::Log => language::text(language::id::LOG),
            Self::Skins => language::text(language::id::SKINS),
            Self::Display => language::text(language::id::DISPLAY),
            Self::Network => language::text(language::id::NETWORK),
            Self::Plugins => language::text(language::id::PLUGINS),
        }
    }
}

struct AboutWindow {
    focus: FocusHandle,
}

struct DebugWindow {
    tab: Tab,
    selected_config: Option<String>,
    focus: FocusHandle,
}

#[derive(Clone)]
struct SkinInfo {
    config: String,
    file: String,
    path: PathBuf,
    base_width: f32,
    base_height: f32,
    width: f32,
    height: f32,
    zoom: f32,
    update: Option<Duration>,
}

fn about_title() -> String {
    language::text(language::id::ABOUT_STELLARMETER)
}

fn debug_title() -> String {
    language::text(language::id::DEBUG_STELLARMETER)
}

fn open_about_window(cx: &mut App) -> Task<anyhow::Result<WindowHandle<AboutWindow>>> {
    let bounds = Bounds::centered(None, size(px(420.), px(250.)), cx);
    let title = about_title();
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(420.), px(250.))),
        is_resizable: false,
        ..Default::default()
    };
    crate::desktop::titlebar::prepare(&title, &mut options);
    cx.open_window(options, move |window, cx| {
        window.set_window_title(&title);
        crate::theme::observe(window);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            AboutWindow { focus }
        })
    })
}

pub fn open_about(cx: &mut App) {
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
        .next()
    {
        let _ = handle.update(cx, |this, window, cx| {
            window.activate_window();
            window.focus(&this.focus, cx);
            cx.notify();
        });
        return;
    }
    let opening = open_about_window(cx);
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|_| {
            if let Err(error) = result {
                eprintln!("Failed to open About: {error:#}");
            }
        });
    })
    .detach();
}

fn open_debug_window(
    tab: Tab,
    config: Option<String>,
    cx: &mut App,
) -> Task<anyhow::Result<WindowHandle<DebugWindow>>> {
    let bounds = Bounds::centered(None, size(px(760.), px(520.)), cx);
    let title = debug_title();
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(560.), px(360.))),
        ..Default::default()
    };
    crate::desktop::titlebar::prepare(&title, &mut options);
    cx.open_window(options, move |window, cx| {
        window.set_window_title(&title);
        crate::theme::observe(window);
        cx.new(|cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            DebugWindow {
                tab,
                selected_config: config,
                focus,
            }
        })
    })
}

pub fn open_debug(tab: Option<&str>, config: Option<&str>, cx: &mut App) {
    let tab = Tab::parse(tab);
    let config = config.map(str::to_owned);
    if let Some(handle) = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
        .next()
    {
        let _ = handle.update(cx, |this, window, cx| {
            this.tab = tab;
            if let Some(config) = config.as_ref() {
                this.selected_config = Some(config.clone());
            }
            window.activate_window();
            window.focus(&this.focus, cx);
            cx.notify();
        });
        return;
    }
    let opening = open_debug_window(tab, config, cx);
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|_| {
            if let Err(error) = result {
                eprintln!("Failed to open Debug: {error:#}");
            }
        });
    })
    .detach();
}

pub(crate) fn reopen_for_language(cx: &mut App) {
    let debug = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
        .collect::<Vec<_>>();
    let about = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
        .collect::<Vec<_>>();
    let debug_state = debug.first().and_then(|handle| {
        handle
            .read(cx)
            .ok()
            .map(|window| (window.tab, window.selected_config.clone()))
    });
    let about_open = !about.is_empty();
    if debug_state.is_none() && !about_open {
        return;
    }
    let debug_opening = debug_state.map(|(tab, config)| open_debug_window(tab, config, cx));
    let about_opening = about_open.then(|| open_about_window(cx));
    cx.spawn(async move |cx| {
        let debug_result = match debug_opening {
            Some(opening) => Some(opening.await),
            None => None,
        };
        let about_result = match about_opening {
            Some(opening) => Some(opening.await),
            None => None,
        };
        let debug_opened = debug_result.as_ref().is_some_and(|result| result.is_ok());
        let about_opened = about_result.as_ref().is_some_and(|result| result.is_ok());
        if let Some(Err(error)) = &debug_result {
            eprintln!("Failed to reopen Debug: {error:#}");
        }
        if let Some(Err(error)) = &about_result {
            eprintln!("Failed to reopen About: {error:#}");
        }
        cx.update(|cx| {
            if debug_opened {
                for handle in debug {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
            if about_opened {
                for handle in about {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }
        });
    })
    .detach();
}

pub fn refresh(cx: &mut App) {
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
    {
        let _ = handle.update(cx, |_, _, cx| cx.notify());
    }
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
    {
        let _ = handle.update(cx, |_, _, cx| cx.notify());
    }
}

pub fn refresh_language(cx: &mut App) {
    let debug = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
        .collect::<Vec<_>>();
    let about = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
        .collect::<Vec<_>>();
    let debug_title = language::text(language::id::DEBUG_STELLARMETER);
    let about_title = language::text(language::id::ABOUT_STELLARMETER);
    cx.defer(move |cx| {
        for window in debug {
            let _ = window.update(cx, |_, window, cx| {
                window.set_window_title(&debug_title);
                cx.notify();
            });
        }
        for window in about {
            let _ = window.update(cx, |_, window, cx| {
                window.set_window_title(&about_title);
                cx.notify();
            });
        }
    });
}

pub fn apply_theme(cx: &mut App) {
    let debug = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
        .collect::<Vec<_>>();
    let about = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
        .collect::<Vec<_>>();
    cx.defer(move |cx| {
        for window in debug {
            let _ = window.update(cx, |_, window, _| crate::theme::apply_window(window));
        }
        for window in about {
            let _ = window.update(cx, |_, window, _| crate::theme::apply_window(window));
        }
    });
}

pub fn close_all(cx: &mut App) {
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<DebugWindow>())
    {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<AboutWindow>())
    {
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }
}

impl AboutWindow {
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, _: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            window.remove_window();
        }
    }
}

impl Render for AboutWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("about-window")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(theme::base()))
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(rgb(theme::text()))
            .when(language::is_rtl(), |root| root.text_align(TextAlign::Right))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if crate::desktop::titlebar::enabled() {
            root = root.child(crate::desktop::titlebar::render(
                about_title(),
                window,
                false,
            ));
        }
        root.child(
            div()
                .flex_1()
                .min_h(px(0.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(24.))
                .child(
                    div()
                        .text_size(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .child("Stellarmeter"),
                )
                .child(
                    div()
                        .text_color(rgb(theme::accent()))
                        .child(language::format(
                            language::id::VERSION_FORMAT,
                            &[env!("CARGO_PKG_VERSION")],
                        )),
                )
                .child(
                    div()
                        .text_color(rgb(theme::muted()))
                        .child(language::text(language::id::TAGLINE)),
                )
                .child(div().flex_1())
                .child(
                    if language::is_rtl() {
                        rtl_row(div().flex()).justify_start()
                    } else {
                        rtl_row(div().flex()).justify_end()
                    }
                    .child(
                        div()
                            .id("about-close")
                            .h(px(34.))
                            .px(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .border_1()
                            .border_color(rgb(theme::border()))
                            .bg(rgb(theme::panel()))
                            .font_weight(FontWeight::SEMIBOLD)
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme::hover())))
                            .active(|style| style.bg(rgb(theme::pressed())))
                            .on_click(cx.listener(|_, _, window, _| window.remove_window()))
                            .child(language::text(language::id::CLOSE)),
                    ),
                ),
        )
    }
}

impl DebugWindow {
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, _: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            window.remove_window();
        }
    }

    fn tabs(&self, cx: &mut Context<Self>) -> Div {
        let mut row = rtl_row(div().flex())
            .items_center()
            .gap(px(4.))
            .px(px(16.))
            .pt(px(12.))
            .border_b_1()
            .border_color(rgb(theme::border()));
        for tab in Tab::ALL {
            let selected = self.tab == tab;
            row = row.child(
                div()
                    .id(("debug-tab", tab as usize))
                    .h(px(34.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if selected {
                        theme::accent()
                    } else {
                        theme::border()
                    }))
                    .bg(rgb(if selected {
                        theme::selection()
                    } else {
                        theme::panel()
                    }))
                    .text_color(rgb(if selected {
                        theme::text()
                    } else {
                        theme::muted()
                    }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover())))
                    .active(|style| style.bg(rgb(theme::pressed())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = tab;
                        cx.notify();
                    }))
                    .child(tab.label()),
            );
        }
        row
    }

    fn log_content(&self) -> Div {
        let entries = log_entries();
        let mut body = div()
            .id("debug-log")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .overflow_y_scroll();
        if entries.is_empty() {
            body = body.child(hint(language::text(language::id::NO_LOG_MESSAGES)));
        }
        for entry in entries {
            let level = match entry.level {
                "Error" => language::text(language::id::ERROR),
                "Warning" => language::text(language::id::WARNING),
                "Notice" => language::text(language::id::NOTICE),
                "Debug" => language::text(language::id::DEBUG),
                _ => entry.level.to_owned(),
            };
            body = body.child(
                rtl_row(div().flex())
                    .items_start()
                    .gap(px(12.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .w(px(82.))
                            .flex_none()
                            .text_color(rgb(theme::muted()))
                            .child(entry.time),
                    )
                    .child(
                        div()
                            .w(px(62.))
                            .flex_none()
                            .text_color(rgb(level_color(entry.level)))
                            .child(level),
                    )
                    .child(div().flex_1().min_w(px(0.)).child(entry.message))
                    .child(
                        div()
                            .w(px(210.))
                            .flex_none()
                            .truncate()
                            .text_color(rgb(theme::muted()))
                            .child(entry.source),
                    ),
            );
        }
        div().size_full().child(body)
    }

    fn skins_content(&self, active: &[SkinInfo], cx: &mut Context<Self>) -> Div {
        if active.is_empty() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(hint(language::text(language::id::NO_ACTIVE_SKINS)));
        }
        let selected = self
            .selected_config
            .as_deref()
            .and_then(|wanted| active.iter().position(|skin| matches_config(skin, wanted)))
            .unwrap_or(0);
        let mut list = div()
            .id("debug-skin-list")
            .w(px(240.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .overflow_y_scroll();
        list = if language::is_rtl() {
            list.pl(px(12.))
        } else {
            list.pr(px(12.))
        };
        for (index, skin) in active.iter().enumerate() {
            let config = skin.config.clone();
            let is_selected = index == selected;
            list = list.child(
                div()
                    .id(("debug-skin", index))
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .p(px(10.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if is_selected {
                        theme::accent()
                    } else {
                        theme::panel()
                    }))
                    .bg(rgb(if is_selected {
                        theme::selection()
                    } else {
                        theme::panel()
                    }))
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(theme::hover())))
                    .active(|style| style.bg(rgb(theme::pressed())))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected_config = Some(config.clone());
                        cx.notify();
                    }))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(skin.config.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(theme::muted()))
                            .child(skin.file.clone()),
                    ),
            );
        }
        let skin = &active[selected];
        let update = skin
            .update
            .map(|duration| format!("{:.2} s", duration.as_secs_f32()))
            .unwrap_or_else(|| language::text(language::id::DISABLED));
        let details = div()
            .id("debug-skin-details")
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .overflow_y_scroll()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(skin.config.clone()),
            )
            .child(detail_row(
                language::text(language::id::FILE),
                skin.file.clone(),
            ))
            .child(detail_row(
                language::text(language::id::PATH),
                skin.path.display().to_string(),
            ))
            .child(detail_row(
                language::text(language::id::SIZE),
                format!(
                    "{:.0} x {:.0} px (base {:.0} x {:.0})",
                    skin.width, skin.height, skin.base_width, skin.base_height
                ),
            ))
            .child(detail_row(
                language::text(language::id::ZOOM),
                format!("{:.0}%", skin.zoom * 100.0),
            ))
            .child(detail_row(language::text(language::id::UPDATE), update));
        rtl_row(div().size_full().flex())
            .gap(px(16.))
            .child(list)
            .child(details)
    }

    fn display_content(&self, cx: &mut Context<Self>) -> Div {
        let mut body = div()
            .id("debug-display")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .overflow_y_scroll();
        let displays = cx.displays();
        if displays.is_empty() {
            body = body.child(hint(language::text(language::id::NO_DISPLAYS)));
        }
        for (index, display) in displays.iter().enumerate() {
            let bounds = display.bounds();
            let visible = display.visible_bounds();
            let refresh = display
                .refresh_interval()
                .map(|interval| format!("{:.2} ms", interval.as_secs_f32() * 1000.0))
                .unwrap_or_else(|| language::text(language::id::UNKNOWN));
            body = body.child(
                div()
                    .p(px(12.))
                    .rounded(px(8.))
                    .bg(rgb(theme::panel()))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(div().font_weight(FontWeight::BOLD).child(language::format(
                        language::id::DISPLAY_FORMAT,
                        &[&(index + 1).to_string()],
                    )))
                    .child(detail_row(
                        language::text(language::id::BOUNDS),
                        format!(
                            "{:.0}, {:.0}  {:.0} x {:.0}",
                            bounds.origin.x.as_f32(),
                            bounds.origin.y.as_f32(),
                            bounds.size.width.as_f32(),
                            bounds.size.height.as_f32()
                        ),
                    ))
                    .child(detail_row(
                        language::text(language::id::WORK_AREA),
                        format!(
                            "{:.0}, {:.0}  {:.0} x {:.0}",
                            visible.origin.x.as_f32(),
                            visible.origin.y.as_f32(),
                            visible.size.width.as_f32(),
                            visible.size.height.as_f32()
                        ),
                    ))
                    .child(detail_row(
                        language::text(language::id::REFRESH_RATE),
                        refresh,
                    )),
            );
        }
        div().size_full().child(body)
    }

    fn network_content(&self, cx: &mut Context<Self>) -> Div {
        let path = config::settings().map(|settings| settings.join("Rainmeter.stats"));
        let path_text = path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| language::text(language::id::UNKNOWN));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child(language::text(language::id::NETWORK_STATISTICS)),
            )
            .child(detail_row(
                language::text(language::id::STATISTICS_FILE),
                path_text,
            ))
            .child(hint(language::text(language::id::NETWORK_STATS_HINT)))
            .child(
                div().child(
                    div()
                        .id("reset-network-stats")
                        .h(px(34.))
                        .px(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .border_1()
                        .border_color(rgb(theme::border()))
                        .bg(rgb(theme::panel()))
                        .font_weight(FontWeight::SEMIBOLD)
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme::hover())))
                        .active(|style| style.bg(rgb(theme::pressed())))
                        .on_click(cx.listener(|_, _, _, cx| {
                            crate::measure::reset_network_stats();
                            cx.notify();
                        }))
                        .child(language::text(language::id::RESET_STATISTICS)),
                ),
            )
    }

    fn plugins_content(&self) -> Div {
        let plugins = [
            "ActionTimer",
            "AdvancedCPU",
            "AudioLevel",
            "CoreTemp",
            "FileView",
            "FolderInfo",
            "InputText",
            "MediaKey",
            "NowPlaying",
            "PerfMon",
            "Ping",
            "Power",
            "Process",
            "Quote",
            "RecycleManager",
            "ResMon",
            "RunCommand",
            "SpeedFan",
            "UsageMonitor",
            "WebParser",
            "WifiStatus",
            "WindowMessage",
            "Win7Audio",
        ];
        let mut body = div()
            .id("debug-plugins")
            .size_full()
            .flex()
            .flex_col()
            .gap(px(6.))
            .overflow_y_scroll();
        for plugin in plugins {
            body = body.child(
                rtl_row(div().flex())
                    .items_center()
                    .gap(px(12.))
                    .p(px(10.))
                    .rounded(px(7.))
                    .bg(rgb(theme::panel()))
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(plugin),
                    )
                    .child(
                        div()
                            .text_color(rgb(theme::accent()))
                            .child(language::text(language::id::BUILT_IN)),
                    ),
            );
        }
        div().size_full().child(body)
    }
}

impl Render for DebugWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match self.tab {
            Tab::Log => self.log_content(),
            Tab::Skins => {
                let active = active_skins(cx);
                self.skins_content(&active, cx)
            }
            Tab::Display => self.display_content(cx),
            Tab::Network => self.network_content(cx),
            Tab::Plugins => self.plugins_content(),
        };
        let mut root = div()
            .id("debug-window")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(theme::base()))
            .font_family("Yu Gothic UI")
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(rgb(theme::text()))
            .when(language::is_rtl(), |root| root.text_align(TextAlign::Right))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if crate::desktop::titlebar::enabled() {
            root = root.child(crate::desktop::titlebar::render(
                debug_title(),
                window,
                true,
            ));
        }
        root.child(self.tabs(cx))
            .child(div().flex_1().min_h(px(0.)).p(px(18.)).child(content))
    }
}

fn hint(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(rgb(theme::muted()))
        .child(label.into())
}

fn detail_row(label: impl Into<SharedString>, value: String) -> Div {
    let label = label.into();
    rtl_row(div().flex())
        .gap(px(12.))
        .text_size(px(13.))
        .child(
            div()
                .w(px(112.))
                .flex_none()
                .text_color(rgb(theme::muted()))
                .child(label),
        )
        .child(div().flex_1().min_w(px(0.)).child(value))
}

fn active_skins(cx: &App) -> Vec<SkinInfo> {
    let mut skins: Vec<_> = cx
        .windows()
        .into_iter()
        .filter_map(|handle| handle.downcast::<Widget>())
        .filter_map(|handle| {
            handle.read(cx).ok().map(|widget| {
                let config = widget
                    .skin
                    .ini
                    .variable("currentconfig")
                    .map(str::to_owned)
                    .or_else(|| {
                        widget
                            .path
                            .parent()
                            .and_then(|path| path.file_name())
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_default();
                let file = widget
                    .skin
                    .ini
                    .variable("currentfile")
                    .map(str::to_owned)
                    .or_else(|| {
                        widget
                            .path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_default();
                let zoom = widget.presentation.zoom;
                SkinInfo {
                    config,
                    file,
                    path: widget.path.clone(),
                    base_width: widget.skin.width,
                    base_height: widget.skin.height,
                    width: widget.skin.width * zoom,
                    height: widget.skin.height * zoom,
                    zoom,
                    update: widget.skin.schedule.interval,
                }
            })
        })
        .collect();
    skins.sort_by_key(|skin| skin.config.to_lowercase());
    skins
}

fn matches_config(skin: &SkinInfo, wanted: &str) -> bool {
    if config::same_name(&skin.config, wanted) {
        return true;
    }
    let wanted = wanted.replace('/', "\\").trim_matches('\\').to_lowercase();
    let path = skin
        .path
        .to_string_lossy()
        .replace('/', "\\")
        .to_lowercase();
    path == wanted || path.ends_with(&format!("\\{wanted}"))
}

#[cfg(test)]
mod tests {
    use super::Tab;

    #[test]
    fn debug_tab_aliases_match_rainmeter() {
        assert_eq!(Tab::parse(None), Tab::Log);
        assert_eq!(Tab::parse(Some("Log")), Tab::Log);
        assert_eq!(Tab::parse(Some("Skin")), Tab::Skins);
        assert_eq!(Tab::parse(Some("Skins")), Tab::Skins);
        assert_eq!(Tab::parse(Some("Measures")), Tab::Skins);
        assert_eq!(Tab::parse(Some("Display")), Tab::Display);
        assert_eq!(Tab::parse(Some("Network")), Tab::Network);
        assert_eq!(Tab::parse(Some("Plugins")), Tab::Plugins);
        assert_eq!(Tab::parse(Some("Unknown")), Tab::Log);
    }
}
