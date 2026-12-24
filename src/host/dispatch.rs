use crate::{
    Widget,
    bang::{Bang, HostAction},
    cli::Flags,
    config, manager,
    section::Target,
};
use anyhow::{Context as _, Result};
use gpui::{App, Bounds, Global, Pixels, WindowHandle, point, px};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
    process::Command,
};

const LIMIT: usize = 256;

#[derive(Clone)]
struct Source {
    library: PathBuf,
    flags: Flags,
    bounds: Bounds<Pixels>,
}

#[derive(Default)]
pub(super) struct Dispatcher {
    queue: VecDeque<(Source, HostAction)>,
    refreshed: HashSet<PathBuf>,
    count: usize,
    rescan: bool,
    quitting: bool,
}

impl Global for Dispatcher {}

pub(super) fn idle(cx: &App) -> bool {
    cx.global::<Dispatcher>().count == 0
}

pub(super) fn resume(cx: &mut App) {
    if !super::pending(cx) && !idle(cx) {
        cx.defer(dispatch);
    }
}

impl Widget {
    pub fn post(&self, actions: Vec<HostAction>, bounds: Bounds<Pixels>, cx: &mut App) {
        let Some(library) = self.skin.ini.library() else {
            return;
        };
        let source = Source {
            library: library.to_owned(),
            flags: self.flags,
            bounds,
        };
        let bus = cx.global_mut::<Dispatcher>();
        if bus.quitting {
            return;
        }
        let idle = bus.count == 0;
        for action in actions {
            if bus.count >= LIMIT {
                eprintln!("Stopping a loop of skin commands after {LIMIT} actions");
                break;
            }
            bus.count += 1;
            bus.queue.push_back((source.clone(), action));
        }
        if idle {
            resume(cx);
        }
    }
}

fn dispatch(cx: &mut App) {
    if super::pending(cx) {
        return;
    }
    let bus = cx.global_mut::<Dispatcher>();
    let Some((source, action)) = bus.queue.pop_front() else {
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
        HostAction::Send(target, command) => send(target, *command, cx),
        HostAction::Quit => {
            bus.quitting = true;
            bus.queue.clear();
            for handle in windows(&Target::All, cx) {
                if let Err(error) = handle.update(cx, Widget::close) {
                    eprintln!("Closing skin: {error:#}");
                }
            }
            crate::measure::save_network_stats();
            cx.quit();
            return;
        }
        HostAction::Restart => {
            crate::measure::save_network_stats();
            match restart() {
                Ok(()) => {
                    bus.quitting = true;
                    bus.queue.clear();
                    for handle in windows(&Target::All, cx) {
                        if let Err(error) = handle.update(cx, Widget::close) {
                            eprintln!("Closing skin: {error:#}");
                        }
                    }
                    cx.quit();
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
    resume(cx);
}

fn restart() -> Result<()> {
    Command::new(std::env::current_exe()?)
        .args(std::env::args_os().skip(1))
        .spawn()?;
    Ok(())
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
                let effects = widget.skin.receive(command.clone(), widget.clock())?;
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

fn same_file(left: &Path, right: &Path) -> bool {
    left == right || config::same_name(&left.to_string_lossy(), &right.to_string_lossy())
}

fn close(handles: Vec<WindowHandle<Widget>>, cx: &mut App) -> Result<()> {
    for handle in handles {
        handle.update(cx, Widget::close)?;
    }
    Ok(())
}
