use super::{bounds, frame_bounds, handle, snap::WindowSnap};
use crate::{
    Widget,
    bang::WindowAction,
    cli::Flags,
    measure::{
        RMG_SETTING_CLICK_THROUGH, RMG_SETTING_DRAGGABLE, RMG_SETTING_SCALE,
        RMG_SETTING_TRANSPARENCY, RMG_SETTING_ZPOSITION, WindowSettings,
    },
    placement::Coordinates,
};
use anyhow::{Result, ensure};
use gpui::{Context, Task, Window};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::{COLORREF, HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT},
        WindowsAndMessaging::*,
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnHover {
    #[default]
    None,
    Hide,
    FadeIn,
    FadeOut,
}

impl OnHover {
    fn parse(value: i32) -> Self {
        match value {
            1 => Self::Hide,
            2 => Self::FadeIn,
            3 => Self::FadeOut,
            _ => Self::None,
        }
    }
}

pub struct Presentation {
    blur: crate::measure::Blur,
    pub draggable: bool,
    pub placement: crate::placement::Placement,
    pub keep_on_screen: bool,
    pub snap_edges: bool,
    pub auto_select_screen: bool,
    pub snap_edges_override: Option<bool>,
    pub auto_select_screen_override: Option<bool>,
    pub save_position: bool,
    pub default_position: Option<Coordinates>,
    pub default_anchor: Option<Coordinates>,
    pub on_hover: OnHover,
    pub default_zoom: u16,
    pub zoom: f32,
    pub dpi_scale: f32,
    pub zoom_override: Option<u16>,
    pub selected: bool,
    pub(super) z: i8,
    desktop: bool,
    pub normal_stay_desktop: bool,
    selected_display: Option<usize>,
    snap: Option<WindowSnap>,
    original: u32,
    forced_through: bool,
    through: bool,
    visible: bool,
    displayed: bool,
    hover_inside: bool,
    alpha: u8,
    opacity: u8,
    duration: Duration,
    pub(super) skip_saved_position: bool,
    fade: Option<Task<()>>,
    stay_topmost: Option<Task<()>>,
    hover_task: Option<Task<()>>,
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
            blur: Default::default(),
            draggable: true,
            placement: Default::default(),
            keep_on_screen: true,
            snap_edges: true,
            auto_select_screen: false,
            snap_edges_override: None,
            auto_select_screen_override: None,
            save_position: true,
            default_position: None,
            default_anchor: None,
            on_hover: OnHover::None,
            default_zoom: 100,
            zoom: 1.0,
            dpi_scale: 1.0,
            zoom_override: None,
            selected: false,
            z: if flags.desktop { -2 } else { 0 },
            desktop: flags.desktop,
            normal_stay_desktop: true,
            selected_display: None,
            snap: None,
            original: 0,
            forced_through: flags.through,
            through: flags.through,
            visible: true,
            displayed: true,
            hover_inside: false,
            alpha: 255,
            opacity: 255,
            duration: Duration::from_millis(250),
            skip_saved_position: false,
            fade: None,
            stay_topmost: None,
            hover_task: None,
        }
    }

    pub fn sync_blur(&mut self, window: &Window, blur: crate::measure::Blur) -> Result<()> {
        use crate::measure::Blur;
        if self.blur == blur {
            return Ok(());
        }
        let hwnd = handle(window)?;
        self.blur = blur;
        match blur {
            Blur::Off => {
                window.set_background_appearance(gpui::WindowBackgroundAppearance::Transparent)
            }
            Blur::Behind(flags) | Blur::Acrylic(flags) => {
                ensure!(
                    gpui_platform_windows::set_window_blur(
                        hwnd.0 as isize,
                        matches!(blur, Blur::Acrylic(_)),
                        flags
                    ),
                    "Windows rejected the requested blur effect"
                );
            }
        }
        Ok(())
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
        let integer = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| config.get(*key))
                .and_then(|raw| crate::formula::number(raw).ok())
                .filter(|value| value.is_finite())
                .map(|value| value.trunc() as i32)
        };
        self.draggable = flag(&["defaultdraggable", "draggable"], true);
        self.keep_on_screen = flag(&["defaultkeeponscreen", "keeponscreen"], true);
        self.snap_edges = flag(&["defaultsnapedges", "snapedges"], true);
        self.auto_select_screen = flag(&["defaultautoselectscreen", "autoselectscreen"], false);
        self.through = self.forced_through || flag(&["defaultclickthrough", "clickthrough"], false);
        if !self.desktop
            && let Some(level) = integer(&["defaultalwaysontop", "alwaysontop"])
        {
            self.z = level.clamp(-2, 2) as i8;
        }
        self.save_position = flag(&["defaultsaveposition", "saveposition"], true);
        let raw = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| config.get(*key).map(String::as_str))
        };
        let x = raw(&["defaultwindowx", "windowx"]);
        let y = raw(&["defaultwindowy", "windowy"]);
        self.default_position = (x.is_some() || y.is_some())
            .then(|| Coordinates::position(x.unwrap_or("0"), y.unwrap_or("0")).ok())
            .flatten();
        let x = raw(&["defaultanchorx", "anchorx"]);
        let y = raw(&["defaultanchory", "anchory"]);
        self.default_anchor = (x.is_some() || y.is_some())
            .then(|| Coordinates::anchor(x.unwrap_or("0"), y.unwrap_or("0")).ok())
            .flatten();
        self.on_hover = OnHover::parse(
            integer(&[
                "defaultonhover",
                "onhover",
                "defaulthideonmouseover",
                "hideonmouseover",
            ])
            .unwrap_or(0),
        );
        let alpha = integer(&["defaultalphavalue", "alphavalue"])
            .unwrap_or(255)
            .clamp(0, 255) as u8;
        let duration = integer(&["defaultfadeduration", "fadeduration"])
            .unwrap_or(250)
            .max(0) as u64;
        self.alpha = alpha;
        self.duration = Duration::from_millis(duration);
        let start_hidden = flag(&["defaultstarthidden", "starthidden"], false);
        self.visible = !start_hidden;
        self.displayed = !start_hidden;
        self.opacity = if start_hidden {
            0
        } else if self.on_hover == OnHover::FadeOut {
            255
        } else {
            alpha
        };
    }

    pub fn apply_layout(&mut self, layout: &crate::ini::Options, skin: &crate::ini::Options) {
        let flag = |key: &str| {
            layout
                .get(key)
                .and_then(|raw| crate::formula::number(raw).ok())
                .map(|value| value != 0.)
        };
        let integer = |key: &str| {
            layout
                .get(key)
                .and_then(|raw| crate::formula::number(raw).ok())
                .filter(|value| value.is_finite())
                .map(|value| value.trunc() as i32)
        };
        if let Some(value) = flag("draggable") {
            self.draggable = value;
        }
        if let Some(value) = flag("keeponscreen") {
            self.keep_on_screen = value;
        }
        if let Some(value) = flag("snapedges") {
            self.snap_edges = value;
            self.snap_edges_override = Some(value);
        }
        if let Some(value) = flag("autoselectscreen") {
            self.auto_select_screen = value;
            self.auto_select_screen_override = Some(value);
        }
        if let Some(value) = flag("clickthrough") {
            self.through = self.forced_through || value;
        }
        if !self.desktop
            && let Some(level) = integer("alwaysontop")
        {
            self.z = level.clamp(-2, 2) as i8;
        }
        if let Some(value) = flag("saveposition") {
            self.save_position = value;
        }
        let raw = |layout_key: &str, default_key: &str, direct_key: &str| {
            layout
                .get(layout_key)
                .map(String::as_str)
                .or_else(|| skin.get(default_key).map(String::as_str))
                .or_else(|| skin.get(direct_key).map(String::as_str))
        };
        let x = raw("windowx", "defaultwindowx", "windowx");
        let y = raw("windowy", "defaultwindowy", "windowy");
        if (x.is_some() || y.is_some())
            && let Ok(position) = Coordinates::position(x.unwrap_or("0"), y.unwrap_or("0"))
        {
            self.default_position = Some(position);
        }
        let x = raw("anchorx", "defaultanchorx", "anchorx");
        let y = raw("anchory", "defaultanchory", "anchory");
        if (x.is_some() || y.is_some())
            && let Ok(anchor) = Coordinates::anchor(x.unwrap_or("0"), y.unwrap_or("0"))
        {
            self.default_anchor = Some(anchor);
        }
        if let Some(value) = layout
            .get("onhover")
            .or_else(|| layout.get("hideonmouseover"))
            .and_then(|raw| crate::formula::number(raw).ok())
            .filter(|value| value.is_finite())
        {
            self.on_hover = OnHover::parse(value.trunc() as i32);
        }
        if let Some(value) = integer("alphavalue") {
            self.alpha = value.clamp(0, 255) as u8;
        }
        if let Some(value) = integer("fadeduration") {
            self.duration = Duration::from_millis(value.max(0) as u64);
        }
        if let Some(hidden) = flag("starthidden") {
            self.visible = !hidden;
            self.displayed = !hidden;
        }
        self.opacity = if !self.visible {
            0
        } else if self.on_hover == OnHover::FadeOut {
            255
        } else {
            self.alpha
        };
        self.skip_saved_position = true;
    }

    pub fn layout_options(&self) -> crate::ini::Options {
        let mut options = crate::ini::Options::new();
        let mut put = |key: &str, value: String| {
            options.insert(key.into(), value);
        };
        put("alwaysontop", self.z.to_string());
        put("draggable", u8::from(self.draggable).to_string());
        put("clickthrough", u8::from(self.through).to_string());
        put("keeponscreen", u8::from(self.keep_on_screen).to_string());
        put("snapedges", u8::from(self.snap_edges).to_string());
        put(
            "autoselectscreen",
            u8::from(self.auto_select_screen).to_string(),
        );
        put("saveposition", u8::from(self.save_position).to_string());
        put(
            "onhover",
            match self.on_hover {
                OnHover::None => "0",
                OnHover::Hide => "1",
                OnHover::FadeIn => "2",
                OnHover::FadeOut => "3",
            }
            .into(),
        );
        put("alphavalue", self.alpha.to_string());
        put("fadeduration", self.duration.as_millis().to_string());
        put("starthidden", u8::from(!self.visible).to_string());
        put(
            "zoom",
            self.zoom_override
                .unwrap_or_else(|| (self.zoom * 100.0).round() as u16)
                .to_string(),
        );
        options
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
        ini.set_z_pos(self.z);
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
        self.visible && self.displayed && !self.effective_through()
    }

    fn effective_through(&self) -> bool {
        self.through && !self.selected
    }

    pub fn effective_keep_on_screen(&self) -> bool {
        self.keep_on_screen && !self.selected
    }

    pub fn effective_draggable(&self) -> bool {
        !crate::config::disable_dragging() && (self.draggable || self.selected)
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

    pub(crate) fn on_desktop(&self) -> bool {
        self.z == -2 || (self.z == 0 && self.normal_stay_desktop)
    }

    pub(crate) fn is_topmost(&self) -> bool {
        self.z >= 1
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
        if self.on_desktop() {
            return super::show_desktop::place(hwnd, true);
        }
        let target = match z {
            -1 => HWND_BOTTOM,
            0 => HWND_NOTOPMOST,
            _ => HWND_TOPMOST,
        };
        set_z_order(hwnd, target)
    }

    fn show(&self, hwnd: HWND) {
        let how = if self.displayed {
            SW_SHOWNOACTIVATE
        } else {
            SW_HIDE
        };
        // SAFETY: the window remains owned by GPUI. ShowWindow reports the previous visibility.
        let _ = unsafe { ShowWindow(hwnd, how) };
    }

    pub(crate) fn initial_visibility(&mut self, hwnd: HWND) -> Result<()> {
        self.styles(hwnd)?;
        self.show(hwnd);
        Ok(())
    }

    fn hover_modifiers() -> bool {
        // SAFETY: GetAsyncKeyState reads global key state and takes virtual-key codes by value.
        unsafe {
            GetAsyncKeyState(VK_CONTROL.0 as i32) < 0
                || GetAsyncKeyState(VK_SHIFT.0 as i32) < 0
                || GetAsyncKeyState(VK_MENU.0 as i32) < 0
        }
    }

    fn hover_target(&self) -> (u8, bool) {
        if !self.visible {
            return (0, false);
        }
        match self.on_hover {
            OnHover::None => (self.alpha, true),
            OnHover::Hide if self.hover_inside => (0, false),
            OnHover::Hide => (self.alpha, true),
            OnHover::FadeIn if self.hover_inside => (255, true),
            OnHover::FadeIn => (self.alpha, true),
            OnHover::FadeOut if self.hover_inside => (self.alpha, true),
            OnHover::FadeOut => (255, true),
        }
    }

    fn refresh_hover(&mut self, window: &mut Window, cx: &mut Context<Widget>) -> Result<()> {
        let (to, displayed) = self.hover_target();
        self.animate(to, displayed, true, window, cx)
    }

    fn animate(
        &mut self,
        to: u8,
        target_displayed: bool,
        fade: bool,
        window: &mut Window,
        cx: &mut Context<Widget>,
    ) -> Result<()> {
        let hwnd = handle(window)?;
        self.fade = None;
        let from = self.opacity;
        let duration = self.duration;
        if !fade || (from == to && self.displayed == target_displayed) || duration.is_zero() {
            self.opacity = to;
            self.displayed = target_displayed;
            self.styles(hwnd)?;
            self.show(hwnd);
            return Ok(());
        }
        if target_displayed && !self.displayed {
            self.displayed = true;
            self.show(hwnd);
        }
        self.styles(hwnd)?;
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
                    let previous = widget.presentation.opacity;
                    {
                        let state = &mut widget.presentation;
                        state.opacity = opacity;
                        state.styles(hwnd)?;
                        if elapsed >= duration {
                            state.opacity = to;
                            state.displayed = target_displayed;
                            state.styles(hwnd)?;
                            state.show(hwnd);
                        }
                    }
                    if widget.presentation.opacity != previous {
                        widget.notify_setting_change(RMG_SETTING_TRANSPARENCY);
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

    fn begin_fade(&mut self, from: u8, to: u8) -> (bool, bool) {
        self.fade = None;
        self.opacity = from;
        let show = from == 0 && self.visible;
        if show {
            self.displayed = true;
        }
        let target_displayed = to != 0 && self.displayed;
        (show, target_displayed)
    }

    fn fade_window(
        &mut self,
        from: u8,
        to: u8,
        window: &mut Window,
        cx: &mut Context<Widget>,
    ) -> Result<()> {
        let hwnd = handle(window)?;
        let (show, target_displayed) = self.begin_fade(from, to);
        if show {
            self.styles(hwnd)?;
            self.show(hwnd);
        }
        self.animate(to, target_displayed, true, window, cx)
    }

    fn transition(
        &mut self,
        visible: bool,
        fade: bool,
        window: &mut Window,
        cx: &mut Context<Widget>,
    ) -> Result<()> {
        self.visible = visible;
        let (to, displayed) = self.hover_target();
        self.animate(to, displayed, fade, window, cx)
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
    pub(crate) fn window_settings(&self) -> WindowSettings {
        let state = &self.presentation;
        WindowSettings {
            zoom: state.zoom,
            dpi_scale: state.dpi_scale,
            transparency: if state.visible {
                state.opacity
            } else {
                state.alpha
            },
            click_through: state.effective_through(),
            draggable: state.draggable,
            z_pos: state.z as i32,
        }
    }

    pub(crate) fn notify_setting_change(&mut self, setting: u8) {
        let settings = self.window_settings();
        self.skin.ini.window_settings = Some(settings);
        self.skin
            .measures
            .notify_skin_setting_change(setting, settings);
    }

    pub(crate) fn start_hover(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.presentation.on_hover == OnHover::None || self.presentation.hover_task.is_some() {
            return;
        }
        self.presentation.hover_task = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                let result = this.update_in(cx, |widget, window, cx| -> Result<()> {
                    let state = &mut widget.presentation;
                    if state.on_hover == OnHover::None || !state.visible {
                        state.hover_inside = false;
                        return Ok(());
                    }
                    let mut cursor = POINT::default();
                    // SAFETY: GetCursorPos writes the current cursor position into the local POINT.
                    unsafe { GetCursorPos(&mut cursor) }?;
                    let frame = frame_bounds(window)?;
                    let inside = cursor.x >= frame.x
                        && cursor.y >= frame.y
                        && cursor.x < frame.x + frame.w
                        && cursor.y < frame.y + frame.h;
                    let active =
                        inside && !Presentation::hover_modifiers() && !state.effective_through();
                    if state.hover_inside == active {
                        return Ok(());
                    }
                    let previous = state.opacity;
                    state.hover_inside = active;
                    state.refresh_hover(window, cx)?;
                    if widget.presentation.opacity != previous {
                        widget.notify_setting_change(RMG_SETTING_TRANSPARENCY);
                    }
                    Ok(())
                });
                if !matches!(result, Ok(Ok(()))) {
                    break;
                }
            }
        }));
    }

    fn set_zoom(&mut self, percent: Option<u16>, window: &mut Window) -> Result<()> {
        let settings = crate::config::zoom_settings();
        if percent.is_some() && settings.force_default_zoom {
            return Ok(());
        }
        let zoom = if settings.force_default_zoom {
            settings.factor(None)
        } else {
            percent.unwrap_or(self.presentation.default_zoom) as f32 / 100.0
        };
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
        self.notify_setting_change(RMG_SETTING_SCALE);
        window.resize(self.window_size());
        if let Ok(file) = crate::desktop::position_file(&self.path)
            && let Err(error) = crate::desktop::save(
                window,
                &file,
                percent,
                self.presentation.snap_edges_override,
                self.presentation.auto_select_screen_override,
                self.presentation.save_position,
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
        let mut settings_changed = Vec::new();
        match action {
            WindowAction::Visibility { show, fade } => {
                let previous = state.opacity;
                state.transition(show.apply(state.visible), fade, window, cx)?;
                if state.opacity != previous {
                    settings_changed.push(RMG_SETTING_TRANSPARENCY);
                }
            }
            WindowAction::FadeDuration(duration) => state.duration = duration,
            WindowAction::Fade(from, to) => {
                let previous = state.opacity;
                state.fade_window(from, to, window, cx)?;
                if state.opacity != previous {
                    settings_changed.push(RMG_SETTING_TRANSPARENCY);
                }
            }
            WindowAction::Transparency(alpha) => {
                let previous_alpha = state.alpha;
                let previous_opacity = state.opacity;
                state.alpha = alpha;
                if state.visible {
                    state.fade = None;
                    state.opacity = alpha;
                    state.styles(hwnd)?;
                    state.show(hwnd);
                }
                if state.alpha != previous_alpha || state.opacity != previous_opacity {
                    settings_changed.push(RMG_SETTING_TRANSPARENCY);
                }
            }
            WindowAction::Draggable(mode) => {
                let previous = state.draggable;
                state.draggable = mode.apply(state.draggable);
                if state.draggable != previous {
                    settings_changed.push(RMG_SETTING_DRAGGABLE);
                }
            }
            WindowAction::ClickThrough(mode) => {
                let previous = state.effective_through();
                state.through = self.flags.through || mode.apply(state.through);
                state.styles(hwnd)?;
                if state.effective_through() != previous {
                    settings_changed.push(RMG_SETTING_CLICK_THROUGH);
                }
            }
            WindowAction::ZPos(z) if !self.flags.desktop => {
                let previous = state.z;
                state.depth(hwnd, z)?;
                if state.z != previous {
                    settings_changed.push(RMG_SETTING_ZPOSITION);
                }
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
                        self.presentation.save_position,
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
                        self.presentation.save_position,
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
        for setting in settings_changed {
            self.notify_setting_change(setting);
        }
        self.skin.ini.set_z_pos(self.presentation.z);
        cx.notify();
        Ok(())
    }
}
