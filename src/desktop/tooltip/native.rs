use crate::meter::tooltip::Tooltip;
use anyhow::{Result, ensure};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::{Controls::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PWSTR},
};

pub(super) struct TipWindow {
    hwnd: HWND,
    owner: HWND,
    tip: Tooltip,
    area: RECT,
    width: i32,
    text: Vec<u16>,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

impl TipWindow {
    pub fn new(owner: HWND, tip: Tooltip, area: RECT, width: i32, skin: &Path) -> Result<Self> {
        let flags = TTS_NOPREFIX | TTS_ALWAYSTIP | if tip.balloon { TTS_BALLOON } else { 0 };
        // SAFETY: The owner is a live GPUI window on this thread. No application data is retained.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(flags),
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )?
        };
        let text = wide(&tip.text);
        let mut control = Self {
            hwnd,
            owner,
            tip,
            area,
            width,
            text,
        };
        ensure!(
            control.tool(TTM_ADDTOOLW) != 0,
            "could not register tooltip"
        );
        control.set_width();
        if !control.tip.title.is_empty() {
            control.set_title(skin);
        }
        Ok(control)
    }

    fn tool(&mut self, message: u32) -> isize {
        let info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.owner,
            uId: 1,
            rect: self.area,
            lpszText: PWSTR(self.text.as_mut_ptr()),
            ..Default::default()
        };
        // SAFETY: TOOLINFO is borrowed synchronously and the UTF-16 allocation remains owned by this control.
        unsafe {
            SendMessageW(
                self.hwnd,
                message,
                None,
                Some(LPARAM(std::ptr::from_ref(&info) as isize)),
            )
            .0
        }
    }

    fn set_width(&self) {
        // SAFETY: This message accepts the maximum width as a signed integer, with -1 disabling wrapping.
        unsafe {
            SendMessageW(
                self.hwnd,
                TTM_SETMAXTIPWIDTH,
                None,
                Some(LPARAM(self.width as isize)),
            );
        }
    }

    fn set_title(&self, skin: &Path) {
        let title = wide(&self.tip.title);
        let mut owned = None;
        // SAFETY: Built-in icons are shared. TTM_SETTITLEW copies the title and icon synchronously,
        // so only the file-loaded icon needs to be released after the call.
        unsafe {
            let icon = match self.tip.icon.to_ascii_lowercase().as_str() {
                _ if self.tip.title.is_empty() => 0,
                "" => 0,
                "info" => TTI_INFO.0 as usize,
                "warning" => TTI_WARNING.0 as usize,
                "error" => TTI_ERROR.0 as usize,
                "question" => LoadIconW(None, IDI_QUESTION).map_or(0, |i| i.0 as usize),
                "shield" => LoadIconW(None, IDI_SHIELD).map_or(0, |i| i.0 as usize),
                _ => {
                    let path = skin.with_file_name(&self.tip.icon);
                    let file = HSTRING::from(path.as_os_str());
                    owned = LoadImageW(None, &file, IMAGE_ICON, 0, 0, LR_LOADFROMFILE)
                        .ok()
                        .map(|h| HICON(h.0));
                    owned.map_or(0, |i| i.0 as usize)
                }
            };
            SendMessageW(
                self.hwnd,
                TTM_SETTITLEW,
                Some(WPARAM(icon)),
                Some(LPARAM(title.as_ptr() as isize)),
            );
            if let Some(icon) = owned
                && let Err(error) = DestroyIcon(icon)
            {
                eprintln!("ToolTipIcon: {error}");
            }
        }
    }

    pub fn update(&mut self, tip: &Tooltip, area: RECT, width: i32, skin: &Path) -> bool {
        if self.tip.balloon != tip.balloon {
            return false;
        }
        if self.tip.icon != tip.icon || self.tip.title != tip.title {
            self.tip.icon.clone_from(&tip.icon);
            self.tip.title.clone_from(&tip.title);
            self.set_title(skin);
        }
        if self.width != width {
            self.width = width;
            self.set_width();
        }
        if self.area != area {
            self.area = area;
            self.tool(TTM_NEWTOOLRECTW);
        }
        if self.tip.text != tip.text {
            self.tip.text.clone_from(&tip.text);
            let old = std::mem::replace(&mut self.text, wide(&tip.text));
            self.tool(TTM_UPDATETIPTEXTW);
            drop(old);
        }
        true
    }
}

impl Drop for TipWindow {
    fn drop(&mut self) {
        // SAFETY: A closed owner may already have destroyed the popup. Only release our own remaining window.
        unsafe {
            if GetWindow(self.hwnd, GW_OWNER) == Ok(self.owner) {
                self.tool(TTM_DELTOOLW);
                if let Err(error) = DestroyWindow(self.hwnd) {
                    eprintln!("Tooltip window: {error}");
                }
            }
        }
    }
}
