use crate::ini::Options;
use std::time::{Duration, Instant};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) struct HotKey {
    keys: Vec<VIRTUAL_KEY>,
    status: bool,
    active: bool,
    repeat: Option<Instant>,
}

impl HotKey {
    pub fn parse(options: &Options) -> Option<Self> {
        let spec = options.get("hotkey")?.trim().to_ascii_uppercase();
        let (spec, status) = spec
            .strip_suffix(" STATUS")
            .map_or((spec.as_str(), false), |s| (s, true));
        let mut keys = spec
            .split_whitespace()
            .map(key)
            .collect::<Option<Vec<_>>>()?;
        if !keys.iter().any(|k| k.0 > VK_XBUTTON2.0)
            || status && !matches!(keys.as_slice(), [VK_CAPITAL | VK_SCROLL | VK_NUMLOCK])
        {
            return None;
        }
        for (generic, left, right) in [
            (VK_MENU, VK_LMENU, VK_RMENU),
            (VK_CONTROL, VK_LCONTROL, VK_RCONTROL),
            (VK_SHIFT, VK_LSHIFT, VK_RSHIFT),
        ] {
            if keys.contains(&generic) {
                keys.retain(|&k| k != left && k != right);
            }
        }
        Some(Self {
            keys,
            status,
            active: true,
            repeat: None,
        })
    }

    pub fn inherit(&mut self, previous: &Self) {
        self.active = previous.active;
        if previous.keys == self.keys {
            self.repeat = previous.repeat;
        }
    }

    pub fn command(&mut self, action: &str) {
        self.active = match action.trim().to_ascii_lowercase().as_str() {
            "start" => true,
            "stop" => false,
            "toggle" => !self.active,
            _ => return,
        };
        if !self.active {
            self.repeat = None;
        }
    }

    pub fn value(&self) -> f64 {
        if !self.status {
            return 0.;
        }
        // SAFETY: status parsing requires exactly one toggle key, passed by value.
        f64::from(unsafe { GetKeyState(i32::from(self.keys[0].0)) } & 1)
    }

    pub fn poll(&mut self, enabled: bool, now: Instant) -> Option<&'static str> {
        self.transition(enabled, now, |key| {
            // SAFETY: only the configured shortcut's virtual-key codes are queried, by value.
            unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
        })
    }

    fn transition(
        &mut self,
        enabled: bool,
        now: Instant,
        pressed: impl Fn(VIRTUAL_KEY) -> bool,
    ) -> Option<&'static str> {
        if !enabled || !self.active {
            self.repeat = None;
            return None;
        }
        if !self.keys.iter().copied().all(pressed) {
            return self.repeat.take().map(|_| "keyupaction");
        }
        match self.repeat {
            None => self.repeat = Some(now + Duration::from_millis(500)),
            Some(next) if now >= next && !self.status => {
                self.repeat = Some(now + Duration::from_millis(33));
            }
            _ => return None,
        }
        Some("keydownaction")
    }
}

fn key(token: &str) -> Option<VIRTUAL_KEY> {
    if let [byte] = token.as_bytes()
        && byte.is_ascii_alphanumeric()
    {
        return Some(VIRTUAL_KEY(u16::from(*byte)));
    }
    if let Some(n) = token
        .strip_prefix('F')
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(VIRTUAL_KEY(VK_F1.0 + n - 1));
    }
    if let Some(n) = token
        .strip_prefix("NUM")
        .and_then(|n| n.parse::<u16>().ok())
        .filter(|&n| n < 10)
    {
        return Some(VIRTUAL_KEY(VK_NUMPAD0.0 + n));
    }
    Some(match token {
        "LBUTTON" => VK_LBUTTON,
        "RBUTTON" => VK_RBUTTON,
        "MBUTTON" => VK_MBUTTON,
        "XBUTTON1" => VK_XBUTTON1,
        "XBUTTON2" => VK_XBUTTON2,
        "MULT" => VK_MULTIPLY,
        "ADD" => VK_ADD,
        "SUBTRACT" => VK_SUBTRACT,
        "DECIMAL" => VK_DECIMAL,
        "DIVIDE" => VK_DIVIDE,
        "PAGEUP" => VK_PRIOR,
        "PAGEDOWN" => VK_NEXT,
        "END" => VK_END,
        "HOME" => VK_HOME,
        "LEFT" => VK_LEFT,
        "UP" => VK_UP,
        "RIGHT" => VK_RIGHT,
        "DOWN" => VK_DOWN,
        "INSERT" => VK_INSERT,
        "DELETE" => VK_DELETE,
        "PAUSE" => VK_PAUSE,
        "PRINTSCREEN" => VK_SNAPSHOT,
        "BACKSPACE" => VK_BACK,
        "TAB" => VK_TAB,
        "ENTER" => VK_RETURN,
        "CAPSLOCK" => VK_CAPITAL,
        "NUMLOCK" => VK_NUMLOCK,
        "SCROLLLOCK" => VK_SCROLL,
        "ESCAPE" => VK_ESCAPE,
        "SPACE" => VK_SPACE,
        "LWIN" => VK_LWIN,
        "RWIN" => VK_RWIN,
        "MENU" => VK_APPS,
        "SHIFT" => VK_SHIFT,
        "LSHIFT" => VK_LSHIFT,
        "RSHIFT" => VK_RSHIFT,
        "CTRL" => VK_CONTROL,
        "LCTRL" => VK_LCONTROL,
        "RCTRL" => VK_RCONTROL,
        "ALT" => VK_MENU,
        "LALT" => VK_LMENU,
        "RALT" => VK_RMENU,
        "COLON" | ";" => VK_OEM_1,
        "PLUS" | "+" => VK_OEM_PLUS,
        "MINUS" | "-" => VK_OEM_MINUS,
        "COMMA" | "," => VK_OEM_COMMA,
        "PERIOD" | "." => VK_OEM_PERIOD,
        "FORWARDSLASH" | "/" => VK_OEM_2,
        "BACKTICK" => VK_OEM_3,
        "LBRACKET" | "[" => VK_OEM_4,
        "BACKSLASH" | "\\" => VK_OEM_5,
        "RBRACKET" | "]" => VK_OEM_6,
        "QUOTE" | "'" => VK_OEM_7,
        _ => {
            let (digits, base) = [("0X", 16), ("0B", 2), ("0O", 8)]
                .into_iter()
                .find_map(|(prefix, base)| token.strip_prefix(prefix).map(|s| (s, base)))
                .unwrap_or((token, 10));
            VIRTUAL_KEY(
                u16::from_str_radix(digits, base)
                    .ok()
                    .filter(|n| (1..=254).contains(n))?,
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(spec: &str) -> Option<HotKey> {
        HotKey::parse(&Options::from([("hotkey".into(), spec.into())]))
    }

    #[test]
    fn recognizes_shortcuts_virtual_keys_and_lock_status() {
        for token in ["A", "65", "0x41", "0o101", "0b1000001"] {
            let key = parse(&format!("LCtrl Ctrl Shift {token}")).unwrap();
            assert_eq!(key.keys, [VK_CONTROL, VK_SHIFT, VK_A]);
        }
        assert_eq!(parse("F24").unwrap().keys, [VK_F24]);
        assert_eq!(parse("num6").unwrap().keys, [VK_NUMPAD6]);
        assert_eq!(parse("ESCAPE").unwrap().keys, [VK_ESCAPE]);
        assert!(parse("CapsLock Status").unwrap().status);
        for invalid in ["", "f25", "0xff", "missing", "up status", "lbutton"] {
            assert!(parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn release_follows_a_complete_shortcut_and_stop_cancels_pending_actions() {
        let mut key = parse("Ctrl UP").unwrap();
        let now = Instant::now();
        assert_eq!(key.transition(true, now, |k| k == VK_UP), None);
        assert_eq!(key.transition(true, now, |_| true), Some("keydownaction"));
        assert_eq!(key.transition(true, now, |_| true), None);
        let later = now + Duration::from_millis(510);
        assert_eq!(key.transition(true, later, |_| true), Some("keydownaction"));
        let mut reloaded = parse("ctrl up").unwrap();
        reloaded.inherit(&key);
        assert_eq!(
            reloaded.transition(true, later, |k| k == VK_CONTROL),
            Some("keyupaction")
        );
        assert_eq!(reloaded.transition(true, later, |_| false), None);
        key.command("Stop");
        assert_eq!(key.transition(true, later, |_| false), None);
        key.command("toggle");
        assert_eq!(key.transition(true, later, |_| true), Some("keydownaction"));
        assert_eq!(key.transition(false, later, |_| true), None);
        assert_eq!(key.transition(true, later, |_| false), None);
    }
}
