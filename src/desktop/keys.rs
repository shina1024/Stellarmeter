use anyhow::{Result, bail};
use std::mem::size_of;
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
        VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
        VK_VOLUME_DOWN, VK_VOLUME_MUTE, VK_VOLUME_UP,
    },
    WindowsAndMessaging::GetMessageExtraInfo,
};

use crate::effect::Key;

impl Key {
    fn virtual_key(self) -> VIRTUAL_KEY {
        match self {
            Self::MediaNextTrack => VK_MEDIA_NEXT_TRACK,
            Self::MediaPrevTrack => VK_MEDIA_PREV_TRACK,
            Self::MediaStop => VK_MEDIA_STOP,
            Self::MediaPlayPause => VK_MEDIA_PLAY_PAUSE,
            Self::VolumeMute => VK_VOLUME_MUTE,
            Self::VolumeDown => VK_VOLUME_DOWN,
            Self::VolumeUp => VK_VOLUME_UP,
        }
    }
}

pub fn send(key: Key) -> Result<()> {
    // SAFETY: GetMessageExtraInfo reads the calling thread's last message information.
    let extra = unsafe { GetMessageExtraInfo() }.0 as usize;
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key.virtual_key(),
                wScan: 0,
                dwFlags: KEYBD_EVENT_FLAGS::default(),
                time: 0,
                dwExtraInfo: extra,
            },
        },
    };
    let mut inputs = [input, input];
    inputs[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    // SAFETY: SendInput reads the two initialized INPUT structures synchronously.
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    if sent as usize != inputs.len() {
        bail!("failed to send key");
    }
    Ok(())
}
