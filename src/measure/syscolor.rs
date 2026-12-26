use crate::ini::Options;
use windows::Win32::Graphics::{Dwm::DwmGetColorizationColor, Gdi::*};

enum Source {
    System(SYS_COLOR_INDEX),
    Accent,
    Aero,
    Dwm,
}

pub(super) struct SysColor {
    source: Source,
    display: String,
    hex: bool,
}

fn system_color(name: &str) -> Option<SYS_COLOR_INDEX> {
    Some(match name {
        "scrollbar" => COLOR_SCROLLBAR,
        "desktop" => COLOR_DESKTOP,
        "activecaption" => COLOR_ACTIVECAPTION,
        "inactivecaption" => COLOR_INACTIVECAPTION,
        "menu" => COLOR_MENU,
        "window" => COLOR_WINDOW,
        "windowframe" => COLOR_WINDOWFRAME,
        "menutext" => COLOR_MENUTEXT,
        "windowtext" => COLOR_WINDOWTEXT,
        "captiontext" => COLOR_CAPTIONTEXT,
        "activeborder" => COLOR_ACTIVEBORDER,
        "inactiveborder" => COLOR_INACTIVEBORDER,
        "appworkspace" => COLOR_APPWORKSPACE,
        "highlight" => COLOR_HIGHLIGHT,
        "highlighttext" => COLOR_HIGHLIGHTTEXT,
        "buttonface" => COLOR_BTNFACE,
        "buttonshadow" => COLOR_BTNSHADOW,
        "graytext" => COLOR_GRAYTEXT,
        "buttontext" => COLOR_BTNTEXT,
        "inactivecaptiontext" => COLOR_INACTIVECAPTIONTEXT,
        "buttonhighlight" => COLOR_BTNHIGHLIGHT,
        "3ddarkshadow" => COLOR_3DDKSHADOW,
        "3dlight" => COLOR_3DLIGHT,
        "tooltiptext" => COLOR_INFOTEXT,
        "tooltipbackground" => COLOR_INFOBK,
        "hyperlink" => COLOR_HOTLIGHT,
        "activecaptiongradient" => COLOR_GRADIENTACTIVECAPTION,
        "inactivecaptiongradient" => COLOR_GRADIENTINACTIVECAPTION,
        "menuhighlight" => COLOR_MENUHILIGHT,
        "menubar" => COLOR_MENUBAR,
        _ => return None,
    })
}

fn dwm_setting(name: &str) -> Option<u32> {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\DWM")
        .ok()?
        .get_u32(name)
        .ok()
}

fn aero() -> Option<u32> {
    let mut color = 0;
    let mut opaque = Default::default();
    // SAFETY: DWM writes to two independent stack outputs for this call only.
    unsafe { DwmGetColorizationColor(&mut color, &mut opaque).ok()? };
    Some(color)
}

impl SysColor {
    pub fn parse(opts: &Options) -> Option<Self> {
        let kind = opts
            .get("colortype")
            .map_or("accent", String::as_str)
            .to_ascii_lowercase();
        let source = match kind.as_str() {
            "accent" => Source::Accent,
            "aero" => Source::Aero,
            "dwm_color" => Source::Dwm,
            _ => Source::System(system_color(&kind)?),
        };
        Some(Self {
            source,
            display: opts
                .get("displaytype")
                .map_or("all", String::as_str)
                .to_ascii_lowercase(),
            hex: opts
                .get("hex")
                .is_some_and(|v| crate::formula::number(v).is_ok_and(|n| n != 0.)),
        })
    }

    fn channels(&self) -> Option<[u8; 4]> {
        let color = match self.source {
            Source::System(index) => return Some(unsafe { GetSysColor(index) }.to_le_bytes()),
            Source::Accent => {
                if let Some(color) = dwm_setting("AccentColor") {
                    return Some(color.to_le_bytes());
                }
                aero()?
            }
            Source::Aero => aero()?,
            Source::Dwm => dwm_setting("ColorizationColor").or_else(aero)?,
        };
        let [a, r, g, b] = color.to_be_bytes();
        Some([r, g, b, a])
    }

    pub fn read(&self, text: &mut Option<String>) -> f64 {
        let Some(channels) = self.channels() else {
            *text = Some(String::new());
            return -1.;
        };
        let selected = match self.display.as_str() {
            "red" => &channels[..1],
            "green" => &channels[1..2],
            "blue" => &channels[2..3],
            "alpha" if channels[3] == 0 => &channels[..0],
            "alpha" => &channels[3..],
            "rgb" => &channels[..3],
            _ if channels[3] == 0 => &channels[..3],
            _ => &channels[..],
        };
        *text = Some(if self.hex {
            selected.iter().map(|v| format!("{v:02X}")).collect()
        } else {
            selected
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(",")
        });
        if selected.is_empty() { -1. } else { 1. }
    }
}
