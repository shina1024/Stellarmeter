use crate::{
    Widget,
    bang::{Bang, HostAction},
    cli::Flags,
    config, manager,
    section::Target,
};
use anyhow::{Context as _, Result};
use gpui::{App, Bounds, Global, Pixels, Window, WindowHandle, point, px};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
};

const MAX_BATCHES: usize = 256;
const MAX_ACTIONS: usize = 4096;

#[derive(Clone)]
struct Source {
    library: PathBuf,
    flags: Flags,
    bounds: Bounds<Pixels>,
    owner: Option<isize>,
}

#[derive(Default)]
pub(super) struct Dispatcher {
    queue: VecDeque<(Source, HostAction)>,
    refreshed: HashSet<PathBuf>,
    count: usize,
    batches: usize,
    rescan: bool,
    quitting: bool,
}

impl Global for Dispatcher {}

impl Dispatcher {
    fn next(&mut self, blocks_quit: impl Fn() -> bool) -> Option<(Source, HostAction)> {
        while let Some((source, action)) = self.queue.pop_front() {
            if matches!(action, HostAction::Quit) && blocks_quit() {
                continue;
            }
            return Some((source, action));
        }
        None
    }

    fn enqueue(&mut self, source: Source, actions: Vec<HostAction>) -> bool {
        if self.quitting || actions.is_empty() {
            return false;
        }
        if self.batches >= MAX_BATCHES || actions.len() > MAX_ACTIONS - self.count {
            eprintln!(
                "Stopping a loop of skin commands after {} actions in {} batches",
                self.count, self.batches
            );
            return false;
        }
        let idle = self.count == 0;
        self.count += actions.len();
        self.batches += 1;
        self.queue
            .extend(actions.into_iter().map(|action| (source.clone(), action)));
        idle
    }
}

pub(super) fn idle(cx: &App) -> bool {
    cx.global::<Dispatcher>().count == 0
}

pub(super) fn resume(cx: &mut App) {
    if !super::pending(cx) && !idle(cx) {
        cx.defer(dispatch);
    }
}

impl Widget {
    pub fn post(&self, actions: Vec<HostAction>, window: &Window, cx: &mut App) {
        let Some(library) = self.skin.ini.library() else {
            return;
        };
        let source = Source {
            library: library.to_owned(),
            flags: self.flags,
            bounds: window.bounds(),
            owner: crate::desktop::handle(window)
                .ok()
                .map(|handle| handle.0 as isize),
        };
        if cx.global_mut::<Dispatcher>().enqueue(source, actions) {
            resume(cx);
        }
    }
}

fn dispatch(cx: &mut App) {
    if super::pending(cx) {
        return;
    }
    let bus = cx.global_mut::<Dispatcher>();
    let Some((source, action)) = bus.next(crate::gamemode::blocks_quit) else {
        let rescan = bus.rescan;
        *bus = Dispatcher::default();
        manager::synchronize(rescan, cx);
        super::quit_if_idle(cx);
        return;
    };
    let result = match action {
        HostAction::Activate {
            config,
            file,
            toggle,
        } => activate(&source, config, file.as_deref(), toggle, cx),
        HostAction::LoadLayout(name) => {
            if crate::gamemode::blocks_layout_load() {
                Ok(())
            } else {
                crate::host::load_layout(&name, Some(source.flags), Some(&source.library), cx)
            }
        }
        HostAction::Manage { tab, config, file } => {
            manager::open_target(
                None,
                source.flags,
                manager::OpenTarget {
                    tab: manager::Tab::parse(tab.as_deref()),
                    config,
                    file,
                },
                Some(source.library.clone()),
                cx,
            );
            Ok(())
        }
        HostAction::About(arg) => {
            if arg
                .as_deref()
                .is_some_and(|arg| arg.eq_ignore_ascii_case("version"))
            {
                crate::debug::open_about(cx);
            } else {
                crate::debug::open_debug(arg.as_deref(), None, cx);
            }
            Ok(())
        }
        HostAction::Debug { tab, config } => debug(tab.as_deref(), config.as_deref(), cx),
        HostAction::TrayMenu => {
            crate::desktop::menu::show_app_menu(source.owner, source.flags, cx);
            Ok(())
        }
        HostAction::Noop => Ok(()),
        HostAction::Send(target, command) => send(target, *command, cx),
        HostAction::Quit => {
            quit(cx);
            return;
        }
        HostAction::Restart => {
            crate::measure::save_network_stats();
            match restart() {
                Ok(()) => {
                    quit(cx);
                    return;
                }
                Err(error) => Err(error),
            }
        }
        HostAction::RefreshApp => {
            bus.rescan = true;
            send(Target::All, Bang::Refresh, cx)
        }
    };
    if let Err(error) = result {
        eprintln!("Skin command: {error:#}");
    }
    crate::debug::refresh(cx);
    resume(cx);
}

pub(super) fn refresh_all(cx: &mut App) {
    cx.global_mut::<Dispatcher>().rescan = true;
    if let Err(error) = send(Target::All, Bang::Refresh, cx) {
        eprintln!("Refresh all: {error:#}");
    }
    resume(cx);
}

pub(super) fn quit(cx: &mut App) {
    let bus = cx.global_mut::<Dispatcher>();
    bus.quitting = true;
    bus.queue.clear();
    for handle in windows(&Target::All, cx) {
        if let Err(error) = handle.update(cx, Widget::close) {
            eprintln!("Closing skin: {error:#}");
        }
    }
    crate::measure::save_network_stats();
    cx.quit();
}

pub(super) fn restart() -> Result<()> {
    crate::restart::spawn()
}

fn matches(widget: &Widget, target: &Target) -> bool {
    match target {
        Target::All => true,
        Target::Name(name) => widget
            .skin
            .ini
            .variable("currentconfig")
            .is_some_and(|config| config::same_name(name, config)),
        Target::Group(group) => widget
            .skin
            .config
            .get("group")
            .is_some_and(|value| crate::section::group_matches(value, group)),
        Target::Path(path) => same_file(&widget.path, path),
    }
}

fn windows(target: &Target, cx: &App) -> Vec<WindowHandle<Widget>> {
    cx.windows()
        .into_iter()
        .filter_map(|h| h.downcast::<Widget>())
        .filter(|h| h.read(cx).is_ok_and(|widget| matches(widget, target)))
        .collect()
}

fn send(target: Target, command: Bang, cx: &mut App) -> Result<()> {
    for handle in windows(&target, cx) {
        if matches!(command, Bang::Refresh) {
            let path = handle.read(cx)?.path.clone();
            if !cx.global_mut::<Dispatcher>().refreshed.insert(path) {
                continue;
            }
        }
        if let Err(error) = handle
            .update(cx, |widget, window, cx| {
                let effects = {
                    let measure = |label: &crate::meter::Label,
                                   text: &str,
                                   wrap: Option<f32>,
                                   accurate: bool|
                     -> anyhow::Result<(f32, f32)> {
                        Ok(crate::view::measure_text(
                            window, label, text, wrap, accurate,
                        ))
                    };
                    widget
                        .skin
                        .receive_measured(command.clone(), widget.clock(), Some(&measure))?
                };
                widget.apply_effects(effects, window, cx);
                Ok::<_, anyhow::Error>(())
            })
            .and_then(|r| r)
        {
            eprintln!("Target skin: {error:#}");
        }
    }
    Ok(())
}

fn activate(
    source: &Source,
    name: String,
    file: Option<&str>,
    toggle: bool,
    cx: &mut App,
) -> Result<()> {
    let active = windows(&Target::Name(name.clone()), cx)
        .into_iter()
        .filter(|handle| {
            handle
                .read(cx)
                .is_ok_and(|w| w.skin.ini.library() == Some(source.library.as_path()))
        })
        .collect::<Vec<_>>();
    if toggle && !active.is_empty() {
        return close(active, cx);
    }
    let variants = config::variants(&source.library, &name)
        .with_context(|| format!("cannot open config {name}"))?;
    let current = active
        .first()
        .and_then(|h| h.read(cx).ok())
        .map(|w| w.path.as_path());
    let selected = config::choose(&variants, file, current)?;
    if active.iter().any(|handle| {
        handle
            .read(cx)
            .is_ok_and(|widget| same_file(&widget.path, selected))
    }) {
        return Ok(());
    }
    let mut widget = Widget::load_in(selected.to_owned(), source.flags, Some(&source.library))?;
    widget.load_persisted_state();
    let previous = active.first().and_then(|h| {
        h.update(cx, |_, window, _| {
            let bounds = crate::desktop::frame_bounds(window).ok();
            (window.bounds().origin, bounds.map(|b| (b.x, b.y)))
        })
        .ok()
    });
    let (origin, position) = previous.unwrap_or_else(|| {
        let mut origin = point(source.bounds.right() + px(16.), source.bounds.top());
        if let Some(area) = cx
            .displays()
            .into_iter()
            .map(|d| d.bounds())
            .find(|d| d.contains(&source.bounds.origin))
        {
            let (widget_width, widget_height) = widget.window_dimensions();
            let width = px(widget_width);
            if origin.x + width > area.right() {
                origin.x = (source.bounds.left() - width - px(16.)).max(area.left());
            }
            origin.y = origin
                .y
                .min(area.bottom() - px(widget_height))
                .max(area.top());
        }
        (origin, None)
    });
    widget.open_at(origin, position, cx, move |result, cx| {
        if let Err(error) = result.and_then(|_| close(active, cx)) {
            eprintln!("Skin activation: {error:#}");
        }
    });
    Ok(())
}

fn debug(tab: Option<&str>, config: Option<&str>, cx: &mut App) -> Result<()> {
    if let Some(config) = config {
        let active = cx
            .windows()
            .into_iter()
            .filter_map(|handle| handle.downcast::<Widget>())
            .any(|handle| {
                handle.read(cx).is_ok_and(|widget| {
                    widget
                        .skin
                        .ini
                        .variable("currentconfig")
                        .is_some_and(|name| crate::config::same_name(name, config))
                })
            });
        if !active {
            anyhow::bail!("!Debug: Config not active: {config}");
        }
    }
    crate::debug::open_debug(tab, config, cx);
    Ok(())
}

fn same_file(left: &Path, right: &Path) -> bool {
    left == right || config::same_name(&left.to_string_lossy(), &right.to_string_lossy())
}

fn close(handles: Vec<WindowHandle<Widget>>, cx: &mut App) -> Result<()> {
    for handle in handles {
        handle.update(cx, Widget::close)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Source {
        Source {
            library: PathBuf::new(),
            flags: Flags::default(),
            bounds: Bounds::default(),
            owner: None,
        }
    }

    #[test]
    fn blocked_quit_does_not_stall_dispatch() {
        let mut bus = Dispatcher::default();
        bus.enqueue(
            source(),
            vec![HostAction::Quit, HostAction::RefreshApp, HostAction::Quit],
        );
        assert!(matches!(
            bus.next(|| true),
            Some((_, HostAction::RefreshApp))
        ));
        assert!(bus.next(|| true).is_none());
        bus.enqueue(source(), vec![HostAction::Quit]);
        assert!(matches!(bus.next(|| false), Some((_, HostAction::Quit))));
    }

    #[test]
    fn generated_meter_commands_keep_the_final_update_in_order() {
        let mut bus = Dispatcher::default();
        let mut actions = vec![HostAction::Noop; 63 * 6];
        actions.push(HostAction::RefreshApp);
        assert!(bus.enqueue(source(), actions));
        assert_eq!(bus.queue.len(), 379);
        assert!(matches!(
            bus.queue.back(),
            Some((_, HostAction::RefreshApp))
        ));
        assert!(!bus.enqueue(source(), vec![HostAction::Noop; MAX_ACTIONS]));
        assert_eq!(bus.queue.len(), 379);
    }

    #[test]
    fn one_at_a_time_command_loop_still_stops_after_256_posts() {
        let mut bus = Dispatcher::default();
        for _ in 0..=MAX_BATCHES {
            bus.enqueue(source(), vec![HostAction::Noop]);
            bus.queue.pop_front();
        }
        assert_eq!(bus.count, 256);
    }
}
