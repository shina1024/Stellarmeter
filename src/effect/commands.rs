use anyhow::{Result, bail};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    MediaNextTrack,
    MediaPrevTrack,
    MediaStop,
    MediaPlayPause,
    VolumeMute,
    VolumeDown,
    VolumeUp,
}

impl Key {
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "medianexttrack" => Self::MediaNextTrack,
            "mediaprevtrack" => Self::MediaPrevTrack,
            "mediastop" => Self::MediaStop,
            "mediaplaypause" => Self::MediaPlayPause,
            "volumemute" => Self::VolumeMute,
            "volumedown" => Self::VolumeDown,
            "volumeup" => Self::VolumeUp,
            _ => bail!("unknown key {name}"),
        })
    }

    pub fn command(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "nexttrack" => Self::MediaNextTrack,
            "prevtrack" => Self::MediaPrevTrack,
            "stop" => Self::MediaStop,
            "playpause" => Self::MediaPlayPause,
            "volumemute" => Self::VolumeMute,
            "volumedown" => Self::VolumeDown,
            "volumeup" => Self::VolumeUp,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperStyle {
    Center,
    Tile,
    Stretch,
    Fit,
    Fill,
    Span,
}

impl WallpaperStyle {
    pub fn parse(raw: &str) -> Result<Self> {
        Ok(match raw.to_ascii_lowercase().as_str() {
            "center" => Self::Center,
            "tile" => Self::Tile,
            "stretch" => Self::Stretch,
            "fit" => Self::Fit,
            "fill" => Self::Fill,
            "span" => Self::Span,
            _ => anyhow::bail!("invalid SetWallpaper position"),
        })
    }
}

#[derive(Clone)]
pub struct Wallpaper {
    pub file: PathBuf,
    pub style: Option<WallpaperStyle>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    Play { file: PathBuf, looped: bool },
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    Skin,
    Custom,
    Selection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRequest {
    pub class: String,
    pub name: String,
    pub message: u32,
    pub wparam: u32,
    pub lparam: u32,
}

#[derive(Debug, PartialEq)]
pub(crate) struct DiskCommand {
    pub background: bool,
    pub(crate) action: DiskAction,
}

#[derive(Debug, PartialEq)]
pub(crate) enum DiskAction {
    Open(char),
    Eject(char),
    EjectDrive(Vec<char>),
    RemoveAll,
    DisMount(char),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecycleCommand {
    Open,
    Empty,
    EmptySilent,
}

impl RecycleCommand {
    pub fn parse(action: &str) -> Option<Self> {
        if action.eq_ignore_ascii_case("openbin") {
            Some(Self::Open)
        } else if action.eq_ignore_ascii_case("emptybin") {
            Some(Self::Empty)
        } else if action.eq_ignore_ascii_case("emptybinsilent") {
            Some(Self::EmptySilent)
        } else {
            None
        }
    }
}
