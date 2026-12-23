use crate::{com::Com, formula::number, ini::Options};
use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, Local};
use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::{
    Media::{
        Control::{
            GlobalSystemMediaTransportControlsSession,
            GlobalSystemMediaTransportControlsSessionManager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        },
        MediaPlaybackAutoRepeatMode,
    },
    Storage::Streams::DataReader,
};

const TICKS_PER_SECOND: f64 = 10_000_000.0;
const MAX_COVER_BYTES: u64 = 16 * 1024 * 1024;
const SNAPSHOT_TTL: Duration = Duration::from_millis(100);

static SNAPSHOT: OnceLock<Mutex<Option<(Instant, Snapshot)>>> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayerType {
    Artist,
    Album,
    Title,
    Number,
    Year,
    Genre,
    Cover,
    File,
    Duration,
    Lyrics,
    Position,
    Progress,
    Rating,
    Repeat,
    Shuffle,
    State,
    Status,
    Volume,
}

impl PlayerType {
    fn parse(raw: &str) -> Result<Self> {
        Ok(match raw.trim().to_ascii_lowercase().as_str() {
            "artist" => Self::Artist,
            "album" => Self::Album,
            "title" => Self::Title,
            "number" => Self::Number,
            "year" => Self::Year,
            "genre" => Self::Genre,
            "cover" => Self::Cover,
            "file" => Self::File,
            "duration" => Self::Duration,
            "lyrics" => Self::Lyrics,
            "position" => Self::Position,
            "progress" => Self::Progress,
            "rating" => Self::Rating,
            "repeat" => Self::Repeat,
            "shuffle" => Self::Shuffle,
            "state" => Self::State,
            "status" => Self::Status,
            "volume" => Self::Volume,
            other => bail!("unknown PlayerType {other}"),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Player {
    Windows,
    Parent(String),
    Unsupported(String),
}

impl Player {
    fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
            return Self::Windows;
        };
        if let Some(name) = raw
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            return Self::Parent(name.trim().to_owned());
        }
        match raw.to_ascii_lowercase().as_str() {
            "windows" | "spotify" => Self::Windows,
            _ => Self::Unsupported(raw.to_owned()),
        }
    }

    fn supported(&self) -> bool {
        !matches!(self, Self::Unsupported(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Command {
    Play,
    Pause,
    TogglePlay,
    Stop,
    Next,
    Previous,
    SetPosition(String),
    SetShuffle(i32),
    SetRepeat(i32),
    Unsupported(String),
}

impl Command {
    fn parse(raw: &str) -> Result<Self> {
        let raw = raw.trim();
        let (verb, argument) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
        let verb = verb.to_ascii_lowercase();
        let argument = argument.trim();
        Ok(match verb.as_str() {
            "play" => Self::Play,
            "pause" => Self::Pause,
            "playpause" | "toggleplay" => Self::TogglePlay,
            "stop" => Self::Stop,
            "next" | "nexttrack" => Self::Next,
            "previous" | "previoustrack" => Self::Previous,
            "setposition" => {
                ensure!(!argument.is_empty(), "SetPosition requires a value");
                Self::SetPosition(argument.to_owned())
            }
            "setshuffle" => Self::SetShuffle(parse_switch(argument)?),
            "setrepeat" => Self::SetRepeat(parse_switch(argument)?),
            "setvolume" | "setrating" | "openplayer" | "closeplayer" | "toggleplayer" => {
                Self::Unsupported(verb)
            }
            _ => bail!("unknown NowPlaying command {raw}"),
        })
    }
}

fn parse_switch(raw: &str) -> Result<i32> {
    let value = number(raw)?;
    ensure!(
        value == -1. || value == 0. || value == 1.,
        "expected -1, 0 or 1"
    );
    Ok(value as i32)
}

#[derive(Clone, Debug, Default)]
struct Snapshot {
    active: bool,
    state: i64,
    title: String,
    artist: String,
    album: String,
    genre: String,
    number: i64,
    duration: f64,
    position: f64,
    progress: f64,
    repeat: bool,
    shuffle: bool,
    track_key: String,
}

pub struct NowPlaying {
    player: Player,
    kind: PlayerType,
    disable_leading_zero: bool,
    last_track: Option<String>,
    track_changed: bool,
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    cover: Option<(String, String)>,
    cover_attempt: Option<Instant>,
}

impl NowPlaying {
    pub fn parse(opts: &Options) -> Result<Self> {
        let player = Player::parse(opts.get("playername").map(String::as_str));
        let kind = PlayerType::parse(opts.get("playertype").map_or("Title", String::as_str))?;
        let disable_leading_zero = opts
            .get("disableleadingzero")
            .is_some_and(|value| value == "1");
        Ok(Self {
            player,
            kind,
            disable_leading_zero,
            last_track: None,
            track_changed: false,
            manager: None,
            cover: None,
            cover_attempt: None,
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.player == previous.player {
            self.last_track = previous.last_track.take();
            self.track_changed = previous.track_changed;
            self.manager = previous.manager.take();
            self.cover = previous.cover.take();
            self.cover_attempt = previous.cover_attempt.take();
        }
        previous.track_changed = false;
    }

    pub fn read(&mut self, now: DateTime<Local>, text: &mut Option<String>) -> Result<(f64, f64)> {
        let _com = Com::enter().ok();
        if !self.player.supported() {
            return Ok(self.inactive(text));
        }
        let snapshot = snapshot(now);
        if !snapshot.active {
            self.last_track = None;
            return Ok(self.inactive(text));
        }
        if !matches!(self.player, Player::Parent(_)) {
            self.observe_track(&snapshot.track_key);
        }
        match self.kind {
            PlayerType::Artist => {
                *text = Some(snapshot.artist);
                Ok((0., 1.))
            }
            PlayerType::Album => {
                *text = Some(snapshot.album);
                Ok((0., 1.))
            }
            PlayerType::Title => {
                *text = Some(snapshot.title);
                Ok((0., 1.))
            }
            PlayerType::Number => Ok((snapshot.number as f64, 1.)),
            PlayerType::Year => Ok((0., 1.)),
            PlayerType::Genre => {
                *text = Some(snapshot.genre);
                Ok((0., 1.))
            }
            PlayerType::Cover => {
                *text = Some(self.cover_path(&snapshot)?);
                Ok((0., 1.))
            }
            PlayerType::File => {
                *text = Some(String::new());
                Ok((0., 1.))
            }
            PlayerType::Duration => {
                let duration = snapshot.duration.max(0.);
                *text = Some(format_time(
                    duration.round() as i64,
                    self.disable_leading_zero,
                ));
                Ok((duration, 1.))
            }
            PlayerType::Lyrics => {
                *text = Some(String::new());
                Ok((0., 1.))
            }
            PlayerType::Position => {
                let position = snapshot.position.max(0.);
                *text = Some(format_time(
                    position.round() as i64,
                    self.disable_leading_zero,
                ));
                Ok((position, 1.))
            }
            PlayerType::Progress => Ok((snapshot.progress, 100.)),
            PlayerType::Rating => Ok((0., 5.)),
            PlayerType::Repeat => Ok((u8::from(snapshot.repeat) as f64, 1.)),
            PlayerType::Shuffle => Ok((u8::from(snapshot.shuffle) as f64, 1.)),
            PlayerType::State => Ok((snapshot.state as f64, 1.)),
            PlayerType::Status => Ok((1., 1.)),
            PlayerType::Volume => Ok((0., 100.)),
        }
    }

    pub fn take_track_changed(&mut self) -> bool {
        let changed = self.track_changed;
        self.track_changed = false;
        changed
    }

    fn observe_track(&mut self, track_key: &str) {
        if track_key.is_empty() {
            return;
        }
        if self.last_track.as_deref() != Some(track_key) {
            self.track_changed = true;
            self.last_track = Some(track_key.to_owned());
        }
    }

    pub fn command(&mut self, raw: &str) -> Result<()> {
        let command = Command::parse(raw)?;
        let _com = Com::enter().ok();
        let Some(session) = self.session() else {
            return Ok(());
        };
        match command {
            Command::Play => {
                let _ = session.TryPlayAsync()?.join()?;
            }
            Command::Pause => {
                let _ = session.TryPauseAsync()?.join()?;
            }
            Command::TogglePlay => {
                let _ = session.TryTogglePlayPauseAsync()?.join()?;
            }
            Command::Stop => {
                let _ = session.TryStopAsync()?.join()?;
            }
            Command::Next => {
                let _ = session.TrySkipNextAsync()?.join()?;
            }
            Command::Previous => {
                let _ = session.TrySkipPreviousAsync()?.join()?;
            }
            Command::SetPosition(value) => set_position(&session, &value)?,
            Command::SetShuffle(mode) => set_shuffle(&session, mode)?,
            Command::SetRepeat(mode) => set_repeat(&session, mode)?,
            Command::Unsupported(verb) => {
                eprintln!("NowPlaying: {verb} is not supported for Windows media sessions");
            }
        }
        invalidate_snapshot();
        Ok(())
    }

    fn inactive(&self, text: &mut Option<String>) -> (f64, f64) {
        match self.kind {
            PlayerType::Duration | PlayerType::Position => {
                *text = Some(format_time(0, self.disable_leading_zero));
                (0., 1.)
            }
            PlayerType::Progress | PlayerType::Volume => (0., 100.),
            PlayerType::State => (0., 1.),
            PlayerType::Rating => (0., 5.),
            PlayerType::Artist
            | PlayerType::Album
            | PlayerType::Title
            | PlayerType::Genre
            | PlayerType::Cover
            | PlayerType::File
            | PlayerType::Lyrics => {
                *text = Some(String::new());
                (0., 1.)
            }
            PlayerType::Number
            | PlayerType::Year
            | PlayerType::Repeat
            | PlayerType::Shuffle
            | PlayerType::Status => (0., 1.),
        }
    }

    fn cover_path(&mut self, snapshot: &Snapshot) -> Result<String> {
        if snapshot.track_key.is_empty() {
            return Ok(String::new());
        }
        if let Some((key, path)) = &self.cover
            && key == &snapshot.track_key
        {
            if !path.is_empty() && Path::new(path).is_file() {
                return Ok(path.clone());
            }
            if path.is_empty()
                && self
                    .cover_attempt
                    .is_some_and(|attempt| attempt.elapsed() < Duration::from_secs(5))
            {
                return Ok(String::new());
            }
        }
        self.cover_attempt = Some(Instant::now());
        let path = fetch_cover(&snapshot.track_key).unwrap_or_default();
        self.cover = Some((snapshot.track_key.clone(), path.clone()));
        Ok(path)
    }

    fn session(&mut self) -> Option<GlobalSystemMediaTransportControlsSession> {
        if !self.player.supported() {
            return None;
        }
        let manager = if let Some(manager) = &self.manager {
            manager.clone()
        } else {
            let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                .ok()?
                .join()
                .ok()?;
            self.manager = Some(manager.clone());
            manager
        };
        manager.GetCurrentSession().ok()
    }
}

fn snapshot(now: DateTime<Local>) -> Snapshot {
    let cache = SNAPSHOT.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((at, value)) = guard.as_ref()
        && at.elapsed() < SNAPSHOT_TTL
    {
        return value.clone();
    }
    let next = fetch_snapshot(now);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((Instant::now(), next.clone()));
    }
    next
}

fn invalidate_snapshot() {
    if let Some(cache) = SNAPSHOT.get()
        && let Ok(mut guard) = cache.lock()
    {
        *guard = None;
    }
}

fn fetch_snapshot(now: DateTime<Local>) -> Snapshot {
    let _com = Com::enter().ok();
    let Ok(manager) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .and_then(|operation| operation.join())
    else {
        return Snapshot::default();
    };
    let Ok(session) = manager.GetCurrentSession() else {
        return Snapshot::default();
    };
    let Ok(properties) = session
        .TryGetMediaPropertiesAsync()
        .and_then(|operation| operation.join())
    else {
        return Snapshot::default();
    };
    let Ok(playback) = session.GetPlaybackInfo() else {
        return Snapshot::default();
    };
    let Ok(status) = playback.PlaybackStatus() else {
        return Snapshot::default();
    };
    let source = session
        .SourceAppUserModelId()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let active = status != PlaybackStatus::Closed;
    let state = if !active {
        0
    } else if status == PlaybackStatus::Playing {
        1
    } else if status == PlaybackStatus::Paused {
        2
    } else {
        0
    };
    let title = properties
        .Title()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let artist = properties
        .Artist()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let album = properties
        .AlbumTitle()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
    let genre = properties
        .Genres()
        .ok()
        .and_then(|genres| {
            let values = (0..genres.Size().ok()?)
                .filter_map(|index| genres.GetAt(index).ok())
                .map(|value| value.to_string_lossy())
                .collect::<Vec<_>>();
            Some(values.join(", "))
        })
        .unwrap_or_default();
    let number = i64::from(properties.TrackNumber().unwrap_or(0));
    let rate = playback
        .PlaybackRate()
        .ok()
        .and_then(|value| value.Value().ok())
        .filter(|value| value.is_finite() && *value > 0.)
        .unwrap_or(1.);
    let (duration, position) = timeline(session.clone(), now, state, rate);
    let progress = if duration > 0. {
        (position / duration * 100.).clamp(0., 100.)
    } else {
        0.
    };
    let repeat = playback
        .AutoRepeatMode()
        .ok()
        .and_then(|mode| mode.Value().ok())
        .is_some_and(|mode| mode != MediaPlaybackAutoRepeatMode::None);
    let shuffle = playback
        .IsShuffleActive()
        .ok()
        .and_then(|value| value.Value().ok())
        .unwrap_or(false);
    let track_key = if title.is_empty() && artist.is_empty() && album.is_empty() {
        String::new()
    } else {
        format!("{source}\u{1f}{title}\u{1f}{artist}\u{1f}{album}\u{1f}{number}")
    };
    Snapshot {
        active,
        state,
        title,
        artist,
        album,
        genre,
        number,
        duration,
        position,
        progress,
        repeat,
        shuffle,
        track_key,
    }
}

fn timeline(
    session: GlobalSystemMediaTransportControlsSession,
    now: DateTime<Local>,
    state: i64,
    rate: f64,
) -> (f64, f64) {
    let Ok(timeline) = session.GetTimelineProperties() else {
        return (0., 0.);
    };
    let start = timeline.StartTime().map(|value| value.ticks()).unwrap_or(0);
    let end = timeline.EndTime().map(|value| value.ticks()).unwrap_or(0);
    let position = timeline.Position().map(|value| value.ticks()).unwrap_or(0);
    let duration = (end - start).max(0) as f64 / TICKS_PER_SECOND;
    let mut position = (position - start).max(0) as f64 / TICKS_PER_SECOND;
    if state == 1
        && let Ok(updated) = timeline.LastUpdatedTime()
    {
        let elapsed = now
            .timestamp_millis()
            .saturating_sub(updated.unix_millis())
            .clamp(0, 86_400_000);
        position += elapsed as f64 / 1000. * rate;
    }
    if duration > 0. {
        position = position.clamp(0., duration);
    }
    (duration, position)
}

fn fetch_cover(track_key: &str) -> Option<String> {
    let _com = Com::enter().ok();
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
        .ok()?
        .join()
        .ok()?;
    let session = manager.GetCurrentSession().ok()?;
    let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let thumbnail = properties.Thumbnail().ok()?;
    let stream = thumbnail.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > MAX_COVER_BYTES {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let mut bytes = Vec::with_capacity(size as usize);
    let mut remaining = size;
    while remaining > 0 {
        let requested = remaining.min(64 * 1024) as u32;
        let loaded = reader.LoadAsync(requested).ok()?.join().ok()?;
        if loaded == 0 {
            break;
        }
        let mut chunk = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut chunk).ok()?;
        bytes.extend_from_slice(&chunk);
        remaining -= u64::from(loaded);
    }
    let _ = reader.Close();
    let _ = stream.Close();
    if bytes.is_empty() {
        return None;
    }
    let directory = cover_directory()?;
    std::fs::create_dir_all(&directory).ok()?;
    let path = directory.join(format!(
        "cover-{:016x}.{}",
        fnv1a(track_key.as_bytes()),
        image_extension(&bytes)
    ));
    std::fs::write(&path, &bytes).ok()?;
    Some(path.to_string_lossy().into_owned())
}

fn cover_directory() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    Some(base.join("Stellarmeter").join("NowPlaying"))
}

fn image_extension(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "jpg"
    } else if bytes.starts_with(b"GIF8") {
        "gif"
    } else if bytes.starts_with(b"BM") {
        "bmp"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "webp"
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        "tif"
    } else if bytes.starts_with(b"\0\0\x01\0") {
        "ico"
    } else {
        "png"
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn format_time(seconds: i64, disable_leading_zero: bool) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let seconds = seconds % 60;
    if hours > 0 {
        if disable_leading_zero {
            format!("{hours}:{minutes:02}:{seconds:02}")
        } else {
            format!("{hours:02}:{minutes:02}:{seconds:02}")
        }
    } else if disable_leading_zero {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

fn set_position(session: &GlobalSystemMediaTransportControlsSession, raw: &str) -> Result<()> {
    let value = number(raw).context("SetPosition")?;
    let relative = raw.trim_start().starts_with(['+', '-']);
    let Ok(playback) = session.GetPlaybackInfo() else {
        return Ok(());
    };
    let state = match playback.PlaybackStatus().ok() {
        Some(status) if status == PlaybackStatus::Playing => 1,
        Some(status) if status == PlaybackStatus::Paused => 2,
        _ => 0,
    };
    let rate = playback
        .PlaybackRate()
        .ok()
        .and_then(|value| value.Value().ok())
        .filter(|value| value.is_finite() && *value > 0.)
        .unwrap_or(1.);
    let Ok(timeline) = session.GetTimelineProperties() else {
        return Ok(());
    };
    let start = timeline.StartTime().map(|value| value.ticks()).unwrap_or(0);
    let end = timeline.EndTime().map(|value| value.ticks()).unwrap_or(0);
    let position = timeline.Position().map(|value| value.ticks()).unwrap_or(0);
    let minimum = timeline
        .MinSeekTime()
        .map(|value| value.ticks())
        .unwrap_or(0);
    let maximum = timeline
        .MaxSeekTime()
        .map(|value| value.ticks())
        .unwrap_or(end);
    if maximum < minimum {
        return Ok(());
    }
    let duration = (end - start).max(0) as f64 / TICKS_PER_SECOND;
    let mut current = (position - start).max(0) as f64 / TICKS_PER_SECOND;
    if state == 1
        && let Ok(updated) = timeline.LastUpdatedTime()
    {
        let elapsed = Local::now()
            .timestamp_millis()
            .saturating_sub(updated.unix_millis())
            .clamp(0, 86_400_000);
        current += elapsed as f64 / 1000. * rate;
    }
    let target = seek_target(duration, current, value, relative);
    let requested = start.saturating_add((target * TICKS_PER_SECOND).round() as i64);
    let ticks = requested.clamp(minimum, maximum);
    let _ = session.TryChangePlaybackPositionAsync(ticks)?.join()?;
    Ok(())
}

fn set_shuffle(session: &GlobalSystemMediaTransportControlsSession, mode: i32) -> Result<()> {
    let current = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.IsShuffleActive().ok())
        .and_then(|value| value.Value().ok())
        .unwrap_or(false);
    let next = match mode {
        0 => false,
        1 => true,
        _ => !current,
    };
    let _ = session.TryChangeShuffleActiveAsync(next)?.join()?;
    Ok(())
}

fn seek_target(duration: f64, current: f64, value: f64, relative: bool) -> f64 {
    if relative {
        current + value * duration / 100.
    } else {
        value * duration / 100.
    }
}

fn set_repeat(session: &GlobalSystemMediaTransportControlsSession, mode: i32) -> Result<()> {
    let current = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.AutoRepeatMode().ok())
        .and_then(|value| value.Value().ok())
        .unwrap_or(MediaPlaybackAutoRepeatMode::None);
    let next = match mode {
        0 => MediaPlaybackAutoRepeatMode::None,
        1 => MediaPlaybackAutoRepeatMode::List,
        _ if current == MediaPlaybackAutoRepeatMode::None => MediaPlaybackAutoRepeatMode::List,
        _ => MediaPlaybackAutoRepeatMode::None,
    };
    let _ = session.TryChangeAutoRepeatModeAsync(next)?.join()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_names_accept_windows_aliases_and_parent_measures() {
        assert_eq!(Player::parse(None), Player::Windows);
        assert_eq!(Player::parse(Some("Windows")), Player::Windows);
        assert_eq!(Player::parse(Some("spotify")), Player::Windows);
        assert_eq!(
            Player::parse(Some("[MeasurePlayer]")),
            Player::Parent("MeasurePlayer".into())
        );
        assert_eq!(
            Player::parse(Some("Winamp")),
            Player::Unsupported("Winamp".into())
        );
    }

    #[test]
    fn player_types_and_commands_are_case_insensitive() -> Result<()> {
        assert_eq!(PlayerType::parse("title")?, PlayerType::Title);
        assert_eq!(PlayerType::parse("PROGRESS")?, PlayerType::Progress);
        assert_eq!(Command::parse("toggleplay")?, Command::TogglePlay);
        assert_eq!(Command::parse("NextTrack")?, Command::Next);
        assert_eq!(
            Command::parse("SetPosition +5")?,
            Command::SetPosition("+5".into())
        );
        assert_eq!(Command::parse("SetShuffle -1")?, Command::SetShuffle(-1));
        assert_eq!(Command::parse("SetRepeat 1")?, Command::SetRepeat(1));
        assert!(Command::parse("SetShuffle 2").is_err());
        assert!(Command::parse("SetPosition").is_err());
        Ok(())
    }

    #[test]
    fn duration_strings_respect_disable_leading_zero() {
        assert_eq!(format_time(0, false), "00:00");
        assert_eq!(format_time(0, true), "0:00");
        assert_eq!(format_time(65, false), "01:05");
        assert_eq!(format_time(65, true), "1:05");
        assert_eq!(format_time(3600, false), "01:00:00");
        assert_eq!(format_time(3600, true), "1:00:00");
        assert_eq!(format_time(3665, false), "01:01:05");
    }

    #[test]
    fn track_changes_fire_once_per_new_track() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Windows".into()),
            ("playertype".into(), "Title".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts)?;
        assert!(!nowplaying.take_track_changed());
        nowplaying.observe_track("first");
        assert!(nowplaying.take_track_changed());
        assert!(!nowplaying.take_track_changed());
        nowplaying.observe_track("first");
        assert!(!nowplaying.take_track_changed());
        nowplaying.observe_track("second");
        assert!(nowplaying.take_track_changed());
        Ok(())
    }

    #[test]
    fn parent_player_reference_is_not_expanded_as_a_value() -> Result<()> {
        let ini = crate::ini::Ini::parse(
            b"[Parent]\nMeasure=NowPlaying\nPlayerName=Windows\nPlayerType=Title\n\
              [Child]\nMeasure=NowPlaying\nPlayerName=[Parent]\nPlayerType=Artist\n",
        )?;
        let values = crate::measure::Readings::new();
        let section = crate::section::Section::new(&ini, "Child", &values)?;
        assert_eq!(
            section.options.get("playername").map(String::as_str),
            Some("[Parent]")
        );
        Ok(())
    }

    #[test]
    fn cover_extension_detection_handles_common_images() {
        assert_eq!(image_extension(b"\x89PNG\r\n\x1a\nrest"), "png");
        assert_eq!(image_extension(b"\xff\xd8\xffrest"), "jpg");
        assert_eq!(image_extension(b"GIF89a"), "gif");
        assert_eq!(image_extension(b"BMrest"), "bmp");
        assert_eq!(image_extension(b"RIFF1234WEBP"), "webp");
        assert_eq!(image_extension(b"II*\0rest"), "tif");
        assert_eq!(image_extension(b"\0\0\x01\0rest"), "ico");
        assert_eq!(image_extension(b"unknown"), "png");
    }

    #[test]
    fn seek_position_uses_percent_of_duration_for_absolute_and_relative_values() {
        assert_eq!(seek_target(30., 5., 50., false), 15.);
        assert_eq!(seek_target(30., 15., 10., true), 18.);
        assert_eq!(seek_target(30., 15., -10., true), 12.);
    }
}
