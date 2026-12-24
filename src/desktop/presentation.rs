use super::{bounds, handle, snap::WindowSnap};
use crate::{Widget, bang::WindowAction, cli::Flags};
use anyhow::{Result, ensure};
use gpui::{Context, Task, Window};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{COLORREF, HWND},
    UI::WindowsAndMessaging::*,
};

pub struct Presentation {
    pub draggable: bool,
    pub placement: crate::placement::Placement,
    pub keep_on_screen: bool,
    pub snap_edges: bool,
    pub auto_select_screen: bool,
    pub snap_edges_override: Option<bool>,
    pub auto_select_screen_override: Option<bool>,
    pub zoom: f32,
    pub zoom_override: Option<u16>,
    pub selected: bool,
    pub(super) z: i8,
    selected_display: Option<usize>,
    snap: Option<WindowSnap>,
    original: u32,
    through: bool,
    visible: bool,
    alpha: u8,
    opacity: u8,
    duration: Duration,
    fade: Option<Task<()>>,
    stay_topmost: Option<Task<()>>,
    editor_depth: Option<bool>,
}

const CONTROLLED: u32 = WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;

fn set_z_order(hwnd: HWND, target: HWND) -> Result<()> {
    // SAFETY: changing only the Z-order of the current window never activates or resizes it.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(target),
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
        )?;
    }
    Ok(())
}

impl Presentation {
    pub fn new(flags: Flags) -> Self {
        Self {
            draggable: true,
            placement: Default::default(),
            keep_on_screen: true,
            snap_edges: true,
            auto_select_screen: false,
            snap_edges_override: None,
            auto_select_screen_override: None,
            zoom: 1.0,
            zoom_override: None,
            selected: false,
            z: if flags.desktop { -2 } else { 0 },
            selected_display: None,
            snap: None,
            original: 0,
            through: flags.through,
            visible: true,
            alpha: 255,
            opacity: 255,
            duration: Duration::from_millis(250),
            fade: None,
            stay_topmost: None,
            editor_depth: None,
        }
    }

    pub(super) fn attach(&mut self, hwnd: HWND) -> Result<()> {
        // SAFETY: hwnd belongs to the GPUI window being configured on this thread.
        self.original = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & CONTROLLED;
        self.styles(hwnd)
    }

    pub fn configure(&mut self, config: &crate::ini::Options) {
        let flag = |keys: &[&str], default: bool| {
            keys.iter()
                .find_map(|key| config.get(*key))
                .and_then(|raw| crate::formula::number(raw).ok())
                .map_or(default, |value| value != 0.)
        };
        self.draggable = flag(&["defaultdraggable", "draggable"], true);
        self.keep_on_screen = flag(&["defaultkeeponscreen", "keeponscreen"], true);
        self.snap_edges = flag(&["defaultsnapedges", "snapedges"], true);
        self.auto_select_screen = flag(&["defaultautoselectscreen", "autoselectscreen"], false);
    }

    pub(super) fn install_snap(
        &mut self,
        hwnd: HWND,
        displays: &crate::displays::Displays,
        selected_display: Option<usize>,
    ) -> Result<()> {
        self.selected_display = selected_display;
        self.snap = Some(WindowSnap::new(
            hwnd,
            self.snap_edges,
            self.keep_on_screen,
            displays.clone(),
        )?);
        Ok(())
    }

    pub fn set_displays(
        &mut self,
        displays: &crate::displays::Displays,
        area: crate::displays::Area,
    ) {
        if let Some(snap) = &mut self.snap {
            snap.set_displays(displays.clone());
        }
        let current = displays.current_number(area);
        if self.auto_select_screen || self.selected_display.is_none() {
            self.selected_display = current;
        }
        if self
            .selected_display
            .and_then(|number| displays.get(Some(number)))
            .is_none()
        {
            self.selected_display = current;
        }
    }

    pub(crate) fn set_cursor_regions(
        &mut self,
        regions: Vec<super::CursorRegion>,
        scale_factor: f32,
    ) {
        if let Some(snap) = &mut self.snap {
            snap.set_cursor_regions(regions, scale_factor);
        }
    }

    pub fn position_vars(&mut self, area: crate::displays::Area, ini: &mut crate::ini::Ini) {
        let current = ini.displays.current_number(area);
        if self.auto_select_screen || self.selected_display.is_none() {
            self.selected_display = current;
        }
        if self
            .selected_display
            .and_then(|number| ini.displays.get(Some(number)))
            .is_none()
        {
            self.selected_display = current;
        }
        ini.window_position_on(area, self.selected_display);
    }

    fn set_snap_edges(&mut self, enabled: bool) {
        self.snap_edges = enabled;
        self.snap_edges_override = Some(enabled);
        if let Some(snap) = &mut self.snap {
            snap.set_snap_edges(enabled);
        }
    }

    fn set_auto_select_screen(
        &mut self,
        enabled: bool,
        area: crate::displays::Area,
        displays: &crate::displays::Displays,
    ) {
        self.auto_select_screen = enabled;
        self.auto_select_screen_override = Some(enabled);
        if enabled || self.selected_display.is_none() {
            self.selected_display = displays.current_number(area);
        }
    }

    fn set_keep_on_screen(&mut self, enabled: bool) {
        self.keep_on_screen = enabled;
        if let Some(snap) = &mut self.snap {
            snap.set_keep_on_screen(enabled);
        }
    }

    pub(super) fn accepts_hover(&self) -> bool {
        self.visible && !self.effective_through()
    }

    fn effective_through(&self) -> bool {
        self.through && !self.selected
    }

    pub fn effective_keep_on_screen(&self) -> bool {
        self.keep_on_screen && !self.selected
    }

    pub fn effective_draggable(&self) -> bool {
        self.draggable || self.selected
    }

    pub(crate) fn set_selected(&mut self, selected: bool, hwnd: HWND) -> Result<()> {
        if self.selected == selected {
            return Ok(());
        }
        self.selected = selected;
        if let Some(snap) = &mut self.snap {
            snap.set_selected(selected);
        }
        self.styles(hwnd)
    }

    fn style_bits(&self) -> u32 {
        let mut bits = self.original;
        let through = self.effective_through();
        if through || self.z < 0 {
            bits |= WS_EX_NOACTIVATE.0;
        }
        if through {
            bits |= WS_EX_TRANSPARENT.0;
        }
        if through || self.opacity < 255 {
            bits |= WS_EX_LAYERED.0;
        }
        bits
    }

    fn styles(&self, hwnd: HWND) -> Result<()> {
        let bits = self.style_bits();
        // SAFETY: the widget owns this live HWND. Preserve all unrelated GPUI styles.
        unsafe {
            let old = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let next = (old & !CONTROLLED) | bits;
            if next != old {
                SetWindowLongW(hwnd, GWL_EXSTYLE, next as i32);
                ensure!(
                    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & CONTROLLED == bits,
                    "failed to update window styles"
                );
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
                )?;
            }
            if bits & WS_EX_LAYERED.0 != 0 {
                SetLayeredWindowAttributes(hwnd, COLORREF(0), self.opacity, LWA_ALPHA)?;
            }
        }
        Ok(())
    }

    fn depth(&mut self, hwnd: HWND, z: i8) -> Result<()> {
        if self.z != z {
            self.z = z;
            self.styles(hwnd)?;
        }
        let target = match z {
            -2 | -1 => HWND_BOTTOM,
            0 => HWND_NOTOPMOST,
            _ => HWND_TOPMOST,
        };
        set_z_order(hwnd, target)
    }

    pub(crate) fn begin_editor(&mut self, window: &Window, topmost: Option<bool>) -> Result<()> {
        let Some(topmost) = topmost else {
            return Ok(());
        };
        let hwnd = handle(window)?;
        let target = if topmost {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        set_z_order(hwnd, target)?;
        self.editor_depth = Some(topmost);
        Ok(())
    }

    pub(crate) fn end_editor(&mut self, window: &Window) -> Result<()> {
        if self.editor_depth.take().is_none() {
            return Ok(());
        }
        let hwnd = handle(window)?;
        let target = match self.z {
            -2 | -1 => HWND_BOTTOM,
            0 => HWND_NOTOPMOST,
            _ => HWND_TOPMOST,
        };
        set_z_order(hwnd, target)
    }

    fn show(&self, hwnd: HWND) {
        let how = if self.visible {
            SW_SHOWNOACTIVATE
        } else {
            SW_HIDE
        };
        // SAFETY: the window remains owned by GPUI. ShowWindow reports the previous visibility.
        let _ = unsafe { ShowWindow(hwnd, how) };
    }

    fn transition(
        &mut self,
        visible: bool,
        fade: bool,
        window: &Window,
        cx: &mut Context<Widget>,
    ) -> Result<()> {
        let hwnd = handle(window)?;
        self.fade = None;
        self.visible = visible;
        let to = if visible { self.alpha } else { 0 };
        let from = self.opacity;
        let duration = self.duration;
        if !fade || from == to || duration.is_zero() {
            self.opacity = to;
            if visible {
                self.styles(hwnd)?;
            }
            self.show(hwnd);
            return Ok(());
        }
        if visible {
            self.styles(hwnd)?;
            self.show(hwnd);
        }
        let start = Instant::now();
        self.fade = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let elapsed = start.elapsed();
                let opacity = interpolate(from, to, elapsed, duration);
                let result = this.update_in(cx, |widget, window, _| -> Result<()> {
                    let hwnd = handle(window)?;
                    let state = &mut widget.presentation;
                    state.opacity = opacity;
                    state.styles(hwnd)?;
                    if elapsed >= duration && !visible {
                        state.show(hwnd);
                    }
                    Ok(())
                });
                match result {
                    Err(_) => break,
                    Ok(Err(error)) => {
                        eprintln!("Fade: {error:#}");
                        break;
                    }
                    Ok(Ok(())) if elapsed >= duration => break,
                    _ => {}
                }
            }
        }));
        Ok(())
    }
}

fn interpolate(from: u8, to: u8, elapsed: Duration, duration: Duration) -> u8 {
    if elapsed >= duration {
        return to;
    }
    let progress = elapsed.as_secs_f64() / duration.as_secs_f64();
    (from as f64 + (to as f64 - from as f64) * progress).round() as u8
}

#[cfg(test)]
mod tests;

impl Widget {
    fn set_zoom(&mut self, percent: Option<u16>, window: &mut Window) -> Result<()> {
        let settings = crate::config::zoom_settings();
        if percent.is_some() && settings.force_default_zoom {
            return Ok(());
        }
        let zoom = settings.factor(percent);
        if self.presentation.zoom_override == percent && self.presentation.zoom == zoom {
            return Ok(());
        }
        let (width, height) = (self.skin.width * zoom, self.skin.height * zoom);
        crate::raster::check_size(width.ceil() as u32, height.ceil() as u32)?;
        let area = bounds(window)?;
        let factor = window.scale_factor();
        self.presentation.placement.remember(area, factor);
        self.presentation.zoom_override = percent;
        self.presentation.zoom = zoom;
        self.skin.ini.set_zoom_factor(zoom);
        window.resize(self.window_size());
        if let Ok(file) = crate::desktop::position_file(&self.path)
            && let Err(error) = crate::desktop::save(
                window,
                &file,
                percent,
                self.presentation.snap_edges_override,
                self.presentation.auto_select_screen_override,
            )
        {
            eprintln!("Save zoom: {error:#}");
        }
        self.sync_tooltips(window);
        Ok(())
    }

    fn move_skin(&mut self, window: &Window, mut area: crate::displays::Area) -> Result<()> {
        if self.presentation.effective_keep_on_screen() {
            area = self.skin.ini.displays.constrain(area);
        }
        super::move_to(window, area.x, area.y)?;
        let area = bounds(window)?;
        self.presentation.position_vars(area, &mut self.skin.ini);
        Ok(())
    }

    pub fn apply_window(
        &mut self,
        action: WindowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let WindowAction::Zoom(percent) = action {
            self.set_zoom(percent, window)?;
            cx.notify();
            return Ok(());
        }
        let hwnd = handle(window)?;
        let state = &mut self.presentation;
        match action {
            WindowAction::Visibility { show, fade } => {
                state.transition(show.apply(state.visible), fade, window, cx)?
            }
            WindowAction::FadeDuration(duration) => state.duration = duration,
            WindowAction::Transparency(alpha) => {
                state.alpha = alpha;
                if state.visible {
                    state.fade = None;
                    state.opacity = alpha;
                    state.styles(hwnd)?;
                }
            }
            WindowAction::Draggable(mode) => state.draggable = mode.apply(state.draggable),
            WindowAction::ClickThrough(mode) => {
                state.through = self.flags.through || mode.apply(state.through);
                state.styles(hwnd)?;
            }
            WindowAction::ZPos(z) if !self.flags.desktop => {
                state.depth(hwnd, z)?;
                state.stay_topmost = (z == 2).then(|| {
                    cx.spawn_in(window, async move |this, cx| {
                        loop {
                            cx.background_executor()
                                .timer(Duration::from_millis(500))
                                .await;
                            let result = this.update_in(cx, |widget, window, _| -> Result<()> {
                                let state = &mut widget.presentation;
                                if state.visible && state.z == 2 {
                                    state.depth(handle(window)?, 2)?;
                                }
                                Ok(())
                            });
                            if !matches!(result, Ok(Ok(()))) {
                                break;
                            }
                        }
                    })
                });
            }
            WindowAction::ZPos(_) => (),
            WindowAction::KeepOnScreen(mode) => {
                state.set_keep_on_screen(mode.apply(state.keep_on_screen));
                if state.effective_keep_on_screen() {
                    self.move_skin(window, bounds(window)?)?;
                }
            }
            WindowAction::SnapEdges(mode) => {
                state.set_snap_edges(mode.apply(state.snap_edges));
                if let Ok(file) = crate::desktop::position_file(&self.path)
                    && let Err(error) = crate::desktop::save(
                        window,
                        &file,
                        self.presentation.zoom_override,
                        self.presentation.snap_edges_override,
                        self.presentation.auto_select_screen_override,
                    )
                {
                    eprintln!("Save settings: {error:#}");
                }
            }
            WindowAction::AutoSelectScreen(mode) => {
                let area = bounds(window)?;
                let enabled = mode.apply(state.auto_select_screen);
                state.set_auto_select_screen(enabled, area, &self.skin.ini.displays);
                self.presentation.position_vars(area, &mut self.skin.ini);
                if let Ok(file) = crate::desktop::position_file(&self.path)
                    && let Err(error) = crate::desktop::save(
                        window,
                        &file,
                        self.presentation.zoom_override,
                        self.presentation.snap_edges_override,
                        self.presentation.auto_select_screen_override,
                    )
                {
                    eprintln!("Save settings: {error:#}");
                }
            }
            WindowAction::Position(position, anchor) => {
                let area = state.placement.position(
                    bounds(window)?,
                    window.scale_factor(),
                    &self.skin.ini.displays,
                    position,
                    anchor,
                )?;
                self.move_skin(window, area)?;
            }
            WindowAction::Anchor(anchor) => {
                let area =
                    state
                        .placement
                        .set_anchor(bounds(window)?, window.scale_factor(), anchor);
                self.move_skin(window, area)?;
            }
            WindowAction::Move(x, y) => {
                let factor = window.scale_factor();
                self.move_skin(
                    window,
                    crate::displays::Area {
                        x: (x as f32 * factor).round() as i32,
                        y: (y as f32 * factor).round() as i32,
                        ..bounds(window)?
                    },
                )?;
            }
            WindowAction::Blur(_) | WindowAction::AddBlur | WindowAction::RemoveBlur => (),
            WindowAction::Zoom(_) => (),
        }
        cx.notify();
        Ok(())
    }
}
