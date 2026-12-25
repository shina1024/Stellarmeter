use gpui::{App, Window, WindowAppearance};
use std::{
    mem::size_of,
    sync::atomic::{AtomicU8, Ordering},
};
use windows::{
    Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
    core::BOOL,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Light,
    Dark,
}

const LIGHT: u8 = 1;
const DARK: u8 = 2;

struct Palette {
    base: u32,
    panel: u32,
    canvas: u32,
    text: u32,
    muted: u32,
    border: u32,
    selection: u32,
    hover: u32,
    pressed: u32,
    accent: u32,
    accent_hover: u32,
    accent_pressed: u32,
    ink: u32,
    error: u32,
    warning: u32,
}

const LIGHT_PALETTE: Palette = Palette {
    base: 0xF4F7F9,
    panel: 0xFFFFFF,
    canvas: 0xE7EDF1,
    text: 0x17242E,
    muted: 0x526675,
    border: 0xC5D1D9,
    selection: 0xD7ECF3,
    hover: 0xE8F0F4,
    pressed: 0xD4E1E8,
    accent: 0x167B67,
    accent_hover: 0x1D927A,
    accent_pressed: 0x106555,
    ink: 0xFFFFFF,
    error: 0xB3261E,
    warning: 0x8A5A00,
};

const DARK_PALETTE: Palette = Palette {
    base: 0x101B26,
    panel: 0x142432,
    canvas: 0x203444,
    text: 0xEAF4F6,
    muted: 0xADC2CE,
    border: 0x344B5C,
    selection: 0x284358,
    hover: 0x213849,
    pressed: 0x304E61,
    accent: 0x75E0C1,
    accent_hover: 0x97EBD3,
    accent_pressed: 0x57C5AB,
    ink: 0x112A2A,
    error: 0xFFB69D,
    warning: 0xFFD38A,
};

static MODE: AtomicU8 = AtomicU8::new(DARK);

fn resolve(ui_theme: u8, system_dark: bool) -> Mode {
    match ui_theme {
        1 => Mode::Light,
        2 => Mode::Dark,
        _ if system_dark => Mode::Dark,
        _ => Mode::Light,
    }
}

fn system_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn set(mode: Mode) -> bool {
    let raw = match mode {
        Mode::Light => LIGHT,
        Mode::Dark => DARK,
    };
    MODE.swap(raw, Ordering::Relaxed) != raw
}

pub fn refresh(cx: &mut App) -> bool {
    let ui_theme = crate::config::GlobalSettings::load().ui_theme;
    set(resolve(ui_theme, system_dark(cx.window_appearance())))
}

pub fn observe(window: &mut Window) {
    apply_window(window);
    window
        .observe_window_appearance(|window, cx| {
            if refresh(cx) {
                crate::manager::refresh_theme(cx);
                crate::debug::refresh(cx);
            }
            let handle = window.window_handle();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| apply_window(window));
            });
        })
        .detach();
}

pub fn apply_window(window: &Window) {
    let Ok(hwnd) = crate::desktop::handle(window) else {
        return;
    };
    let dark = BOOL::from(MODE.load(Ordering::Relaxed) == DARK);
    // SAFETY: hwnd belongs to the live GPUI window and dark stays valid for this call.
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        )
    };
}

fn palette() -> &'static Palette {
    if MODE.load(Ordering::Relaxed) == LIGHT {
        &LIGHT_PALETTE
    } else {
        &DARK_PALETTE
    }
}

pub fn base() -> u32 {
    palette().base
}

pub fn panel() -> u32 {
    palette().panel
}

pub fn canvas() -> u32 {
    palette().canvas
}

pub fn text() -> u32 {
    palette().text
}

pub fn muted() -> u32 {
    palette().muted
}

pub fn border() -> u32 {
    palette().border
}

pub fn selection() -> u32 {
    palette().selection
}

pub fn hover() -> u32 {
    palette().hover
}

pub fn pressed() -> u32 {
    palette().pressed
}

pub fn accent() -> u32 {
    palette().accent
}

pub fn accent_hover() -> u32 {
    palette().accent_hover
}

pub fn accent_pressed() -> u32 {
    palette().accent_pressed
}

pub fn ink() -> u32 {
    palette().ink
}

pub fn error() -> u32 {
    palette().error
}

pub fn warning() -> u32 {
    palette().warning
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_mode_matches_rainmeter_values() {
        assert_eq!(resolve(0, false), Mode::Light);
        assert_eq!(resolve(0, true), Mode::Dark);
        assert_eq!(resolve(1, true), Mode::Light);
        assert_eq!(resolve(2, false), Mode::Dark);
        assert_eq!(resolve(3, true), Mode::Dark);
    }

    #[test]
    fn light_and_dark_palettes_are_distinct() {
        assert_ne!(LIGHT_PALETTE.base, DARK_PALETTE.base);
        assert_ne!(LIGHT_PALETTE.panel, DARK_PALETTE.panel);
        assert_ne!(LIGHT_PALETTE.text, DARK_PALETTE.text);
        assert_ne!(LIGHT_PALETTE.accent, DARK_PALETTE.accent);
    }
}
