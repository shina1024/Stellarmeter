use crate::ini::Options;
use anyhow::{Result, bail};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{FindWindowW, GetWindowTextW, PostMessageW, SendMessageW},
    },
    core::PCWSTR,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRequest {
    pub class: String,
    pub name: String,
    pub message: u32,
    pub wparam: u32,
    pub lparam: u32,
}

pub struct WindowMessage {
    class: String,
    name: String,
    message: u32,
    wparam: u32,
    lparam: u32,
}

impl WindowMessage {
    pub fn parse(opts: &Options) -> Result<Self> {
        let class = opts
            .get("windowclass")
            .map_or("", String::as_str)
            .to_owned();
        let name = opts.get("windowname").map_or("", String::as_str).to_owned();
        let (message, wparam, lparam) = opts
            .get("windowmessage")
            .and_then(|raw| parse_triple(raw))
            .unwrap_or_default();
        Ok(Self {
            class,
            name,
            message,
            wparam,
            lparam,
        })
    }

    pub fn read(&self, allow_launch: bool, text: &mut Option<String>) -> Result<(f64, f64)> {
        let Some(hwnd) = find_window(&self.class, &self.name) else {
            if self.message == 0 {
                *text = Some(String::new());
            }
            return Ok((0., 1.));
        };
        if self.message == 0 {
            let mut buffer = [0u16; 256];
            // SAFETY: hwnd came from FindWindowW and buffer is a writable 256-element slice.
            let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
            let len = usize::try_from(len).unwrap_or(0).min(buffer.len());
            *text = Some(String::from_utf16_lossy(&buffer[..len]));
            return Ok((0., 1.));
        }
        if !allow_launch {
            return Ok((0., 1.));
        }
        // SAFETY: hwnd came from FindWindowW and the message arguments are plain values.
        let result = unsafe {
            SendMessageW(
                hwnd,
                self.message,
                Some(WPARAM(self.wparam as usize)),
                Some(LPARAM(self.lparam as isize)),
            )
        };
        Ok((result.0 as f64, 1.))
    }

    pub fn send_request(&self, message: u32, wparam: u32, lparam: u32) -> SendRequest {
        SendRequest {
            class: self.class.clone(),
            name: self.name.clone(),
            message,
            wparam,
            lparam,
        }
    }
}

impl SendRequest {
    pub fn send(&self) -> Result<()> {
        let Some(hwnd) = find_window(&self.class, &self.name) else {
            bail!("unable to find window");
        };
        // SAFETY: hwnd came from FindWindowW and the message arguments are plain values.
        unsafe {
            PostMessageW(
                Some(hwnd),
                self.message,
                WPARAM(self.wparam as usize),
                LPARAM(self.lparam as isize),
            )?
        };
        Ok(())
    }
}

pub fn parse_triple(raw: &str) -> Option<(u32, u32, u32)> {
    let (message, rest) = leading_u32(raw)?;
    let (wparam, rest) = leading_u32(rest)?;
    let (lparam, _) = leading_u32(rest)?;
    Some((message, wparam, lparam))
}

fn leading_u32(raw: &str) -> Option<(u32, &str)> {
    let raw = raw.trim_start_matches(char::is_whitespace);
    let bytes = raw.as_bytes();
    let negative = bytes.first() == Some(&b'-');
    let mut index = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let start = index;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
    }
    if index == start {
        return None;
    }
    let magnitude = raw[start..index]
        .parse::<u64>()
        .ok()?
        .min(u64::from(u32::MAX)) as u32;
    let value = if negative {
        0u32.wrapping_sub(magnitude)
    } else {
        magnitude
    };
    Some((value, &raw[index..]))
}

fn find_window(class: &str, name: &str) -> Option<HWND> {
    let class: Vec<u16> = class.encode_utf16().chain([0]).collect();
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let class = if class.len() > 1 {
        PCWSTR(class.as_ptr())
    } else {
        PCWSTR::null()
    };
    let name = if name.len() > 1 {
        PCWSTR(name.as_ptr())
    } else {
        PCWSTR::null()
    };
    if class.is_null() && name.is_null() {
        return None;
    }
    // SAFETY: each pointer is null or references a live NUL-terminated UTF-16 buffer.
    unsafe { FindWindowW(class, name) }.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triple_parsing_matches_unsigned_scanf_prefix_rules() {
        assert_eq!(parse_triple("1024 0 104"), Some((1024, 0, 104)));
        assert_eq!(
            parse_triple("  1024\t0\n104 trailing"),
            Some((1024, 0, 104))
        );
        assert_eq!(parse_triple("1024abc 0 104"), None);
        assert_eq!(parse_triple("1024 0"), None);
        assert_eq!(parse_triple("-1 2 3"), Some((u32::MAX, 2, 3)));
        assert_eq!(parse_triple("4294967296 2 3"), Some((u32::MAX, 2, 3)));
    }
}
