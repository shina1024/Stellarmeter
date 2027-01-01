use crate::{com::Com, formula::number, ini::Options};
use anyhow::{Result, bail, ensure};
use chrono::{DateTime, Local};
use lofty::{file::TaggedFileExt, prelude::Accessor};
use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::{Duration, Instant},
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::{
    Foundation::{AsyncStatus, DateTime as WindowsDateTime, IAsyncOperation},
    Media::{
        Control::{
            GlobalSystemMediaTransportControlsSession,
            GlobalSystemMediaTransportControlsSessionManager,
            GlobalSystemMediaTransportControlsSessionPlaybackControls,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        },
        MediaPlaybackAutoRepeatMode,
    },
    Storage::Streams::DataReader,
    Win32::{
        Foundation::{
            CloseHandle, E_ABORT, E_UNEXPECTED, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
            RPC_E_TIMEOUT, VARIANT_FALSE, VARIANT_TRUE, WPARAM,
        },
        Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
        Media::MediaPlayer::{
            IWMPControls, IWMPMedia, IWMPPlayer4, IWMPSettings, WMPPlayState, WindowsMediaPlayer,
            wmppsPaused, wmppsPlaying,
        },
        System::{
            Com::{
                CLSCTX_ALL, CLSCTX_LOCAL_SERVER, CoCreateInstance, DISPATCH_FLAGS, DISPATCH_METHOD,
                DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS, EXCEPINFO, IDispatch,
            },
            Diagnostics::Debug::ReadProcessMemory,
            LibraryLoader::GetModuleHandleW,
            Memory::{
                FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
                UnmapViewOfFile,
            },
            ProcessStatus::GetModuleFileNameExW,
            Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
            Variant::{
                VARIANT, VT_BOOL, VT_BSTR, VT_DISPATCH, VT_I2, VT_I4, VT_R4, VT_R8, VT_UI4,
                VariantClear,
            },
        },
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, SendInput, VK_MEDIA_NEXT_TRACK,
                VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
            },
            Shell::ShellExecuteW,
            WindowsAndMessaging::{
                ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, FindWindowW,
                GetMessageExtraInfo, GetWindowThreadProcessId, IsWindow, MSGFLT_ALLOW,
                PostMessageW, RegisterClassW, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_COPYDATA, WM_USER,
                WNDCLASSW, WS_DISABLED,
            },
        },
    },
    core::{BSTR, GUID, PCWSTR},
};

const TICKS_PER_SECOND: f64 = 10_000_000.0;
const MAX_COVER_BYTES: u64 = 16 * 1024 * 1024;
const SNAPSHOT_TTL: Duration = Duration::from_millis(100);
const SMTC_AWAIT_TIMEOUT: Duration = Duration::from_secs(5);
const WM_WA_IPC: u32 = 0x0400;
const IPC_ISPLAYING: usize = 104;
const IPC_GETOUTPUTTIME: usize = 105;
const IPC_JUMPTOTIME: usize = 106;
const IPC_SETVOLUME: usize = 122;
const IPC_GETLISTPOS: usize = 125;
const IPC_GETPLAYLISTFILE: usize = 211;
const IPC_GETPLAYLISTTITLE: usize = 212;
const IPC_GET_SHUFFLE: usize = 250;
const IPC_GET_REPEAT: usize = 251;
const IPC_SET_SHUFFLE: usize = 252;
const IPC_SET_REPEAT: usize = 253;
const IPC_SETRATING: usize = 639;
const IPC_GETRATING: usize = 640;
const IPC_GET_PLAYING_FILENAME: usize = 3031;
const IPC_GET_PLAYING_TITLE: usize = 3034;
const WINAMP_REWIND: usize = 40044;
const WINAMP_PLAY: usize = 40045;
const WINAMP_PAUSE: usize = 40046;
const WINAMP_STOP: usize = 40047;
const WINAMP_FASTFWD: usize = 40048;
const WM_AIMP_COMMAND: u32 = 0x0475;
const WM_AIMP_STATUS_GET: usize = 1;
const WM_AIMP_STATUS_SET: usize = 2;
const WM_AIMP_CALLFUNC: usize = 3;
const AIMP_STS_VOLUME: usize = 1;
const AIMP_STS_PLAYER: usize = 4;
const AIMP_STS_REPEAT: usize = 29;
const AIMP_STS_POS: usize = 31;
const AIMP_STS_SHUFFLE: usize = 41;
const AIMP_PLAY: usize = 15;
const AIMP_PAUSE: usize = 16;
const AIMP_STOP: usize = 17;
const AIMP_NEXT: usize = 18;
const AIMP_PREV: usize = 19;
const AIMP_REMOTE_FILE_SIZE: usize = 2048;
const AIMP_STRING_OFFSET: usize = 88;
const CAD_PLAY: usize = 100;
const CAD_PLAYPAUSE: usize = 101;
const CAD_PAUSE: usize = 102;
const CAD_STOP: usize = 103;
const CAD_NEXT: usize = 104;
const CAD_PREVIOUS: usize = 105;
const CAD_SET_VOLUME: usize = 108;
const CAD_GET_VOLUME: usize = 109;
const CAD_GET_CURRENT_TRACK: usize = 110;
const CAD_SET_POSITION: usize = 114;
const CAD_SET_CALLBACK_HWND: usize = 120;
const CAD_GET_POSITION: usize = 122;
const CAD_TRACK_CHANGED_NOTIFICATION: usize = 123;
const CAD_SHOW_WINDOW: usize = 124;
const CAD_GET_STATE: usize = 125;
const CAD_STATE_CHANGED_NOTIFICATION: usize = 126;
const CAD_SET_REPEAT: usize = 128;
const CAD_SHUTDOWN_NOTIFICATION: usize = 129;
const CAD_GET_REPEAT: usize = 130;
const CAD_CLOSE: usize = 131;
const CAD_GET_SHUFFLE: usize = 140;
const CAD_SET_SHUFFLE: usize = 141;
const CAD_SET_RATING: usize = 639;
const CAD_REGISTER_NOTIFICATION: usize = 700;
const CAD_CURRENT_TRACK_NOTIFICATION: usize = 701;
const CAD_NEW_COVER_NOTIFICATION: usize = 800;
const WLM_COPYDATA_ID: usize = 1351;
const CLSID_ITUNES_APP: GUID = GUID::from_u128(0xdc0c2640_1415_4644_875c_6f4d769839ba);
const DISPID_PROPERTYPUT: i32 = -3;
const LYRICS_URL: &str = "https://www.letras.mus.br/winamp.php?musica=";
const LYRICS_LIMIT: u64 = 2 * 1024 * 1024;

static NOTIFICATION_REVISION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static CAD_STATE: OnceLock<Mutex<CadState>> = OnceLock::new();
static WLM_STATE: OnceLock<Mutex<WlmState>> = OnceLock::new();
#[derive(Default)]
pub(crate) struct MediaService {
    pub(super) workers: worker::Workers,
    lyrics: std::sync::Arc<Mutex<HashMap<String, LyricsEntry>>>,
}

thread_local! {
    static SNAPSHOT: RefCell<Option<(Instant, Snapshot)>> = const {RefCell::new(None)};
    static PLAYER_SNAPSHOTS: RefCell<HashMap<PlayerKind, CachedSnapshot>> = RefCell::default();
    static WMP_PLAYER: RefCell<Option<IWMPPlayer4>> = const { RefCell::new(None) };
    static ITUNES_APP: RefCell<Option<IDispatch>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayerType {
    None,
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
    fn parse(raw: &str, source: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" => Self::None,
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
            other => {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!("PlayerType={other} is not valid"),
                );
                Self::None
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PlayerKind {
    Windows,
    Winamp,
    MediaMonkey,
    Aimp,
    Cad,
    Foobar2000,
    Itunes,
    Wmp,
    Wlm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Player {
    Windows,
    Winamp,
    MediaMonkey,
    Aimp,
    Cad,
    Foobar2000,
    Itunes,
    Wmp,
    Wlm,
    Parent(String),
}

impl Player {
    fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
            return Self::Wlm;
        };
        if let Some(name) = raw
            .strip_prefix('[')
            .and_then(|value| value.strip_suffix(']'))
        {
            return Self::Parent(name.trim().to_owned());
        }
        match raw.to_ascii_lowercase().as_str() {
            "windows" | "spotify" => Self::Windows,
            "winamp" => Self::Winamp,
            "mediamonkey" => Self::MediaMonkey,
            "aimp" => Self::Aimp,
            "cad" => Self::Cad,
            "foobar2000" => Self::Foobar2000,
            "itunes" => Self::Itunes,
            "wmp" => Self::Wmp,
            "wlm" => Self::Wlm,
            _ => {
                eprintln!("NowPlaying: Invalid PlayerName={raw}");
                Self::Wlm
            }
        }
    }

    fn direct_kind(&self) -> Option<PlayerKind> {
        match self {
            Self::Windows => Some(PlayerKind::Windows),
            Self::Winamp => Some(PlayerKind::Winamp),
            Self::MediaMonkey => Some(PlayerKind::MediaMonkey),
            Self::Aimp => Some(PlayerKind::Aimp),
            Self::Cad => Some(PlayerKind::Cad),
            Self::Foobar2000 => Some(PlayerKind::Foobar2000),
            Self::Itunes => Some(PlayerKind::Itunes),
            Self::Wmp => Some(PlayerKind::Wmp),
            Self::Wlm => Some(PlayerKind::Wlm),
            Self::Parent(_) => None,
        }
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
    OpenPlayer,
    SetPosition { value: f64, relative: bool },
    SetRating(i32),
    SetVolume { value: i32, relative: bool },
    SetShuffle(i32),
    SetRepeat(i32),
    ClosePlayer,
    TogglePlayer,
}

impl Command {
    fn parse_measure(raw: &str) -> Option<Self> {
        if raw.eq_ignore_ascii_case("Pause") {
            return Some(Self::Pause);
        }
        if raw.eq_ignore_ascii_case("Play") {
            return Some(Self::Play);
        }
        if raw.eq_ignore_ascii_case("PlayPause") {
            return Some(Self::TogglePlay);
        }
        if raw.eq_ignore_ascii_case("Next") {
            return Some(Self::Next);
        }
        if raw.eq_ignore_ascii_case("Previous") {
            return Some(Self::Previous);
        }
        if raw.eq_ignore_ascii_case("Stop") {
            return Some(Self::Stop);
        }
        if raw.eq_ignore_ascii_case("OpenPlayer") {
            return Some(Self::OpenPlayer);
        }
        if raw.eq_ignore_ascii_case("ClosePlayer") {
            return Some(Self::ClosePlayer);
        }
        if raw.eq_ignore_ascii_case("TogglePlayer") {
            return Some(Self::TogglePlayer);
        }
        let (_, argument) = raw.split_once(' ')?;
        if has_ascii_prefix(raw, "SetPosition") {
            return Some(Self::SetPosition {
                value: super::string::prefix(argument),
                relative: argument.starts_with(['+', '-']),
            });
        }
        if has_ascii_prefix(raw, "SetRating") {
            return Some(Self::SetRating(super::string::read_int_prefix(argument)));
        }
        if has_ascii_prefix(raw, "SetVolume") {
            return Some(Self::SetVolume {
                value: super::string::read_int_prefix(argument),
                relative: argument.starts_with(['+', '-']),
            });
        }
        // Upstream compares only the first 9 characters of "SetShuffle".
        if has_ascii_prefix(raw, "SetShuffl") {
            return Some(Self::SetShuffle(super::string::read_int_prefix(argument)));
        }
        if has_ascii_prefix(raw, "SetRepeat") {
            return Some(Self::SetRepeat(super::string::read_int_prefix(argument)));
        }
        None
    }

    fn parse_bang(raw: &str) -> Option<Self> {
        let (verb, argument) = raw.split_once(' ').unwrap_or((raw, ""));
        if argument.is_empty() {
            return match verb.to_ascii_lowercase().as_str() {
                "play" => Some(Self::Play),
                "pause" => Some(Self::Pause),
                "toggleplay" => Some(Self::TogglePlay),
                "stop" => Some(Self::Stop),
                "next" => Some(Self::Next),
                "previous" => Some(Self::Previous),
                "openplayer" => Some(Self::OpenPlayer),
                "closeplayer" => Some(Self::ClosePlayer),
                "toggleplayer" => Some(Self::TogglePlayer),
                _ => None,
            };
        }
        match verb.to_ascii_lowercase().as_str() {
            "setposition" => {
                let (value, relative) = parse_bang_number(argument, true)?;
                Some(Self::SetPosition { value, relative })
            }
            "setrating" => Some(Self::SetRating(parse_bang_integer(argument, false)?.0)),
            "setvolume" => {
                let (value, relative) = parse_bang_integer(argument, true)?;
                Some(Self::SetVolume { value, relative })
            }
            "setshuffle" => Some(Self::SetShuffle(parse_bang_integer(argument, false)?.0)),
            "setrepeat" => Some(Self::SetRepeat(parse_bang_integer(argument, false)?.0)),
            _ => None,
        }
    }
}

fn has_ascii_prefix(value: &str, prefix: &str) -> bool {
    value
        .as_bytes()
        .get(..prefix.len())
        .is_some_and(|bytes| bytes.eq_ignore_ascii_case(prefix.as_bytes()))
}

fn parse_bang_number(raw: &str, allow_relative: bool) -> Option<(f64, bool)> {
    let raw = raw.trim_start_matches([' ', '\t', '\r', '\n']);
    let negative = raw.starts_with('-');
    let signed = negative || raw.starts_with('+');
    let rest = if signed { &raw[1..] } else { raw };
    if rest.starts_with(['+', '-']) {
        return None;
    }
    let rest = rest.trim_matches([' ', '\t', '\r', '\n']);
    if rest.is_empty() {
        return None;
    }
    let value = if rest.starts_with('(') {
        number(rest).ok()?
    } else {
        super::string::whole_number(rest)?
    };
    if !value.is_finite() {
        return None;
    }
    Some((
        if negative { -value } else { value },
        allow_relative && signed,
    ))
}

fn parse_bang_integer(raw: &str, allow_relative: bool) -> Option<(i32, bool)> {
    let (value, relative) = parse_bang_number(raw, allow_relative)?;
    let value = value.trunc();
    if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&value) {
        return None;
    }
    Some((value as i32, relative))
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Snapshot {
    active: bool,
    state: i64,
    title: String,
    artist: String,
    album: String,
    genre: String,
    number: i64,
    year: i64,
    file: String,
    duration: f64,
    position: f64,
    progress: f64,
    rating: i64,
    volume: i64,
    repeat: bool,
    shuffle: bool,
    cover: String,
    track_key: String,
}

mod worker;
pub(crate) use worker::{MediaJob, MediaResult};

pub struct NowPlaying {
    pub(super) service: std::rc::Rc<MediaService>,
    name: String,
    player: Player,
    parent_kind: Option<PlayerKind>,
    kind: PlayerType,
    disable_leading_zero: bool,
    player_path: Option<PathBuf>,
    last_track: Option<String>,
    track_changed: bool,
    pub(super) due: bool,
    pub(super) job: Option<std::sync::Arc<MediaJob>>,
    pub(super) background: bool,
}

#[derive(Default)]
struct Backend {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    cover: Option<(String, String)>,
    cover_attempt: Option<Instant>,
}

impl NowPlaying {
    pub fn parse(opts: &Options, name: &str) -> Result<Self> {
        let player = Player::parse(opts.get("playername").map(String::as_str));
        let kind = PlayerType::parse(opts.get("playertype").map_or("", String::as_str), name);
        let disable_leading_zero = crate::section::enabled(opts, "disableleadingzero");
        let player_path = opts
            .get("playerpath")
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from);
        Ok(Self {
            name: name.to_owned(),
            player,
            parent_kind: None,
            kind,
            disable_leading_zero,
            player_path,
            last_track: None,
            track_changed: false,
            due: false,
            job: None,
            background: false,
            service: Default::default(),
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.player == previous.player {
            self.last_track = previous.last_track.take();
            self.track_changed = previous.track_changed;
            if self.kind == previous.kind {
                self.job = previous.job.take();
                self.due = previous.due;
            }
            self.parent_kind = previous.parent_kind;
        }
        previous.track_changed = false;
    }

    pub fn direct_kind(&self) -> Option<PlayerKind> {
        self.player.direct_kind()
    }

    pub fn resolve_parent(&mut self, parents: &HashMap<String, PlayerKind>) {
        if let Player::Parent(name) = &self.player {
            self.parent_kind = parents.get(&name.to_ascii_lowercase()).copied();
        } else {
            self.parent_kind = self.player.direct_kind();
        }
    }

    pub(crate) fn effective_kind(&self) -> Option<PlayerKind> {
        self.player.direct_kind().or(self.parent_kind)
    }

    pub fn read(
        &mut self,
        now: DateTime<Local>,
        allow_web: bool,
        text: &mut Option<String>,
    ) -> Result<(f64, f64)> {
        let _com = Com::enter().ok();
        let Some(player) = self.effective_kind() else {
            *text = None;
            return Ok((0., 1.));
        };
        let snapshot = match player {
            PlayerKind::Windows => snapshot(now),
            _ => player_snapshot(player),
        };
        self.read_snapshot(snapshot, allow_web, text)
    }

    pub(super) fn needs_cover(&self) -> bool {
        self.kind == PlayerType::Cover
    }

    pub(super) fn read_snapshot(
        &mut self,
        snapshot: Snapshot,
        allow_web: bool,
        text: &mut Option<String>,
    ) -> Result<(f64, f64)> {
        if !snapshot.active {
            self.last_track = None;
            return Ok(self.inactive(text));
        }
        if snapshot.track_key.is_empty() {
            self.last_track = None;
        } else if !matches!(self.player, Player::Parent(_)) {
            self.observe_track(&snapshot.track_key);
        }
        match self.kind {
            PlayerType::None => Ok((0., 1.)),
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
            PlayerType::Year => Ok((snapshot.year as f64, 1.)),
            PlayerType::Genre => {
                *text = Some(snapshot.genre);
                Ok((0., 1.))
            }
            PlayerType::Cover => {
                *text = Some(snapshot.cover);
                Ok((0., 1.))
            }
            PlayerType::File => {
                *text = Some(snapshot.file);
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
                *text = Some(self.lyrics(&snapshot, allow_web));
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
            PlayerType::Rating => Ok((snapshot.rating as f64, 5.)),
            PlayerType::Repeat => Ok((u8::from(snapshot.repeat) as f64, 1.)),
            PlayerType::Shuffle => Ok((u8::from(snapshot.shuffle) as f64, 1.)),
            PlayerType::State => Ok((snapshot.state as f64, 1.)),
            PlayerType::Status => Ok((1., 1.)),
            PlayerType::Volume => Ok((snapshot.volume as f64, 100.)),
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

    pub fn command(&mut self, raw: &str, allow_launch: bool) -> Result<()> {
        let Some(command) = Command::parse_measure(raw) else {
            crate::debug::push_log("Warning", self.name.clone(), "Invalid !CommandMeasure");
            return Ok(());
        };
        self.execute_command(command, allow_launch)
    }

    pub fn bang_command(&mut self, raw: &str, allow_launch: bool) -> Result<()> {
        let Some(command) = Command::parse_bang(raw) else {
            crate::debug::push_log("Error", self.name.clone(), "Invalid numeric bang argument");
            return Ok(());
        };
        self.execute_command(command, allow_launch)
    }

    fn execute_command(&mut self, command: Command, allow_launch: bool) -> Result<()> {
        let Some(player) = self.effective_kind() else {
            return Ok(());
        };
        if self.background {
            return worker::control(
                &self.service.workers,
                player,
                command,
                self.player_path.clone(),
                allow_launch,
            );
        }
        Backend::default().execute(player, command, self.player_path.as_deref(), allow_launch)
    }
}

impl Backend {
    fn execute(
        &mut self,
        player: PlayerKind,
        command: Command,
        path: Option<&Path>,
        allow_launch: bool,
    ) -> Result<()> {
        if matches!(&command, Command::SetPosition { value, .. } if !value.is_finite()) {
            return Ok(());
        }
        if matches!(&command, Command::OpenPlayer | Command::TogglePlayer) {
            if player == PlayerKind::Windows {
                eprintln!(
                    "NowPlaying: OpenPlayer and TogglePlayer have no effect with PlayerName=Windows or Spotify"
                );
                return Ok(());
            }
            if matches!(&command, Command::OpenPlayer) {
                Self::open_player(player, path, allow_launch)?;
            } else if player_is_open(player) {
                dispatch_player_command(player, Command::ClosePlayer, allow_launch)?;
            } else {
                Self::open_player(player, path, allow_launch)?;
            }
            return Ok(());
        }
        match player {
            PlayerKind::Windows => self.smtc_command(command)?,
            PlayerKind::Winamp | PlayerKind::MediaMonkey => {
                winamp_command(player, command, allow_launch)?
            }
            PlayerKind::Aimp => aimp_command(command)?,
            PlayerKind::Cad | PlayerKind::Foobar2000 => cad_command(command)?,
            PlayerKind::Itunes => itunes_command(command)?,
            PlayerKind::Wmp => wmp_command(command)?,
            PlayerKind::Wlm => wlm_command(command),
        }
        Ok(())
    }

    fn open_player(player: PlayerKind, path: Option<&Path>, allow_launch: bool) -> Result<()> {
        if !allow_launch {
            eprintln!("NowPlaying: OpenPlayer requires --allow-launch");
            return Ok(());
        }
        if let Some(path) = path {
            ensure!(
                crate::config::local_path(path),
                "PlayerPath must be a local file"
            );
            std::process::Command::new(path).spawn()?;
            return Ok(());
        }
        match player {
            PlayerKind::Winamp => spawn_executable("winamp.exe")?,
            PlayerKind::MediaMonkey => {
                let Some(command) = media_monkey_command() else {
                    eprintln!("NowPlaying: MediaMonkey PlayerPath is not set");
                    return Ok(());
                };
                return launch_command_line(&command);
            }
            PlayerKind::Aimp => {
                let Some(path) = aimp_install_path() else {
                    eprintln!("NowPlaying: AIMP PlayerPath is not set");
                    return Ok(());
                };
                std::process::Command::new(path).spawn()?;
            }
            PlayerKind::Cad | PlayerKind::Foobar2000 => {
                let Some(path) = cad_player_path() else {
                    eprintln!("NowPlaying: CAD PlayerPath is not set");
                    return Ok(());
                };
                std::process::Command::new(path).spawn()?;
                cad_mark_open();
            }
            PlayerKind::Itunes => spawn_executable("iTunes.exe")?,
            PlayerKind::Wmp => spawn_executable("wmplayer.exe")?,
            PlayerKind::Windows | PlayerKind::Wlm => {
                eprintln!("NowPlaying: PlayerPath is not set");
            }
        }
        Ok(())
    }

    fn smtc_command(&mut self, command: Command) -> Result<()> {
        let _com = Com::enter().ok();
        let Some(session) = self.session() else {
            return Ok(());
        };
        if !smtc_initialized(&session) {
            return Ok(());
        }
        match command {
            Command::Play => {
                if smtc_can(&session, |controls| controls.IsPlayEnabled()) {
                    let _ = smtc_await(session.TryPlayAsync()?)?;
                }
            }
            Command::Pause => {
                if smtc_can(&session, |controls| controls.IsPauseEnabled()) {
                    let _ = smtc_await(session.TryPauseAsync()?)?;
                }
            }
            Command::TogglePlay => {
                let playing = session
                    .GetPlaybackInfo()
                    .ok()
                    .and_then(|playback| playback.PlaybackStatus().ok())
                    == Some(PlaybackStatus::Playing);
                if playing {
                    if smtc_can(&session, |controls| controls.IsPauseEnabled()) {
                        let _ = smtc_await(session.TryPauseAsync()?)?;
                    }
                } else if smtc_can(&session, |controls| controls.IsPlayEnabled()) {
                    let _ = smtc_await(session.TryPlayAsync()?)?;
                }
            }
            Command::Stop => {
                if smtc_can(&session, |controls| controls.IsStopEnabled()) {
                    let _ = smtc_await(session.TryStopAsync()?)?;
                }
            }
            Command::Next => {
                if smtc_can(&session, |controls| controls.IsNextEnabled()) {
                    let _ = smtc_await(session.TrySkipNextAsync()?)?;
                }
            }
            Command::Previous => {
                if smtc_can(&session, |controls| controls.IsPreviousEnabled()) {
                    let _ = smtc_await(session.TrySkipPreviousAsync()?)?;
                }
            }
            Command::OpenPlayer => {}
            Command::SetPosition { value, relative } => set_position(&session, value, relative)?,
            Command::SetShuffle(mode) => set_shuffle(&session, mode)?,
            Command::SetRepeat(mode) => set_repeat(&session, mode)?,
            Command::SetRating(rating) => {
                if (0..=5).contains(&rating) {
                    eprintln!("NowPlaying: SetRating is not supported for Windows media sessions");
                }
            }
            Command::SetVolume { .. } => {
                eprintln!("NowPlaying: SetVolume is not supported for Windows media sessions")
            }
            Command::ClosePlayer => {
                eprintln!("NowPlaying: ClosePlayer is not supported for Windows media sessions")
            }
            Command::TogglePlayer => {
                eprintln!("NowPlaying: TogglePlayer is not supported for Windows media sessions")
            }
        }
        invalidate_snapshot();
        Ok(())
    }
}

impl NowPlaying {
    fn inactive(&self, text: &mut Option<String>) -> (f64, f64) {
        match self.kind {
            PlayerType::None => (0., 1.),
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
}

impl Backend {
    fn cover_path(&mut self, snapshot: &Snapshot, player: PlayerKind) -> Result<String> {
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
        if !snapshot.cover.is_empty() && Path::new(&snapshot.cover).is_file() {
            return Ok(snapshot.cover.clone());
        }
        let path = match player {
            PlayerKind::Windows => fetch_cover(&snapshot.track_key).unwrap_or_default(),
            PlayerKind::Itunes => fetch_itunes_cover(&snapshot.track_key)
                .or_else(|| {
                    (!snapshot.file.is_empty())
                        .then(|| fetch_tag_cover(&snapshot.file, &snapshot.album))
                        .flatten()
                })
                .unwrap_or_default(),
            PlayerKind::Winamp
            | PlayerKind::MediaMonkey
            | PlayerKind::Aimp
            | PlayerKind::Cad
            | PlayerKind::Foobar2000
            | PlayerKind::Wmp => {
                let file = if snapshot.file.is_empty() {
                    &snapshot.track_key
                } else {
                    &snapshot.file
                };
                fetch_tag_cover(file, &snapshot.album).unwrap_or_default()
            }
            PlayerKind::Wlm => String::new(),
        };
        self.cover = Some((snapshot.track_key.clone(), path.clone()));
        Ok(path)
    }
}

impl NowPlaying {
    fn lyrics(&self, snapshot: &Snapshot, allow_web: bool) -> String {
        if !allow_web || snapshot.track_key.is_empty() {
            return String::new();
        }
        lyrics_for(
            &self.service,
            &snapshot.track_key,
            &snapshot.title,
            &snapshot.artist,
        )
    }
}

impl Backend {
    fn session(&mut self) -> Option<GlobalSystemMediaTransportControlsSession> {
        let manager = if let Some(manager) = &self.manager {
            manager.clone()
        } else {
            let manager =
                smtc_await(GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?)
                    .ok()?;
            self.manager = Some(manager.clone());
            manager
        };
        manager.GetCurrentSession().ok()
    }
}

struct ProcessMemory(HANDLE);

impl ProcessMemory {
    fn read(&self, address: usize, buffer: *mut u8, len: usize) -> bool {
        if address == 0 || buffer.is_null() || len == 0 {
            return false;
        }
        let mut read = 0usize;
        // SAFETY: the caller provides a writable buffer and the process handle is owned by `self`.
        unsafe {
            ReadProcessMemory(
                self.0,
                address as *const c_void,
                buffer.cast(),
                len,
                Some(&mut read),
            )
            .is_ok()
                && read > 0
        }
    }
}

impl Drop for ProcessMemory {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: `self.0` is an open handle owned by this guard.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

#[derive(Default)]
struct AudioTags {
    title: String,
    artist: String,
    album: String,
    genre: String,
    number: i64,
    year: i64,
}

struct CachedSnapshot {
    at: Option<Instant>,
    revision: u64,
    value: Snapshot,
}

fn notification_revision(kind: PlayerKind) -> Option<u64> {
    matches!(
        kind,
        PlayerKind::Cad | PlayerKind::Foobar2000 | PlayerKind::Wlm
    )
    .then(|| NOTIFICATION_REVISION.load(std::sync::atomic::Ordering::Acquire))
}

fn player_snapshot(kind: PlayerKind) -> Snapshot {
    let revision = notification_revision(kind).unwrap_or_default();
    let previous = PLAYER_SNAPSHOTS.with_borrow(|cache| {
        cache.get(&kind).map(|item| {
            let fresh =
                item.revision == revision && item.at.is_some_and(|at| at.elapsed() < SNAPSHOT_TTL);
            (fresh, item.value.clone())
        })
    });
    if let Some((true, value)) = previous {
        return value;
    }
    let previous = previous.map(|(_, value)| value);
    let next = match kind {
        PlayerKind::Windows => Snapshot::default(),
        PlayerKind::Winamp | PlayerKind::MediaMonkey => {
            fetch_winamp_snapshot(kind, previous.as_ref())
        }
        PlayerKind::Aimp => fetch_aimp_snapshot(previous.as_ref()),
        PlayerKind::Cad | PlayerKind::Foobar2000 => cad_snapshot(),
        PlayerKind::Itunes => itunes_snapshot(),
        PlayerKind::Wmp => wmp_snapshot(),
        PlayerKind::Wlm => wlm_snapshot(),
    };
    PLAYER_SNAPSHOTS.with_borrow_mut(|cache| {
        cache.insert(
            kind,
            CachedSnapshot {
                at: Some(Instant::now()),
                revision,
                value: next.clone(),
            },
        );
    });
    next
}

fn invalidate_player_snapshot(kind: PlayerKind) {
    if notification_revision(kind).is_some() {
        NOTIFICATION_REVISION.fetch_add(1, std::sync::atomic::Ordering::Release);
    } else {
        PLAYER_SNAPSHOTS.with_borrow_mut(|cache| {
            if let Some(item) = cache.get_mut(&kind) {
                item.at = None;
            }
        });
    }
}

fn fetch_winamp_snapshot(kind: PlayerKind, previous: Option<&Snapshot>) -> Snapshot {
    let Some(hwnd) = find_winamp_window(kind) else {
        return Snapshot::default();
    };
    if !is_window(hwnd) {
        return Snapshot::default();
    }
    let Some(process) = open_process(hwnd) else {
        return Snapshot::default();
    };
    let playing = send_ipc(hwnd, 0, IPC_ISPLAYING);
    if playing == 0 {
        if !is_window(hwnd) {
            return Snapshot::default();
        }
        let mut snapshot = Snapshot {
            active: true,
            ..Snapshot::default()
        };
        if let Some(previous) = previous {
            snapshot.volume = previous.volume;
            snapshot.shuffle = previous.shuffle;
            snapshot.repeat = previous.repeat;
        }
        return snapshot;
    }
    let state = if playing == 1 { 1 } else { 2 };
    let position_ms = send_ipc(hwnd, 0, IPC_GETOUTPUTTIME);
    let position = if position_ms == -1 {
        0
    } else {
        position_ms as u32 / 1000
    };
    let volume = winamp_volume(hwnd);
    let unicode_api = send_ipc(hwnd, 0, IPC_GET_PLAYING_FILENAME) != 0;
    let file = read_winamp_string(&process, hwnd, unicode_api, false).unwrap_or_default();
    let stream = file.contains("://");
    let mut snapshot = Snapshot {
        active: true,
        state,
        file: file.clone(),
        position: f64::from(position),
        volume,
        ..Snapshot::default()
    };
    if stream {
        if let Some(previous) = previous {
            snapshot.shuffle = previous.shuffle;
            snapshot.repeat = previous.repeat;
        }
        let title = read_winamp_string(&process, hwnd, unicode_api, true).unwrap_or_default();
        apply_winamp_title(&mut snapshot, &title, true);
    } else {
        let duration = send_ipc(hwnd, 1, IPC_GETOUTPUTTIME);
        snapshot.duration = if duration == -1 {
            0.
        } else {
            f64::from(duration as u32)
        };
        snapshot.rating = i64::from(send_ipc(hwnd, 0, IPC_GETRATING) as u32);
        snapshot.shuffle = send_ipc(hwnd, 0, IPC_GET_SHUFFLE) != 0;
        snapshot.repeat = send_ipc(hwnd, 0, IPC_GET_REPEAT) != 0;
        if let Some(tags) = read_audio_tags(&file) {
            snapshot.title = tags.title;
            snapshot.artist = tags.artist;
            snapshot.album = tags.album;
            snapshot.genre = tags.genre;
            snapshot.number = tags.number;
            snapshot.year = tags.year;
        } else {
            let title = read_winamp_string(&process, hwnd, unicode_api, true).unwrap_or_default();
            apply_winamp_title(&mut snapshot, &title, false);
        }
    }
    snapshot.progress = if snapshot.duration > 0. {
        snapshot.position * 100. / snapshot.duration
    } else {
        0.
    };
    snapshot.track_key = if file.is_empty() {
        snapshot.title.clone()
    } else {
        file
    };
    snapshot
}

fn find_winamp_window(kind: PlayerKind) -> Option<HWND> {
    match kind {
        PlayerKind::Winamp => find_window("Winamp v1.x", None),
        PlayerKind::MediaMonkey => find_window("Winamp v1.x", None)
            .or_else(|| find_window("TFMainWindow", Some("MediaMonkey"))),
        _ => None,
    }
}

fn find_window(class: &str, title: Option<&str>) -> Option<HWND> {
    find_window_optional(Some(class), title)
}

fn find_window_optional(class: Option<&str>, title: Option<&str>) -> Option<HWND> {
    let class = class.map(wide);
    let title = title.map(wide);
    // SAFETY: both strings are NUL-terminated and remain alive for the call.
    unsafe {
        FindWindowW(
            class
                .as_ref()
                .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
            title
                .as_ref()
                .map_or(PCWSTR::null(), |value| PCWSTR(value.as_ptr())),
        )
    }
    .ok()
}

fn is_window(hwnd: HWND) -> bool {
    // SAFETY: `hwnd` is a window handle returned by the window lookup API.
    unsafe { IsWindow(Some(hwnd)).as_bool() }
}

fn send_player_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    use windows::Win32::UI::WindowsAndMessaging::{
        SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, SendMessageTimeoutW,
    };
    let mut result = 0;
    // SAFETY: player messages use integer parameters and the result pointer lives through the call.
    unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            500,
            Some(&mut result),
        );
    }
    result as isize
}

fn send_ipc(hwnd: HWND, wparam: isize, lparam: usize) -> isize {
    send_player_message(hwnd, WM_WA_IPC, wparam as usize, lparam as isize)
}

fn send_command(hwnd: HWND, command: usize) {
    send_player_message(hwnd, WM_COMMAND, command, 0);
}

fn close_winamp_player(kind: PlayerKind) {
    let target = match kind {
        PlayerKind::Winamp => find_winamp_window(kind),
        PlayerKind::MediaMonkey => {
            find_window("TFMainWindow", Some("MediaMonkey")).or_else(|| find_winamp_window(kind))
        }
        _ => None,
    };
    if let Some(hwnd) = target
        && is_window(hwnd)
    {
        send_player_message(hwnd, WM_CLOSE, 0, 0);
    }
    invalidate_player_snapshot(kind);
}

fn open_process(hwnd: HWND) -> Option<ProcessMemory> {
    let mut process_id = 0u32;
    // SAFETY: `process_id` is a valid output pointer for the duration of the call.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process_id));
    }
    if process_id == 0 {
        return None;
    }
    // SAFETY: opening a process for read-only memory access does not transfer ownership.
    let handle = unsafe { OpenProcess(PROCESS_VM_READ, false, process_id) }.ok()?;
    Some(ProcessMemory(handle))
}

fn read_winamp_string(
    process: &ProcessMemory,
    hwnd: HWND,
    unicode_api: bool,
    title: bool,
) -> Option<String> {
    if unicode_api {
        let ipc = if title {
            IPC_GET_PLAYING_TITLE
        } else {
            IPC_GET_PLAYING_FILENAME
        };
        let address = send_ipc(hwnd, 0, ipc);
        if address != 0
            && let Some(value) = read_process_wide(process, address as usize)
        {
            return Some(value);
        }
    }
    let position = send_ipc(hwnd, 0, IPC_GETLISTPOS);
    let ipc = if title {
        IPC_GETPLAYLISTTITLE
    } else {
        IPC_GETPLAYLISTFILE
    };
    let address = send_ipc(hwnd, position, ipc);
    if address == 0 {
        return None;
    }
    read_process_ansi(process, address as usize)
}

fn read_process_wide(process: &ProcessMemory, address: usize) -> Option<String> {
    let mut buffer = [0u16; 260];
    if !process.read(
        address,
        buffer.as_mut_ptr().cast(),
        std::mem::size_of_val(&buffer),
    ) {
        return None;
    }
    let len = buffer
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn read_process_ansi(process: &ProcessMemory, address: usize) -> Option<String> {
    let mut buffer = [0u8; 260];
    if !process.read(address, buffer.as_mut_ptr(), buffer.len()) {
        return None;
    }
    let len = buffer
        .iter()
        .position(|&value| value == 0)
        .unwrap_or(buffer.len());
    if len == 0 {
        return Some(String::new());
    }
    // SAFETY: both calls use valid slices and the second call receives a buffer of the required size.
    let wide_len = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            &buffer[..len],
            None,
        )
    };
    if wide_len <= 0 {
        return Some(String::new());
    }
    let mut wide = vec![0u16; wide_len as usize];
    // SAFETY: `wide` has the exact length returned by the sizing call.
    unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            &buffer[..len],
            Some(&mut wide),
        );
    }
    Some(String::from_utf16_lossy(&wide))
}

fn read_audio_tags(path: &str) -> Option<AudioTags> {
    let tagged = lofty::read_from_path(Path::new(path)).ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    Some(AudioTags {
        title: tag
            .title()
            .map(|value| value.into_owned())
            .unwrap_or_default(),
        artist: tag
            .artist()
            .map(|value| value.into_owned())
            .unwrap_or_default(),
        album: tag
            .album()
            .map(|value| value.into_owned())
            .unwrap_or_default(),
        genre: tag
            .genre()
            .map(|value| value.into_owned())
            .unwrap_or_default(),
        number: tag.track().map(i64::from).unwrap_or(0),
        year: tag.date().map(|value| i64::from(value.year)).unwrap_or(0),
    })
}

fn fetch_tag_cover(file_path: &str, album: &str) -> Option<String> {
    let path = Path::new(file_path);
    if let Ok(tagged) = lofty::read_from_path(path)
        && let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag())
        && let Some(picture) = tag.pictures().first()
    {
        let data = picture.data();
        if !data.is_empty() && data.len() as u64 <= MAX_COVER_BYTES {
            let directory = cover_directory()?;
            std::fs::create_dir_all(&directory).ok()?;
            let target = directory.join(format!(
                "cover-{:016x}.{}",
                fnv1a(file_path.as_bytes()),
                image_extension(data)
            ));
            std::fs::write(&target, data).ok()?;
            return Some(target.to_string_lossy().into_owned());
        }
    }
    if file_path.contains("://") {
        return None;
    }
    let folder = path.parent()?;
    if !album.is_empty() {
        let album = sanitize_album(album);
        if let Some(cover) = find_local_cover(folder, &album) {
            return Some(cover);
        }
    }
    find_local_cover(folder, "cover").or_else(|| find_local_cover(folder, "folder"))
}

fn find_local_cover(folder: &Path, stem: &str) -> Option<String> {
    ["jpg", "jpeg", "png", "webp", "avif", "bmp"]
        .into_iter()
        .find_map(|extension| {
            let path = folder.join(format!("{stem}.{extension}"));
            path.is_file().then(|| path.to_string_lossy().into_owned())
        })
}

fn sanitize_album(album: &str) -> String {
    album
        .chars()
        .map(|value| match value {
            '?' | '*' | '|' => '_',
            '/' | '\\' | ':' => '-',
            '"' => '\'',
            '<' => '(',
            '>' => ')',
            value => value,
        })
        .collect()
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn apply_winamp_title(snapshot: &mut Snapshot, title: &str, stream: bool) {
    if let Some((artist, rest)) = title.split_once(" - ") {
        snapshot.artist = artist.to_owned();
        snapshot.title = if stream {
            rest.split(" (").next().unwrap_or(rest).to_owned()
        } else {
            rest.to_owned()
        };
        snapshot.album.clear();
    } else {
        snapshot.title = title.to_owned();
        snapshot.artist.clear();
        snapshot.album.clear();
    }
}

fn winamp_command(kind: PlayerKind, command: Command, _allow_launch: bool) -> Result<()> {
    let Some(hwnd) = find_winamp_window(kind) else {
        return Ok(());
    };
    if !is_window(hwnd) {
        return Ok(());
    }
    match command {
        Command::Play => send_command(hwnd, WINAMP_PLAY),
        Command::Pause => send_command(hwnd, WINAMP_PAUSE),
        Command::TogglePlay => {
            if send_ipc(hwnd, 0, IPC_ISPLAYING) == 1 {
                send_command(hwnd, WINAMP_PAUSE);
            } else {
                send_command(hwnd, WINAMP_PLAY);
            }
        }
        Command::Stop => send_command(hwnd, WINAMP_STOP),
        Command::Next => send_command(hwnd, WINAMP_FASTFWD),
        Command::Previous => send_command(hwnd, WINAMP_REWIND),
        Command::SetPosition { value, relative } => winamp_set_position(hwnd, value, relative),
        Command::SetRating(value) => winamp_set_rating(hwnd, value),
        Command::SetVolume { value, relative } => winamp_set_volume(hwnd, value, relative),
        Command::SetShuffle(mode) => {
            winamp_set_switch(hwnd, IPC_GET_SHUFFLE, IPC_SET_SHUFFLE, mode)
        }
        Command::SetRepeat(mode) => winamp_set_switch(hwnd, IPC_GET_REPEAT, IPC_SET_REPEAT, mode),
        Command::ClosePlayer => close_winamp_player(kind),
        Command::OpenPlayer | Command::TogglePlayer => {}
    }
    invalidate_player_snapshot(kind);
    Ok(())
}

fn winamp_volume(hwnd: HWND) -> i64 {
    let raw = send_ipc(hwnd, -666, IPC_SETVOLUME).clamp(0, 255) as u64;
    (raw * 100 / 255) as i64
}

fn winamp_duration(hwnd: HWND) -> i64 {
    let duration = send_ipc(hwnd, 1, IPC_GETOUTPUTTIME);
    if duration == -1 {
        0
    } else {
        i64::from(duration as u32)
    }
}

fn winamp_position_seconds(hwnd: HWND) -> i64 {
    let position = send_ipc(hwnd, 0, IPC_GETOUTPUTTIME);
    if position == -1 {
        0
    } else {
        i64::from(position as u32 / 1000)
    }
}

fn winamp_set_position(hwnd: HWND, value: f64, relative: bool) {
    let duration = winamp_duration(hwnd) as f64;
    let mut position = (value * duration / 100.).trunc();
    if relative {
        position += winamp_position_seconds(hwnd) as f64;
    }
    let position = position.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let milliseconds = (i64::from(position) * 1000).clamp(i64::from(i32::MIN), i64::from(i32::MAX));
    send_ipc(hwnd, milliseconds as isize, IPC_JUMPTOTIME);
}

fn winamp_set_rating(hwnd: HWND, rating: i32) {
    if (0..=5).contains(&rating) {
        send_ipc(hwnd, rating as isize, IPC_SETRATING);
    }
}

fn winamp_set_volume(hwnd: HWND, value: i32, relative: bool) {
    let volume = if relative {
        i64::from(value) + winamp_volume(hwnd)
    } else {
        i64::from(value)
    };
    let volume = volume.clamp(0, 100) as f32;
    let raw = (volume * 2.55_f32).ceil() as isize;
    send_ipc(hwnd, raw, IPC_SETVOLUME);
}

fn winamp_set_switch(hwnd: HWND, get: usize, set: usize, mode: i32) {
    if winamp_playing_stream(hwnd) {
        return;
    }
    let current = send_ipc(hwnd, 0, get) != 0;
    if let Some(next) = switch_value(mode, current) {
        send_ipc(hwnd, usize::from(next) as isize, set);
    }
}

fn winamp_playing_stream(hwnd: HWND) -> bool {
    let Some(process) = open_process(hwnd) else {
        return false;
    };
    let unicode_api = send_ipc(hwnd, 0, IPC_GET_PLAYING_FILENAME) != 0;
    read_winamp_string(&process, hwnd, unicode_api, false).is_some_and(|file| file.contains("://"))
}

fn media_monkey_command() -> Option<String> {
    let key = r"SOFTWARE\Clients\Media\MediaMonkey\shell\open\command";
    windows_registry::LOCAL_MACHINE
        .open(key)
        .or_else(|_| {
            windows_registry::LOCAL_MACHINE
                .options()
                .read()
                .wow64_32()
                .open(key)
        })
        .ok()?
        .get_string("")
        .ok()
}

fn launch_command_line(command: &str) -> Result<()> {
    let command = command.trim();
    let (executable, args) = if let Some(rest) = command.strip_prefix('"') {
        let Some(end) = rest.find('"') else {
            bail!("invalid MediaMonkey command");
        };
        (&rest[..end], rest[end + 1..].trim())
    } else if let Some((executable, args)) = command.split_once(char::is_whitespace) {
        (executable, args.trim())
    } else {
        (command, "")
    };
    ensure!(!executable.is_empty(), "MediaMonkey command is empty");
    let path = PathBuf::from(executable);
    ensure!(
        crate::config::local_path(&path),
        "PlayerPath must be a local file"
    );
    std::process::Command::new(path)
        .args(args.split_whitespace())
        .spawn()?;
    Ok(())
}

fn spawn_executable(name: &str) -> Result<()> {
    let operation = wide("open");
    let file = wide(name);
    // SAFETY: both strings are NUL-terminated UTF-16 and remain alive for the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOW,
        )
    };
    ensure!(result.0 as isize > 32, "failed to launch {name}");
    Ok(())
}

fn player_is_open(kind: PlayerKind) -> bool {
    match kind {
        PlayerKind::Windows => false,
        PlayerKind::Winamp | PlayerKind::MediaMonkey => find_winamp_window(kind).is_some(),
        PlayerKind::Aimp => find_aimp_window().is_some(),
        PlayerKind::Cad | PlayerKind::Foobar2000 => cad_is_initialized(),
        PlayerKind::Itunes => find_itunes_window().is_some(),
        PlayerKind::Wmp => find_window("WMPlayerApp", None).is_some(),
        PlayerKind::Wlm => true,
    }
}

fn dispatch_player_command(kind: PlayerKind, command: Command, allow_launch: bool) -> Result<()> {
    match kind {
        PlayerKind::Windows => Ok(()),
        PlayerKind::Winamp | PlayerKind::MediaMonkey => winamp_command(kind, command, allow_launch),
        PlayerKind::Aimp => aimp_command(command),
        PlayerKind::Cad | PlayerKind::Foobar2000 => cad_command(command),
        PlayerKind::Itunes => itunes_command(command),
        PlayerKind::Wmp => wmp_command(command),
        PlayerKind::Wlm => {
            wlm_command(command);
            Ok(())
        }
    }
}

struct MappedMemory {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

impl MappedMemory {
    fn bytes(&self) -> &[u8] {
        // SAFETY: the mapping is a live 2048-byte read-only view owned by this guard.
        unsafe { std::slice::from_raw_parts(self.view.Value.cast::<u8>(), AIMP_REMOTE_FILE_SIZE) }
    }
}

impl Drop for MappedMemory {
    fn drop(&mut self) {
        if !self.view.Value.is_null() {
            // SAFETY: the view was returned by MapViewOfFile and is unmapped once here.
            let _ = unsafe { UnmapViewOfFile(self.view) };
        }
        if !self.handle.is_invalid() {
            // SAFETY: the handle was returned by OpenFileMappingW and is closed once here.
            let _ = unsafe { CloseHandle(self.handle) };
        }
    }
}

#[derive(Default)]
struct AimpInfo {
    title: String,
    artist: String,
    album: String,
    genre: String,
    file: String,
    duration: f64,
    number: i64,
}

fn find_aimp_window() -> Option<HWND> {
    find_window("AIMP2_RemoteInfo", Some("AIMP2_RemoteInfo"))
}

fn map_aimp_remote() -> Option<MappedMemory> {
    let name = wide("AIMP2_RemoteInfo");
    // SAFETY: the name is NUL-terminated UTF-16 and the access is read-only.
    let handle = unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name.as_ptr())) }.ok()?;
    // SAFETY: the handle is live and the requested view size matches the AIMP protocol.
    let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, AIMP_REMOTE_FILE_SIZE) };
    if view.Value.is_null() {
        // SAFETY: the handle was opened above and is closed because no view was created.
        let _ = unsafe { CloseHandle(handle) };
        return None;
    }
    Some(MappedMemory { handle, view })
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

fn read_mapped_string(bytes: &[u8], offset: &mut usize, length: usize) -> Option<String> {
    let size = length.checked_mul(2)?;
    let end = offset.checked_add(size)?;
    let slice = bytes.get(*offset..end)?;
    *offset += size;
    let mut units = Vec::with_capacity(length);
    for chunk in slice.as_chunks::<2>().0 {
        units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    Some(String::from_utf16_lossy(&units))
}

fn parse_aimp_info(bytes: &[u8]) -> Option<AimpInfo> {
    if read_u32(bytes, 0)? == 0 {
        return None;
    }
    let duration = f64::from(read_u32(bytes, 16)? / 1000);
    let number = i64::from(read_u32(bytes, 36)?);
    let album_len = read_u32(bytes, 40)? as usize;
    let artist_len = read_u32(bytes, 44)? as usize;
    let date_len = read_u32(bytes, 48)? as usize;
    let file_len = read_u32(bytes, 52)? as usize;
    let genre_len = read_u32(bytes, 56)? as usize;
    let title_len = read_u32(bytes, 60)? as usize;
    let mut offset = AIMP_STRING_OFFSET;
    let album = read_mapped_string(bytes, &mut offset, album_len)?;
    let artist = read_mapped_string(bytes, &mut offset, artist_len)?;
    let _date = read_mapped_string(bytes, &mut offset, date_len)?;
    let file = read_mapped_string(bytes, &mut offset, file_len)?;
    let genre = read_mapped_string(bytes, &mut offset, genre_len)?;
    let title = read_mapped_string(bytes, &mut offset, title_len)?;
    Some(AimpInfo {
        title,
        artist,
        album,
        genre,
        file,
        duration,
        number,
    })
}

fn send_aimp(hwnd: HWND, command: usize, parameter: isize) -> isize {
    send_player_message(hwnd, WM_AIMP_COMMAND, command, parameter)
}

fn aimp_status_get(hwnd: HWND, status: usize) -> isize {
    send_aimp(hwnd, WM_AIMP_STATUS_GET, status as isize)
}

fn aimp_status_set(hwnd: HWND, status: usize, value: usize) {
    let parameter = (((status as u32) & 0xffff) << 16) | ((value as u32) & 0xffff);
    send_aimp(hwnd, WM_AIMP_STATUS_SET, parameter as isize);
}

fn fetch_aimp_snapshot(previous: Option<&Snapshot>) -> Snapshot {
    let Some(hwnd) = find_aimp_window() else {
        return Snapshot::default();
    };
    if !is_window(hwnd) {
        return Snapshot::default();
    }
    let Some(mapped) = map_aimp_remote() else {
        return Snapshot::default();
    };
    let state = aimp_status_get(hwnd, AIMP_STS_PLAYER);
    if state == 0 {
        if !is_window(hwnd) {
            return Snapshot::default();
        }
        let mut snapshot = previous.cloned().unwrap_or_default();
        snapshot.active = true;
        snapshot.state = 0;
        return snapshot;
    }
    let info = parse_aimp_info(mapped.bytes()).unwrap_or_default();
    let position = aimp_status_get(hwnd, AIMP_STS_POS).max(0) as f64;
    let volume = aimp_status_get(hwnd, AIMP_STS_VOLUME).clamp(0, 100) as i64;
    let shuffle = aimp_status_get(hwnd, AIMP_STS_SHUFFLE) != 0;
    let repeat = aimp_status_get(hwnd, AIMP_STS_REPEAT) != 0;
    let rating = find_window("Winamp v1.x", None)
        .map(|window| i64::from(send_ipc(window, 0, IPC_GETRATING) as u32))
        .unwrap_or(0);
    let mut snapshot = Snapshot {
        active: true,
        state: state.clamp(0, 2) as i64,
        title: info.title,
        artist: info.artist,
        album: info.album,
        genre: info.genre,
        number: info.number,
        file: info.file.clone(),
        duration: info.duration,
        position,
        rating,
        volume,
        repeat,
        shuffle,
        ..Snapshot::default()
    };
    snapshot.progress = if snapshot.duration > 0. {
        (snapshot.position * 100. / snapshot.duration).clamp(0., 100.)
    } else {
        0.
    };
    snapshot.track_key = if snapshot.file.is_empty() {
        format!("{}\u{1f}{}", snapshot.title, snapshot.artist)
    } else {
        snapshot.file.clone()
    };
    snapshot
}

fn aimp_command(command: Command) -> Result<()> {
    let Some(hwnd) = find_aimp_window() else {
        return Ok(());
    };
    if !is_window(hwnd) {
        return Ok(());
    }
    let state = aimp_status_get(hwnd, AIMP_STS_PLAYER);
    let snapshot = player_snapshot(PlayerKind::Aimp);
    match command {
        Command::Play => {
            send_aimp(hwnd, WM_AIMP_CALLFUNC, AIMP_PLAY as isize);
        }
        Command::Pause => {
            send_aimp(hwnd, WM_AIMP_CALLFUNC, AIMP_PAUSE as isize);
        }
        Command::TogglePlay => {
            let command = if state == 1 { AIMP_PAUSE } else { AIMP_PLAY };
            send_aimp(hwnd, WM_AIMP_CALLFUNC, command as isize);
        }
        Command::Stop => {
            send_aimp(hwnd, WM_AIMP_CALLFUNC, AIMP_STOP as isize);
        }
        Command::Next => {
            send_aimp(hwnd, WM_AIMP_CALLFUNC, AIMP_NEXT as isize);
        }
        Command::Previous => {
            send_aimp(hwnd, WM_AIMP_CALLFUNC, AIMP_PREV as isize);
        }
        Command::SetPosition { value, relative } => {
            let position = seek_target(snapshot.duration, snapshot.position, value, relative)
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            aimp_status_set(hwnd, position as usize, AIMP_STS_POS);
        }
        Command::SetRating(rating) => {
            if (0..=5).contains(&rating)
                && state != 0
                && let Some(window) = find_window("Winamp v1.x", None)
            {
                send_ipc(window, rating as isize, IPC_SETRATING);
            }
        }
        Command::SetVolume { value, relative } => {
            let volume = if relative {
                i64::from(value) + snapshot.volume
            } else {
                i64::from(value)
            }
            .clamp(0, 100) as usize;
            aimp_status_set(hwnd, AIMP_STS_VOLUME, volume);
        }
        Command::SetShuffle(mode) => {
            if let Some(next) = switch_value(mode, snapshot.shuffle) {
                aimp_status_set(hwnd, AIMP_STS_SHUFFLE, usize::from(next));
            }
        }
        Command::SetRepeat(mode) => {
            if let Some(next) = switch_value(mode, snapshot.repeat) {
                aimp_status_set(hwnd, AIMP_STS_REPEAT, usize::from(next));
            }
        }
        Command::ClosePlayer => {
            send_player_message(hwnd, WM_CLOSE, 0, 0);
        }
        Command::OpenPlayer | Command::TogglePlayer => {}
    }
    invalidate_player_snapshot(PlayerKind::Aimp);
    Ok(())
}

fn switch_value(mode: i32, current: bool) -> Option<bool> {
    match mode {
        -1 => Some(!current),
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

fn aimp_install_path() -> Option<PathBuf> {
    for version in ["AIMP", "AIMP3", "AIMP2"] {
        let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{version}");
        let Some(value) = windows_registry::LOCAL_MACHINE
            .options()
            .read()
            .wow64_32()
            .open(&key)
            .ok()
            .and_then(|key| key.get_string("DisplayIcon").ok())
            .or_else(|| {
                windows_registry::LOCAL_MACHINE
                    .open(&key)
                    .ok()
                    .and_then(|key| key.get_string("DisplayIcon").ok())
            })
        else {
            continue;
        };
        let value = value.trim().trim_matches('"');
        let executable = value
            .rsplit_once(',')
            .filter(|(_, index)| index.trim().parse::<i32>().is_ok())
            .map_or(value, |(path, _)| path.trim().trim_matches('"'));
        if version == "AIMP2" {
            return Some(PathBuf::from(executable));
        }
        let folder = Path::new(executable).parent()?;
        return Some(folder.join(format!("{version}.exe")));
    }
    None
}

#[repr(C)]
struct CopyData {
    dw_data: usize,
    cb_data: u32,
    lp_data: *mut c_void,
}

#[derive(Default)]
struct CadState {
    window: Option<isize>,
    player_window: Option<isize>,
    player_path: String,
    extended_api: bool,
    initialized: bool,
    pending_open: bool,
    snapshot: Snapshot,
}

#[derive(Default)]
struct CadTrack {
    title: String,
    artist: String,
    album: String,
    genre: String,
    year: i64,
    number: i64,
    duration: f64,
    file: String,
    rating: i64,
    cover: String,
}

fn hwnd_value(hwnd: HWND) -> isize {
    hwnd.0 as isize
}

fn hwnd_from_value(value: isize) -> HWND {
    HWND(value as *mut c_void)
}

fn cad_state() -> &'static Mutex<CadState> {
    CAD_STATE.get_or_init(|| Mutex::new(CadState::default()))
}

fn ensure_cad_window() -> Option<HWND> {
    let mut state = cad_state().lock().ok()?;
    if let Some(window) = state.window {
        return Some(hwnd_from_value(window));
    }
    let class = wide("NowPlayingCADClass");
    let title = wide("CD Art Display 1.x Class");
    // SAFETY: requests the module handle for the current executable.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok()?;
    let instance = HINSTANCE::from(module);
    let window_class = WNDCLASSW {
        lpfnWndProc: Some(cad_proc),
        hInstance: instance,
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the class name and window procedure remain valid for the process lifetime.
    let _ = unsafe { RegisterClassW(&window_class) };
    // SAFETY: the class is registered and the window remains alive for the process lifetime.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_DISABLED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    // SAFETY: the window is live and receives the listed message classes.
    let _ = unsafe { ChangeWindowMessageFilterEx(hwnd, WM_USER, MSGFLT_ALLOW, None) };
    // SAFETY: the window is live and receives the listed message classes.
    let _ = unsafe { ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None) };
    state.window = Some(hwnd_value(hwnd));
    Some(hwnd)
}

fn copy_data_text(lparam: LPARAM) -> Option<(usize, String)> {
    if lparam.0 == 0 {
        return None;
    }
    // SAFETY: the window procedure receives a COPYDATASTRUCT pointer in lParam.
    let data = unsafe { &*(lparam.0 as *const CopyData) };
    if data.lp_data.is_null() || data.cb_data < 2 {
        return None;
    }
    let units = data.cb_data as usize / 2;
    // SAFETY: the source process supplied cb_data bytes of readable wide string data.
    let slice = unsafe { std::slice::from_raw_parts(data.lp_data.cast::<u16>(), units) };
    let len = slice
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(slice.len());
    Some((data.dw_data, String::from_utf16_lossy(&slice[..len])))
}

fn send_cad(hwnd: HWND, wparam: usize, code: usize) -> isize {
    send_player_message(hwnd, WM_USER, wparam, code as isize)
}

fn process_executable(hwnd: HWND) -> Option<String> {
    let mut process_id = 0u32;
    // SAFETY: `process_id` is a valid output pointer for the duration of the call.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut process_id));
    }
    if process_id == 0 {
        return None;
    }
    // SAFETY: opening a process for query access does not transfer ownership.
    let handle = unsafe {
        OpenProcess(
            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ,
            false,
            process_id,
        )
    }
    .ok()?;
    let mut buffer = [0u16; 260];
    // SAFETY: the process handle is live and the buffer is writable for its full length.
    let len = unsafe { GetModuleFileNameExW(Some(handle), None, &mut buffer) };
    // SAFETY: the process handle was opened above and is closed once here.
    let _ = unsafe { CloseHandle(handle) };
    if len == 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

fn cad_connect() -> Option<HWND> {
    let callback = ensure_cad_window()?;
    let existing = {
        let state = cad_state().lock().ok()?;
        state
            .initialized
            .then_some(state.player_window)
            .flatten()
            .filter(|window| is_window(hwnd_from_value(*window)))
    };
    if let Some(window) = existing {
        return Some(hwnd_from_value(window));
    }
    let player = find_window("CD Art Display IPC Class", None)?;
    let path = process_executable(player).unwrap_or_default();
    {
        let mut state = cad_state().lock().ok()?;
        state.player_window = Some(hwnd_value(player));
        state.player_path = path;
        state.extended_api = true;
        state.initialized = true;
        state.snapshot = Snapshot {
            active: true,
            ..Snapshot::default()
        };
    }
    send_cad(player, callback.0 as usize, CAD_SET_CALLBACK_HWND);
    let playback_state = send_cad(player, 0, CAD_GET_STATE);
    if let Ok(mut state) = cad_state().lock() {
        state.snapshot.active = true;
        state.snapshot.state = playback_state as i64;
    }
    if playback_state != 0 {
        send_cad(player, 0, CAD_GET_CURRENT_TRACK);
    }
    invalidate_player_snapshot(PlayerKind::Cad);
    invalidate_player_snapshot(PlayerKind::Foobar2000);
    Some(player)
}

fn cad_is_initialized() -> bool {
    let _ = ensure_cad_window();
    cad_state().lock().ok().is_some_and(|state| {
        state.initialized
            && state
                .player_window
                .is_some_and(|window| is_window(hwnd_from_value(window)))
    }) || find_window("CD Art Display IPC Class", None).is_some()
}

fn cad_player_path() -> Option<PathBuf> {
    let path = cad_state()
        .lock()
        .ok()
        .map(|state| state.player_path.clone())
        .filter(|path| !path.is_empty());
    if let Some(path) = path {
        return Some(PathBuf::from(path));
    }
    find_window("CD Art Display IPC Class", None)
        .and_then(process_executable)
        .map(PathBuf::from)
}

fn cad_mark_open() {
    if let Ok(mut state) = cad_state().lock() {
        state.pending_open = true;
    }
}

fn parse_cad_track(text: &str) -> CadTrack {
    let fields: Vec<&str> = text.split('\t').collect();
    let field = |index: usize| fields.get(index).copied().unwrap_or_default();
    let rating = field(9).parse::<i64>().unwrap_or(0);
    let cover = field(10);
    CadTrack {
        title: field(0).to_owned(),
        artist: field(1).to_owned(),
        album: field(2).to_owned(),
        genre: field(3).to_owned(),
        year: field(4).parse().unwrap_or(0),
        number: field(6).parse().unwrap_or(0),
        duration: field(7).parse::<f64>().unwrap_or(0.),
        file: field(8).to_owned(),
        rating: (rating + 1) / 2,
        cover: if cover.starts_with(' ') {
            String::new()
        } else {
            cover.to_owned()
        },
    }
}

fn cad_apply_track(text: &str, shuffle: bool, repeat: bool) {
    let track = parse_cad_track(text);
    let Ok(mut state) = cad_state().lock() else {
        return;
    };
    if !state.initialized {
        return;
    }
    let playback_state = state.snapshot.state;
    let volume = state.snapshot.volume;
    let mut snapshot = Snapshot {
        active: true,
        state: playback_state,
        title: track.title,
        artist: track.artist,
        album: track.album,
        genre: track.genre,
        number: track.number,
        year: track.year,
        file: track.file,
        duration: track.duration,
        rating: track.rating,
        volume,
        repeat,
        shuffle,
        cover: track.cover,
        ..Snapshot::default()
    };
    snapshot.track_key = if snapshot.file.is_empty() {
        format!(
            "{}\u{1f}{}\u{1f}{}",
            snapshot.title, snapshot.artist, snapshot.album
        )
    } else {
        snapshot.file.clone()
    };
    state.snapshot = snapshot;
    drop(state);
    invalidate_player_snapshot(PlayerKind::Cad);
    invalidate_player_snapshot(PlayerKind::Foobar2000);
}

fn cad_handle_register(text: &str) {
    let mut parts = text.split('\t');
    if parts.next() != Some("1") {
        return;
    }
    let class = parts.next().unwrap_or_default();
    let title = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let class = (!class.is_empty()).then_some(class);
    let title = (!title.is_empty()).then_some(title);
    let Some(player) = find_window_optional(class, title) else {
        return;
    };
    let callback = ensure_cad_window();
    let pending_open = {
        let Ok(mut state) = cad_state().lock() else {
            return;
        };
        state.player_window = Some(hwnd_value(player));
        state.player_path = path.to_owned();
        state.extended_api =
            class.is_some_and(|value| value.eq_ignore_ascii_case("CD Art Display IPC Class"));
        state.initialized = true;
        state.snapshot = Snapshot {
            active: true,
            ..Snapshot::default()
        };
        std::mem::take(&mut state.pending_open)
    };
    if let Some(callback) = callback {
        send_cad(player, callback.0 as usize, CAD_SET_CALLBACK_HWND);
    }
    let playback_state = send_cad(player, 0, CAD_GET_STATE);
    if let Ok(mut state) = cad_state().lock() {
        state.snapshot.active = true;
        state.snapshot.state = playback_state as i64;
    }
    if playback_state != 0 {
        send_cad(player, 0, CAD_GET_CURRENT_TRACK);
    }
    if pending_open && title.is_some_and(|value| value.eq_ignore_ascii_case("foobar2000")) {
        send_cad(player, 0, CAD_SHOW_WINDOW);
    }
    invalidate_player_snapshot(PlayerKind::Cad);
    invalidate_player_snapshot(PlayerKind::Foobar2000);
}

fn cad_handle_copy_data(dw_data: usize, text: &str) {
    match dw_data {
        CAD_CURRENT_TRACK_NOTIFICATION => {
            let player = cad_state()
                .lock()
                .ok()
                .and_then(|state| state.player_window)
                .map(hwnd_from_value);
            let shuffle = player.is_some_and(|player| send_cad(player, 0, CAD_GET_SHUFFLE) != 0);
            let repeat = player.is_some_and(|player| send_cad(player, 0, CAD_GET_REPEAT) != 0);
            cad_apply_track(text, shuffle, repeat);
        }
        CAD_NEW_COVER_NOTIFICATION => {
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.cover = text.to_owned();
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_REGISTER_NOTIFICATION => cad_handle_register(text),
        _ => {}
    }
}

fn cad_handle_window_message(wparam: WPARAM, lparam: LPARAM) {
    match lparam.0 as usize {
        CAD_TRACK_CHANGED_NOTIFICATION => {
            let player = cad_state()
                .lock()
                .ok()
                .and_then(|state| state.player_window)
                .map(hwnd_from_value);
            if let Some(player) = player {
                // SAFETY: the player window handle comes from a live lookup.
                let _ = unsafe {
                    PostMessageW(
                        Some(player),
                        WM_USER,
                        WPARAM(0),
                        LPARAM(CAD_GET_CURRENT_TRACK as isize),
                    )
                };
            }
        }
        CAD_STATE_CHANGED_NOTIFICATION => {
            let next = wparam.0 as i64;
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.state = next;
                if next == 0 {
                    let old = std::mem::take(&mut state.snapshot);
                    state.snapshot = Snapshot {
                        active: true,
                        state: 0,
                        volume: old.volume,
                        shuffle: old.shuffle,
                        repeat: old.repeat,
                        ..Snapshot::default()
                    };
                }
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_SET_VOLUME => {
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.volume = (wparam.0 as i64).clamp(0, 100);
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_SET_REPEAT => {
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.repeat = wparam.0 != 0;
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_GET_SHUFFLE => {
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.shuffle = wparam.0 != 0;
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_SET_RATING => {
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.rating = ((wparam.0 as i64) + 1) / 2;
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        CAD_SHUTDOWN_NOTIFICATION => {
            if let Ok(mut state) = cad_state().lock() {
                state.initialized = false;
                state.snapshot = Snapshot::default();
            }
            invalidate_player_snapshot(PlayerKind::Cad);
            invalidate_player_snapshot(PlayerKind::Foobar2000);
        }
        _ => {}
    }
}

unsafe extern "system" fn cad_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_USER {
        cad_handle_window_message(wparam, lparam);
        return LRESULT(0);
    }
    if msg == WM_COPYDATA {
        if let Some((dw_data, text)) = copy_data_text(lparam) {
            cad_handle_copy_data(dw_data, &text);
        }
        return LRESULT(0);
    }
    // SAFETY: unhandled messages are forwarded for a live window created by this module.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn cad_snapshot() -> Snapshot {
    let _ = ensure_cad_window();
    cad_connect();
    let (player, initialized, mut snapshot) = {
        let Ok(state) = cad_state().lock() else {
            return Snapshot::default();
        };
        (
            state.player_window,
            state.initialized,
            state.snapshot.clone(),
        )
    };
    if !initialized {
        return Snapshot::default();
    }
    snapshot.active = true;
    if snapshot.state != 0
        && let Some(player) = player.map(hwnd_from_value)
        && is_window(player)
    {
        snapshot.position = send_cad(player, 0, CAD_GET_POSITION).max(0) as f64;
        snapshot.volume = send_cad(player, 0, CAD_GET_VOLUME).clamp(0, 100) as i64;
        snapshot.progress = if snapshot.duration > 0. {
            (snapshot.position * 100. / snapshot.duration).clamp(0., 100.)
        } else {
            0.
        };
        if let Ok(mut state) = cad_state().lock() {
            state.snapshot.position = snapshot.position;
            state.snapshot.volume = snapshot.volume;
            state.snapshot.progress = snapshot.progress;
        }
    }
    snapshot
}

fn cad_command(command: Command) -> Result<()> {
    let _ = ensure_cad_window();
    let Some(player) = cad_connect() else {
        return Ok(());
    };
    let (extended, snapshot) = {
        let Ok(state) = cad_state().lock() else {
            return Ok(());
        };
        (state.extended_api, state.snapshot.clone())
    };
    match command {
        Command::Play => {
            send_cad(player, 0, if extended { CAD_PLAY } else { CAD_PLAYPAUSE });
        }
        Command::Pause => {
            send_cad(player, 0, if extended { CAD_PAUSE } else { CAD_PLAYPAUSE });
        }
        Command::TogglePlay => {
            if snapshot.state == 1 {
                send_cad(player, 0, if extended { CAD_PAUSE } else { CAD_PLAYPAUSE });
            } else {
                send_cad(player, 0, if extended { CAD_PLAY } else { CAD_PLAYPAUSE });
            }
        }
        Command::Stop => {
            send_cad(player, 0, CAD_STOP);
        }
        Command::Next => {
            send_cad(player, 0, CAD_NEXT);
        }
        Command::Previous => {
            send_cad(player, 0, CAD_PREVIOUS);
        }
        Command::SetPosition { value, relative } => {
            let position = seek_target(snapshot.duration, snapshot.position, value, relative)
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            send_cad(player, position as usize, CAD_SET_POSITION);
        }
        Command::SetRating(rating) => {
            if (0..=5).contains(&rating) {
                send_cad(player, (rating * 2) as usize, CAD_SET_RATING);
                if let Ok(mut state) = cad_state().lock() {
                    state.snapshot.rating = i64::from(rating);
                }
            }
        }
        Command::SetVolume { value, relative } => {
            let volume = if relative {
                i64::from(value) + snapshot.volume
            } else {
                i64::from(value)
            }
            .clamp(0, 100) as usize;
            send_cad(player, volume, CAD_SET_VOLUME);
            if let Ok(mut state) = cad_state().lock() {
                state.snapshot.volume = volume as i64;
            }
        }
        Command::SetShuffle(mode) => {
            if let Some(next) = switch_value(mode, snapshot.shuffle) {
                send_cad(player, usize::from(next), CAD_SET_SHUFFLE);
                let current = send_cad(player, 0, CAD_GET_SHUFFLE) != 0;
                if let Ok(mut state) = cad_state().lock() {
                    state.snapshot.shuffle = current;
                }
            }
        }
        Command::SetRepeat(mode) => {
            if let Some(next) = switch_value(mode, snapshot.repeat) {
                send_cad(player, usize::from(next), CAD_SET_REPEAT);
                let current = send_cad(player, 0, CAD_GET_REPEAT) != 0;
                if let Ok(mut state) = cad_state().lock() {
                    state.snapshot.repeat = current;
                }
            }
        }
        Command::ClosePlayer => {
            send_cad(player, 0, CAD_CLOSE);
            if let Ok(mut state) = cad_state().lock() {
                state.initialized = false;
                state.snapshot = Snapshot::default();
            }
        }
        Command::OpenPlayer | Command::TogglePlayer => {}
    }
    invalidate_player_snapshot(PlayerKind::Cad);
    invalidate_player_snapshot(PlayerKind::Foobar2000);
    Ok(())
}

#[derive(Default)]
struct WlmState {
    window: Option<isize>,
    snapshot: Snapshot,
}

fn wlm_state() -> &'static Mutex<WlmState> {
    WLM_STATE.get_or_init(|| Mutex::new(WlmState::default()))
}

fn ensure_wlm_window() -> Option<HWND> {
    let mut state = wlm_state().lock().ok()?;
    if let Some(window) = state.window {
        return Some(hwnd_from_value(window));
    }
    let class = wide("MsnMsgrUIManager");
    let title = wide("");
    // SAFETY: requests the module handle for the current executable.
    let module = unsafe { GetModuleHandleW(PCWSTR::null()) }.ok()?;
    let instance = HINSTANCE::from(module);
    let window_class = WNDCLASSW {
        lpfnWndProc: Some(wlm_proc),
        hInstance: instance,
        lpszClassName: PCWSTR(class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: the class name and window procedure remain valid for the process lifetime.
    let _ = unsafe { RegisterClassW(&window_class) };
    // SAFETY: the class is registered and the window remains alive for the process lifetime.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_DISABLED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    // SAFETY: the window is live and receives copy-data messages.
    let _ = unsafe { ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None) };
    state.window = Some(hwnd_value(hwnd));
    Some(hwnd)
}

fn parse_wlm_message(text: &str) -> Option<(bool, String, String, String)> {
    let marker = "\\0Music\\0";
    let rest = text.get(text.find(marker)? + marker.len()..)?;
    let parts: Vec<&str> = rest.split("\\0").collect();
    let playing = parts.first().is_some_and(|value| value.starts_with('1'));
    if !playing {
        return Some((false, String::new(), String::new(), String::new()));
    }
    Some((
        true,
        parts.get(2).copied().unwrap_or_default().to_owned(),
        parts.get(3).copied().unwrap_or_default().to_owned(),
        parts.get(4).copied().unwrap_or_default().to_owned(),
    ))
}

fn wlm_handle_copy_data(dw_data: usize, text: &str) {
    if dw_data != WLM_COPYDATA_ID {
        return;
    }
    let Some((playing, title, artist, album)) = parse_wlm_message(text) else {
        return;
    };
    if let Ok(mut state) = wlm_state().lock() {
        if playing {
            let track_key = format!("{title}\u{1f}{artist}\u{1f}{album}");
            state.snapshot = Snapshot {
                active: true,
                state: 1,
                title,
                artist,
                album,
                track_key,
                ..Snapshot::default()
            };
        } else {
            let old = std::mem::take(&mut state.snapshot);
            state.snapshot = Snapshot {
                active: true,
                state: 0,
                volume: old.volume,
                shuffle: old.shuffle,
                repeat: old.repeat,
                ..Snapshot::default()
            };
        }
    }
    invalidate_player_snapshot(PlayerKind::Wlm);
}

unsafe extern "system" fn wlm_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_COPYDATA {
        if let Some((dw_data, text)) = copy_data_text(lparam) {
            wlm_handle_copy_data(dw_data, &text);
        }
        return LRESULT(0);
    }
    // SAFETY: unhandled messages are forwarded for a live window created by this module.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wlm_snapshot() -> Snapshot {
    if ensure_wlm_window().is_none() {
        return Snapshot::default();
    }
    let mut snapshot = wlm_state()
        .lock()
        .map(|state| state.snapshot.clone())
        .unwrap_or_default();
    snapshot.active = true;
    snapshot
}

fn wlm_command(command: Command) {
    let key = match command {
        Command::Play | Command::Pause | Command::TogglePlay => VK_MEDIA_PLAY_PAUSE,
        Command::Stop => VK_MEDIA_STOP,
        Command::Next => VK_MEDIA_NEXT_TRACK,
        Command::Previous => VK_MEDIA_PREV_TRACK,
        _ => return,
    };
    send_media_key(key);
}

fn send_media_key(key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) {
    // SAFETY: no arguments are required and the call only reads thread input state.
    let extra_info = unsafe { GetMessageExtraInfo() }.0 as usize;
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: 0,
                dwFlags: Default::default(),
                time: 0,
                dwExtraInfo: extra_info,
            },
        },
    };
    // SAFETY: the slice points to one fully initialized INPUT structure.
    unsafe {
        SendInput(&[input], std::mem::size_of::<INPUT>() as i32);
    }
}

pub(super) fn find_itunes_window() -> Option<HWND> {
    find_window("iTunesApp", Some("iTunes")).or_else(|| find_window("iTunes", Some("iTunes")))
}

pub(super) fn cached_itunes_app() -> Option<IDispatch> {
    ITUNES_APP.with(|slot| slot.borrow().clone())
}

pub(super) fn itunes_app() -> Option<IDispatch> {
    ITUNES_APP.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let app: IDispatch =
                // SAFETY: the COM class and interface identifiers are fixed iTunes automation identifiers.
                unsafe { CoCreateInstance(&CLSID_ITUNES_APP, None, CLSCTX_LOCAL_SERVER) }.ok()?;
            *slot = Some(app);
        }
        slot.clone()
    })
}

pub(super) fn reset_itunes_app() {
    ITUNES_APP.with(|slot| *slot.borrow_mut() = None);
}

fn dispatch_dispid(dispatch: &IDispatch, name: &str) -> Option<i32> {
    let name = wide(name);
    let mut dispid = 0;
    // SAFETY: the name is NUL-terminated UTF-16 and dispid points to writable storage.
    unsafe {
        dispatch
            .GetIDsOfNames(
                &GUID::from_u128(0),
                &PCWSTR(name.as_ptr()),
                1,
                0,
                &mut dispid,
            )
            .ok()?;
    }
    Some(dispid)
}

fn clear_variant(variant: &mut VARIANT) {
    // SAFETY: every variant passed here was initialized by IDispatch or this module.
    let _ = unsafe { VariantClear(variant) };
}

fn invoke_dispid(
    dispatch: &IDispatch,
    dispid: i32,
    flags: DISPATCH_FLAGS,
    params: &mut DISPPARAMS,
) -> Option<VARIANT> {
    let mut result = VARIANT::default();
    let mut exception = EXCEPINFO::default();
    let mut argument_error = 0;
    // SAFETY: the dispatch interface is live, parameters are valid, and result storage is writable.
    let status = unsafe {
        dispatch.Invoke(
            dispid,
            &GUID::from_u128(0),
            0,
            flags,
            params,
            Some(&mut result),
            Some(&mut exception),
            Some(&mut argument_error),
        )
    };
    if status.is_err() {
        clear_variant(&mut result);
        return None;
    }
    Some(result)
}

fn dispatch_invoke(
    dispatch: &IDispatch,
    name: &str,
    flags: DISPATCH_FLAGS,
    params: &mut DISPPARAMS,
) -> Option<VARIANT> {
    let dispid = dispatch_dispid(dispatch, name)?;
    invoke_dispid(dispatch, dispid, flags, params)
}

fn dispatch_property(dispatch: &IDispatch, name: &str) -> Option<VARIANT> {
    let mut params = DISPPARAMS::default();
    dispatch_invoke(dispatch, name, DISPATCH_PROPERTYGET, &mut params)
}

pub(super) fn dispatch_method(dispatch: &IDispatch, name: &str) -> Option<VARIANT> {
    let mut params = DISPPARAMS::default();
    dispatch_invoke(dispatch, name, DISPATCH_METHOD, &mut params)
}

pub(super) fn dispatch_method_i32(dispatch: &IDispatch, name: &str, value: i32) -> Option<VARIANT> {
    let mut argument = VARIANT::default();
    {
        let inner = unsafe { &mut argument.Anonymous.Anonymous };
        inner.vt = VT_I4;
        inner.Anonymous.lVal = value;
    }
    let mut params = DISPPARAMS {
        rgvarg: &mut argument,
        rgdispidNamedArgs: std::ptr::null_mut(),
        cArgs: 1,
        cNamedArgs: 0,
    };
    dispatch_invoke(dispatch, name, DISPATCH_METHOD, &mut params)
}

pub(super) fn dispatch_method_bstr(dispatch: &IDispatch, name: &str, value: &str) -> bool {
    let mut argument = VARIANT::default();
    {
        let inner = unsafe { &mut argument.Anonymous.Anonymous };
        inner.vt = VT_BSTR;
        inner.Anonymous.bstrVal = std::mem::ManuallyDrop::new(BSTR::from(value));
    }
    let mut params = DISPPARAMS {
        rgvarg: &mut argument,
        rgdispidNamedArgs: std::ptr::null_mut(),
        cArgs: 1,
        cNamedArgs: 0,
    };
    let result = dispatch_invoke(dispatch, name, DISPATCH_METHOD, &mut params);
    clear_variant(&mut argument);
    result.is_some()
}

pub(super) fn dispatch_put_i32(dispatch: &IDispatch, name: &str, value: i32) -> bool {
    let Some(dispid) = dispatch_dispid(dispatch, name) else {
        return false;
    };
    let mut argument = VARIANT::default();
    {
        let inner = unsafe { &mut argument.Anonymous.Anonymous };
        inner.vt = VT_I4;
        inner.Anonymous.lVal = value;
    }
    let mut named = DISPID_PROPERTYPUT;
    let mut params = DISPPARAMS {
        rgvarg: &mut argument,
        rgdispidNamedArgs: &mut named,
        cArgs: 1,
        cNamedArgs: 1,
    };
    invoke_dispid(dispatch, dispid, DISPATCH_PROPERTYPUT, &mut params).is_some()
}

pub(super) fn dispatch_put_bool(dispatch: &IDispatch, name: &str, value: bool) -> bool {
    let Some(dispid) = dispatch_dispid(dispatch, name) else {
        return false;
    };
    let mut argument = VARIANT::default();
    {
        let inner = unsafe { &mut argument.Anonymous.Anonymous };
        inner.vt = VT_BOOL;
        inner.Anonymous.boolVal = if value { VARIANT_TRUE } else { VARIANT_FALSE };
    }
    let mut named = DISPID_PROPERTYPUT;
    let mut params = DISPPARAMS {
        rgvarg: &mut argument,
        rgdispidNamedArgs: &mut named,
        cArgs: 1,
        cNamedArgs: 1,
    };
    invoke_dispid(dispatch, dispid, DISPATCH_PROPERTYPUT, &mut params).is_some()
}

fn variant_i32(variant: &mut VARIANT) -> Option<i32> {
    let vt = unsafe { variant.Anonymous.Anonymous.vt };
    let value = unsafe {
        let data = &variant.Anonymous.Anonymous.Anonymous;
        if vt == VT_I4 {
            Some(data.lVal)
        } else if vt == VT_I2 {
            Some(i32::from(data.iVal))
        } else if vt == VT_UI4 {
            Some(data.ulVal as i32)
        } else if vt == VT_R4 {
            Some(data.fltVal as i32)
        } else if vt == VT_R8 {
            Some(data.dblVal as i32)
        } else if vt == VT_BOOL {
            Some(i32::from(data.boolVal.0 != 0))
        } else {
            None
        }
    };
    clear_variant(variant);
    value
}

fn variant_bool(variant: &mut VARIANT) -> Option<bool> {
    let vt = unsafe { variant.Anonymous.Anonymous.vt };
    let value = unsafe {
        let data = &variant.Anonymous.Anonymous.Anonymous;
        if vt == VT_BOOL {
            Some(data.boolVal.0 != 0)
        } else if vt == VT_I4 {
            Some(data.lVal != 0)
        } else if vt == VT_I2 {
            Some(data.iVal != 0)
        } else {
            None
        }
    };
    clear_variant(variant);
    value
}

fn variant_string(variant: &mut VARIANT) -> Option<String> {
    let vt = unsafe { variant.Anonymous.Anonymous.vt };
    let value = if vt == VT_BSTR {
        // SAFETY: the BSTR variant owns a valid string until VariantClear runs below.
        Some(unsafe { String::from_utf16_lossy(&variant.Anonymous.Anonymous.Anonymous.bstrVal) })
    } else {
        None
    };
    clear_variant(variant);
    value
}

pub(super) fn variant_dispatch(variant: &mut VARIANT) -> Option<IDispatch> {
    let vt = unsafe { variant.Anonymous.Anonymous.vt };
    let value = if vt == VT_DISPATCH {
        // SAFETY: the dispatch variant owns an interface pointer until VariantClear runs below.
        unsafe {
            variant
                .Anonymous
                .Anonymous
                .Anonymous
                .pdispVal
                .as_ref()
                .cloned()
        }
    } else {
        None
    };
    clear_variant(variant);
    value
}

pub(super) fn dispatch_property_i32(dispatch: &IDispatch, name: &str) -> Option<i32> {
    let mut variant = dispatch_property(dispatch, name)?;
    variant_i32(&mut variant)
}

pub(super) fn dispatch_property_bool(dispatch: &IDispatch, name: &str) -> Option<bool> {
    let mut variant = dispatch_property(dispatch, name)?;
    variant_bool(&mut variant)
}

pub(super) fn dispatch_property_string(dispatch: &IDispatch, name: &str) -> Option<String> {
    let mut variant = dispatch_property(dispatch, name)?;
    variant_string(&mut variant)
}

pub(super) fn dispatch_property_dispatch(dispatch: &IDispatch, name: &str) -> Option<IDispatch> {
    let mut variant = dispatch_property(dispatch, name)?;
    variant_dispatch(&mut variant)
}

fn itunes_snapshot() -> Snapshot {
    if find_itunes_window().is_none() {
        reset_itunes_app();
        return Snapshot::default();
    }
    let Some(app) = itunes_app() else {
        return Snapshot::default();
    };
    let raw_state = dispatch_property_i32(&app, "PlayerState").unwrap_or(0);
    let position = dispatch_property_i32(&app, "PlayerPosition")
        .unwrap_or(0)
        .max(0) as f64;
    let volume = dispatch_property_i32(&app, "SoundVolume")
        .unwrap_or(0)
        .clamp(0, 100) as i64;
    let mut shuffle = false;
    let mut repeat = false;
    if let Some(playlist) = dispatch_property_dispatch(&app, "CurrentPlaylist") {
        shuffle = dispatch_property_bool(&playlist, "Shuffle").unwrap_or(false);
        repeat = dispatch_property_i32(&playlist, "SongRepeat").unwrap_or(0) != 0;
    }
    let state = if raw_state == 1 {
        1
    } else if raw_state == 0 && position != 0. {
        2
    } else {
        0
    };
    let mut snapshot = Snapshot {
        active: true,
        state,
        position,
        volume,
        shuffle,
        repeat,
        ..Snapshot::default()
    };
    if state != 0
        && let Some(track) = dispatch_property_dispatch(&app, "CurrentTrack")
    {
        let track_id = dispatch_property_i32(&track, "TrackID").unwrap_or(-1);
        snapshot.rating = i64::from(dispatch_property_i32(&track, "Rating").unwrap_or(0) / 20);
        snapshot.title = dispatch_property_string(&track, "Name").unwrap_or_default();
        snapshot.album = dispatch_property_string(&track, "Album").unwrap_or_default();
        snapshot.artist = dispatch_property_string(&track, "Artist").unwrap_or_default();
        snapshot.genre = dispatch_property_string(&track, "Genre").unwrap_or_default();
        snapshot.duration = f64::from(
            dispatch_property_i32(&track, "Duration")
                .unwrap_or(0)
                .max(0),
        );
        snapshot.number = i64::from(dispatch_property_i32(&track, "TrackNumber").unwrap_or(0));
        snapshot.year = i64::from(dispatch_property_i32(&track, "Year").unwrap_or(0));
        snapshot.file = dispatch_property_string(&track, "Location").unwrap_or_default();
        snapshot.track_key = if snapshot.file.is_empty() {
            format!("itunes:{track_id}")
        } else {
            snapshot.file.clone()
        };
    }
    snapshot.progress = if snapshot.duration > 0. {
        (snapshot.position * 100. / snapshot.duration).clamp(0., 100.)
    } else {
        0.
    };
    snapshot
}

fn itunes_playlist_for_track(app: &IDispatch) -> Option<IDispatch> {
    let track = dispatch_property_dispatch(app, "CurrentTrack")?;
    dispatch_property_dispatch(&track, "Playlist")
}

fn itunes_command(command: Command) -> Result<()> {
    let Some(app) = itunes_app() else {
        return Ok(());
    };
    match command {
        Command::Play => {
            let _ = dispatch_method(&app, "Play");
        }
        Command::Pause => {
            let _ = dispatch_method(&app, "Pause");
        }
        Command::TogglePlay => {
            let playing = dispatch_property_i32(&app, "PlayerState").unwrap_or(0) == 1;
            let _ = dispatch_method(&app, if playing { "Pause" } else { "Play" });
        }
        Command::Stop => {
            let _ = dispatch_method(&app, "Stop");
        }
        Command::Next => {
            let _ = dispatch_method(&app, "NextTrack");
        }
        Command::Previous => {
            let _ = dispatch_method(&app, "PreviousTrack");
        }
        Command::SetPosition { value, relative } => {
            let current = f64::from(dispatch_property_i32(&app, "PlayerPosition").unwrap_or(0));
            let duration = dispatch_property_dispatch(&app, "CurrentTrack")
                .and_then(|track| dispatch_property_i32(&track, "Duration"))
                .unwrap_or(0)
                .max(0) as f64;
            let target = seek_target(duration, current, value, relative)
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
            let _ = dispatch_put_i32(&app, "PlayerPosition", target);
        }
        Command::SetRating(rating) => {
            if (0..=5).contains(&rating)
                && let Some(track) = dispatch_property_dispatch(&app, "CurrentTrack")
            {
                let _ = dispatch_put_i32(&track, "Rating", rating * 20);
            }
        }
        Command::SetVolume { value, relative } => {
            let current = i64::from(dispatch_property_i32(&app, "SoundVolume").unwrap_or(0));
            let volume = if relative {
                i64::from(value) + current
            } else {
                i64::from(value)
            }
            .clamp(0, 100);
            let _ = dispatch_put_i32(&app, "SoundVolume", volume as i32);
        }
        Command::SetShuffle(mode) => {
            if let Some(playlist) = itunes_playlist_for_track(&app) {
                let current = dispatch_property_bool(&playlist, "Shuffle").unwrap_or(false);
                if let Some(next) = switch_value(mode, current) {
                    let _ = dispatch_put_bool(&playlist, "Shuffle", next);
                }
            }
        }
        Command::SetRepeat(mode) => {
            if let Some(playlist) = itunes_playlist_for_track(&app) {
                let current = dispatch_property_i32(&playlist, "SongRepeat").unwrap_or(0) != 0;
                if let Some(next) = switch_value(mode, current) {
                    let _ = dispatch_put_i32(&playlist, "SongRepeat", i32::from(next));
                }
            }
        }
        Command::ClosePlayer => {
            let _ = dispatch_method(&app, "Quit");
            reset_itunes_app();
        }
        Command::OpenPlayer | Command::TogglePlayer => {}
    }
    invalidate_player_snapshot(PlayerKind::Itunes);
    Ok(())
}

fn fetch_itunes_cover(track_key: &str) -> Option<String> {
    let app = itunes_app()?;
    let track = dispatch_property_dispatch(&app, "CurrentTrack")?;
    let artwork_collection = dispatch_property_dispatch(&track, "Artwork")?;
    let count = dispatch_property_i32(&artwork_collection, "Count").unwrap_or(0);
    if count <= 0 {
        return None;
    }
    let mut item = dispatch_method_i32(&artwork_collection, "Item", 1)?;
    let artwork = variant_dispatch(&mut item)?;
    let directory = cover_directory()?;
    std::fs::create_dir_all(&directory).ok()?;
    let path = directory.join(format!("itunes-{:016x}.jpg", fnv1a(track_key.as_bytes())));
    if dispatch_method_bstr(&artwork, "SaveArtworkToFile", &path.to_string_lossy())
        && path.is_file()
    {
        return Some(path.to_string_lossy().into_owned());
    }
    None
}

fn wmp_player() -> Option<IWMPPlayer4> {
    WMP_PLAYER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            let player: IWMPPlayer4 =
                // SAFETY: the class and interface identifiers are fixed Windows Media Player automation identifiers.
                unsafe { CoCreateInstance(&WindowsMediaPlayer, None, CLSCTX_ALL) }.ok()?;
            *slot = Some(player);
        }
        slot.clone()
    })
}

fn reset_wmp_player() {
    WMP_PLAYER.with(|slot| *slot.borrow_mut() = None);
}

fn wmp_play_state(player: &IWMPPlayer4) -> Option<WMPPlayState> {
    let mut state = WMPPlayState::default();
    // SAFETY: the player interface is live and state points to writable storage.
    unsafe { player.playState(&mut state) }.ok()?;
    Some(state)
}

fn wmp_controls(player: &IWMPPlayer4) -> Option<IWMPControls> {
    // SAFETY: the player interface is live.
    unsafe { player.controls() }.ok()
}

fn wmp_settings(player: &IWMPPlayer4) -> Option<IWMPSettings> {
    // SAFETY: the player interface is live.
    unsafe { player.settings() }.ok()
}

fn wmp_current_media(player: &IWMPPlayer4) -> Option<IWMPMedia> {
    // SAFETY: the player interface is live.
    unsafe { player.currentMedia() }.ok()
}

fn wmp_media_string(media: &IWMPMedia, name: &str) -> String {
    let mut value = BSTR::new();
    // SAFETY: the media interface is live and value points to writable BSTR storage.
    let status = unsafe { media.getItemInfo(&BSTR::from(name), &mut value) };
    if status.is_ok() {
        String::from_utf16_lossy(&value)
    } else {
        String::new()
    }
}

fn wmp_media_source(media: &IWMPMedia) -> String {
    let mut value = BSTR::new();
    // SAFETY: the media interface is live and value points to writable BSTR storage.
    let status = unsafe { media.sourceURL(&mut value) };
    if status.is_ok() {
        String::from_utf16_lossy(&value)
    } else {
        String::new()
    }
}

fn wmp_media_duration(media: &IWMPMedia) -> f64 {
    let mut duration: f64 = 0.0;
    // SAFETY: the media interface is live and duration points to writable storage.
    unsafe { media.duration(&mut duration) }.ok();
    wmp_seconds(duration)
}

fn wmp_seconds(value: f64) -> f64 {
    value.max(0.).trunc().min(f64::from(u32::MAX))
}

fn wmp_rating(raw: &str) -> i64 {
    let rating = raw.trim().parse::<i64>().unwrap_or(0);
    if rating > 75 {
        5
    } else if rating > 50 {
        4
    } else if rating > 25 {
        3
    } else if rating > 1 {
        2
    } else {
        rating.clamp(0, 1)
    }
}

fn wmp_rating_value(rating: i32) -> &'static str {
    match rating {
        0 => "0",
        1 => "1",
        2 => "25",
        3 => "50",
        4 => "75",
        _ => "99",
    }
}

fn wmp_snapshot() -> Snapshot {
    if find_window("WMPlayerApp", None).is_none() {
        reset_wmp_player();
        return Snapshot::default();
    }
    let Some(player) = wmp_player() else {
        return Snapshot::default();
    };
    let play_state = wmp_play_state(&player).unwrap_or_default();
    let state = if play_state == wmppsPlaying {
        1
    } else if play_state == wmppsPaused {
        2
    } else {
        0
    };
    let volume = wmp_settings(&player)
        .and_then(|settings| {
            let mut volume = 0;
            // SAFETY: the settings interface is live and volume points to writable storage.
            unsafe { settings.volume(&mut volume) }.ok()?;
            Some(volume)
        })
        .unwrap_or(0)
        .clamp(0, 100) as i64;
    let position = if state != 0 {
        wmp_controls(&player)
            .and_then(|controls| {
                let mut position: f64 = 0.0;
                // SAFETY: the controls interface is live and position points to writable storage.
                unsafe { controls.currentPosition(&mut position) }.ok()?;
                Some(wmp_seconds(position))
            })
            .unwrap_or(0.)
    } else {
        0.
    };
    let mut snapshot = Snapshot {
        active: true,
        state,
        position,
        volume,
        ..Snapshot::default()
    };
    if let Some(media) = wmp_current_media(&player) {
        snapshot.title = wmp_media_string(&media, "Title");
        snapshot.artist = wmp_media_string(&media, "Artist");
        snapshot.album = wmp_media_string(&media, "Album");
        snapshot.genre = wmp_media_string(&media, "Genre");
        snapshot.rating = wmp_rating(&wmp_media_string(&media, "UserRating"));
        snapshot.number = wmp_media_string(&media, "WM/TrackNumber")
            .parse()
            .unwrap_or(0);
        snapshot.year = wmp_media_string(&media, "WM/Year").parse().unwrap_or(0);
        snapshot.duration = wmp_media_duration(&media);
        snapshot.file = wmp_media_source(&media);
        let collection = wmp_media_string(&media, "WM/WMCollectionID");
        if !collection.is_empty()
            && let Some(folder) = Path::new(&snapshot.file).parent()
        {
            let cover = folder.join(format!("AlbumArt_{collection}_Large.jpg"));
            if cover.is_file() {
                snapshot.cover = cover.to_string_lossy().into_owned();
            }
        }
        snapshot.track_key = if snapshot.file.is_empty() {
            format!(
                "{}\u{1f}{}\u{1f}{}",
                snapshot.title, snapshot.artist, snapshot.album
            )
        } else {
            snapshot.file.clone()
        };
    }
    snapshot.progress = if snapshot.duration > 0. {
        (snapshot.position * 100. / snapshot.duration).clamp(0., 100.)
    } else {
        0.
    };
    snapshot
}

fn wmp_command(command: Command) -> Result<()> {
    if find_window("WMPlayerApp", None).is_none() {
        return Ok(());
    }
    let Some(player) = wmp_player() else {
        return Ok(());
    };
    let controls = wmp_controls(&player);
    let settings = wmp_settings(&player);
    match command {
        Command::Play => {
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.play() }.ok();
            }
        }
        Command::Pause => {
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.pause() }.ok();
            }
        }
        Command::TogglePlay => {
            if let Some(controls) = &controls {
                let playing = wmp_play_state(&player).unwrap_or_default() == wmppsPlaying;
                // SAFETY: the controls interface is live.
                unsafe {
                    if playing {
                        controls.pause()
                    } else {
                        controls.play()
                    }
                }
                .ok();
            }
        }
        Command::Stop => {
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.stop() }.ok();
            }
        }
        Command::Next => {
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.next() }.ok();
            }
        }
        Command::Previous => {
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.previous() }.ok();
            }
        }
        Command::SetPosition { value, relative } => {
            let current = controls
                .as_ref()
                .and_then(|controls| {
                    let mut position: f64 = 0.0;
                    // SAFETY: the controls interface is live and position points to writable storage.
                    unsafe { controls.currentPosition(&mut position) }.ok()?;
                    Some(wmp_seconds(position))
                })
                .unwrap_or(0.);
            let duration = wmp_current_media(&player)
                .map(|media| wmp_media_duration(&media))
                .unwrap_or(0.);
            let target = seek_target(duration, current, value, relative)
                .clamp(f64::from(i32::MIN), f64::from(i32::MAX));
            if let Some(controls) = &controls {
                // SAFETY: the controls interface is live.
                unsafe { controls.SetcurrentPosition(target) }.ok();
            }
        }
        Command::SetRating(rating) => {
            if (0..=5).contains(&rating)
                && wmp_play_state(&player).unwrap_or_default() != WMPPlayState(1)
                && let Some(media) = wmp_current_media(&player)
            {
                // SAFETY: the media interface is live and both strings are valid BSTR values.
                unsafe {
                    media.setItemInfo(
                        &BSTR::from("UserRating"),
                        &BSTR::from(wmp_rating_value(rating)),
                    )
                }
                .ok();
            }
        }
        Command::SetVolume { value, relative } => {
            let current = wmp_snapshot().volume;
            let volume = if relative {
                i64::from(value) + current
            } else {
                i64::from(value)
            }
            .clamp(0, 100) as i32;
            if let Some(settings) = &settings {
                // SAFETY: the settings interface is live.
                unsafe { settings.Setvolume(volume) }.ok();
            }
        }
        Command::SetShuffle(_) | Command::SetRepeat(_) => {}
        Command::ClosePlayer => {
            if let Some(hwnd) = find_window("WMPlayerApp", None) {
                send_player_message(hwnd, WM_CLOSE, 0, 0);
                reset_wmp_player();
            }
        }
        Command::OpenPlayer | Command::TogglePlayer => {}
    }
    invalidate_player_snapshot(PlayerKind::Wmp);
    Ok(())
}

enum LyricsEntry {
    Pending(Instant),
    Ready(String),
    Failed(Instant),
}

fn lyrics_for(service: &MediaService, track_key: &str, title: &str, artist: &str) -> String {
    let cache = service.lyrics.clone();
    let Ok(mut guard) = cache.lock() else {
        return String::new();
    };
    if let Some(entry) = guard.get(track_key) {
        match entry {
            LyricsEntry::Ready(value) => return value.clone(),
            LyricsEntry::Pending(at) if at.elapsed() < Duration::from_secs(15) => {
                return String::new();
            }
            LyricsEntry::Failed(at) if at.elapsed() < Duration::from_secs(30) => {
                return String::new();
            }
            LyricsEntry::Pending(_) | LyricsEntry::Failed(_) => {}
        }
    }
    if title.is_empty() && artist.is_empty() {
        guard.insert(track_key.to_owned(), LyricsEntry::Failed(Instant::now()));
        return String::new();
    }
    guard.insert(track_key.to_owned(), LyricsEntry::Pending(Instant::now()));
    drop(guard);
    let key = track_key.to_owned();
    let title = title.to_owned();
    let artist = artist.to_owned();
    thread::spawn(move || {
        let entry = fetch_lyrics_network(&title, &artist)
            .map_or_else(|| LyricsEntry::Failed(Instant::now()), LyricsEntry::Ready);
        if let Ok(mut guard) = cache.lock() {
            if guard.len() > 128 {
                guard.clear();
            }
            guard.insert(key, entry);
        }
    });
    String::new()
}

fn fetch_lyrics_network(title: &str, artist: &str) -> Option<String> {
    let url = format!(
        "{LYRICS_URL}{}&artista={}",
        encode_url(title),
        encode_url(artist)
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .user_agent("Rainmeter NowPlaying.dll")
        .build()
        .into();
    let mut response = agent.get(&url).call().ok()?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(LYRICS_LIMIT)
        .read_to_vec()
        .ok()?;
    if bytes.len() < 100 {
        return None;
    }
    let body = String::from_utf8_lossy(&bytes);
    parse_lyrics_html(&body)
}

fn parse_lyrics_html(body: &str) -> Option<String> {
    let marker = body.find("\"letra-cnt\"")?;
    let paragraph = body.get(marker..)?.find("<p>")? + marker;
    let rest = body.get(paragraph + 6..)?;
    let end = rest.find("</div>")?;
    if end < 9 {
        return None;
    }
    let lyrics = html_escape::decode_html_entities(&rest[..end - 9]);
    Some(lyrics.replace("<br/>", "\n").replace("</p><p>", "\n\n"))
}

fn encode_url(value: &str) -> String {
    const RESERVED: &str = " !*'();:@&=+$,/?#[]";
    let mut encoded = String::new();
    for ch in value.chars() {
        if ch.is_ascii() && !RESERVED.contains(ch) {
            encoded.push(ch);
            continue;
        }
        let mut buffer = [0u8; 4];
        for byte in ch.encode_utf8(&mut buffer).as_bytes() {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}

fn snapshot(now: DateTime<Local>) -> Snapshot {
    if let Some(value) = SNAPSHOT.with_borrow(|slot| {
        slot.as_ref()
            .filter(|(at, _)| at.elapsed() < SNAPSHOT_TTL)
            .map(|(_, value)| value.clone())
    }) {
        return value;
    }
    let next = fetch_snapshot(now);
    SNAPSHOT.set(Some((Instant::now(), next.clone())));
    next
}

fn invalidate_snapshot() {
    SNAPSHOT.set(None);
}

fn fetch_snapshot(now: DateTime<Local>) -> Snapshot {
    let _com = Com::enter().ok();
    let Ok(manager) =
        GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(smtc_await)
    else {
        return Snapshot::default();
    };
    let Ok(session) = manager.GetCurrentSession() else {
        return Snapshot::default();
    };
    let Ok(properties) = session.TryGetMediaPropertiesAsync().and_then(smtc_await) else {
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
    let number = i64::from(properties.TrackNumber().unwrap_or(0).max(0));
    let rate = playback
        .PlaybackRate()
        .ok()
        .and_then(|value| value.Value().ok())
        .filter(|value| value.is_finite())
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
    let track_key = smtc_track_key(&source, &title, &artist, &album, number);
    Snapshot {
        active,
        state,
        title,
        artist,
        album,
        genre,
        number,
        year: 0,
        file: String::new(),
        duration,
        position,
        progress,
        rating: 0,
        volume: 0,
        repeat,
        shuffle,
        cover: String::new(),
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
    let updated = timeline.LastUpdatedTime().ok().map(|value| value.ticks());
    let now = WindowsDateTime::from_unix_millis(now.timestamp_millis()).ticks();
    smtc_timeline_seconds(start, end, position, updated, now, state, rate)
}

fn smtc_timeline_seconds(
    start: i64,
    end: i64,
    position: i64,
    updated: Option<i64>,
    now: i64,
    state: i64,
    rate: f64,
) -> (f64, f64) {
    let duration = smtc_seconds(end as f64 - start as f64);
    let mut position = position as f64 - start as f64;
    if state == 1
        && duration > 0.
        && let Some(updated) = updated.filter(|value| *value > 0)
    {
        position += (now as f64 - updated as f64).max(0.) * rate;
    }
    let mut position = smtc_seconds(position);
    if duration > 0. {
        position = position.min(duration);
    }
    (duration, position)
}

fn smtc_seconds(ticks: f64) -> f64 {
    (ticks / TICKS_PER_SECOND)
        .clamp(0., f64::from(u32::MAX))
        .trunc()
}

fn smtc_track_key(source: &str, title: &str, artist: &str, album: &str, number: i64) -> String {
    format!("{source}\u{1f}{title}\u{1f}{artist}\u{1f}{album}\u{1f}{number}")
}

fn smtc_initialized(session: &GlobalSystemMediaTransportControlsSession) -> bool {
    session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.PlaybackStatus().ok())
        .is_some_and(|status| status != PlaybackStatus::Closed)
}

fn smtc_can(
    session: &GlobalSystemMediaTransportControlsSession,
    enabled: fn(
        &GlobalSystemMediaTransportControlsSessionPlaybackControls,
    ) -> windows::core::Result<bool>,
) -> bool {
    session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.Controls().ok())
        .and_then(|controls| enabled(&controls).ok())
        .unwrap_or(false)
}

fn smtc_await<T>(operation: IAsyncOperation<T>) -> windows::core::Result<T>
where
    T: windows::core::RuntimeType + 'static,
{
    let deadline = Instant::now() + SMTC_AWAIT_TIMEOUT;
    loop {
        let status = operation.Status()?;
        if status == AsyncStatus::Completed {
            return operation.GetResults();
        }
        if status == AsyncStatus::Canceled {
            return Err(windows::core::Error::from_hresult(E_ABORT));
        }
        if status == AsyncStatus::Error {
            let code = operation.ErrorCode()?;
            return Err(windows::core::Error::from_hresult(code));
        }
        if status != AsyncStatus::Started {
            return Err(windows::core::Error::from_hresult(E_UNEXPECTED));
        }
        if Instant::now() >= deadline {
            let _ = operation.Cancel();
            return Err(windows::core::Error::from_hresult(RPC_E_TIMEOUT));
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn fetch_cover(track_key: &str) -> Option<String> {
    let _com = Com::enter().ok();
    let manager =
        smtc_await(GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?).ok()?;
    let session = manager.GetCurrentSession().ok()?;
    let properties = smtc_await(session.TryGetMediaPropertiesAsync().ok()?).ok()?;
    let source = session
        .SourceAppUserModelId()
        .map(|value| value.to_string_lossy())
        .unwrap_or_default();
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
    let number = i64::from(properties.TrackNumber().unwrap_or(0).max(0));
    if smtc_track_key(&source, &title, &artist, &album, number) != track_key {
        return None;
    }
    let thumbnail = properties.Thumbnail().ok()?;
    let stream = smtc_await(thumbnail.OpenReadAsync().ok()?).ok()?;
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
        let loaded = smtc_await(reader.LoadAsync(requested).ok()?).ok()?;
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

fn set_position(
    session: &GlobalSystemMediaTransportControlsSession,
    value: f64,
    relative: bool,
) -> Result<()> {
    if !value.is_finite() || !smtc_can(session, |controls| controls.IsPlaybackPositionEnabled()) {
        return Ok(());
    }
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
        .filter(|value| value.is_finite())
        .unwrap_or(1.);
    let (duration, current) = timeline(session.clone(), Local::now(), state, rate);
    let mut target = (value * duration / 100.).trunc();
    if relative {
        target += current;
    }
    let target = target.clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
    let Ok(timeline) = session.GetTimelineProperties() else {
        return Ok(());
    };
    let start = timeline.StartTime().map(|value| value.ticks()).unwrap_or(0);
    let minimum = timeline
        .MinSeekTime()
        .map(|value| value.ticks())
        .unwrap_or(0);
    let maximum = timeline
        .MaxSeekTime()
        .map(|value| value.ticks())
        .unwrap_or_else(|_| timeline.EndTime().map(|value| value.ticks()).unwrap_or(0));
    if maximum < minimum {
        return Ok(());
    }
    let offset = i64::from(target).saturating_mul(TICKS_PER_SECOND as i64);
    let requested = start.saturating_add(offset);
    let ticks = requested.clamp(minimum, maximum);
    let _ = smtc_await(session.TryChangePlaybackPositionAsync(ticks)?)?;
    Ok(())
}

fn set_shuffle(session: &GlobalSystemMediaTransportControlsSession, mode: i32) -> Result<()> {
    if !smtc_can(session, |controls| controls.IsShuffleEnabled()) {
        return Ok(());
    }
    let current = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.IsShuffleActive().ok())
        .and_then(|value| value.Value().ok())
        .unwrap_or(false);
    let Some(next) = switch_value(mode, current) else {
        return Ok(());
    };
    let _ = smtc_await(session.TryChangeShuffleActiveAsync(next)?)?;
    Ok(())
}

fn seek_target(duration: f64, current: f64, value: f64, relative: bool) -> f64 {
    let mut position = (value * duration / 100.).trunc();
    if relative {
        position += current.trunc();
    }
    position
}

fn set_repeat(session: &GlobalSystemMediaTransportControlsSession, mode: i32) -> Result<()> {
    if !smtc_can(session, |controls| controls.IsRepeatEnabled()) {
        return Ok(());
    }
    let current = session
        .GetPlaybackInfo()
        .ok()
        .and_then(|playback| playback.AutoRepeatMode().ok())
        .and_then(|value| value.Value().ok())
        .unwrap_or(MediaPlaybackAutoRepeatMode::None);
    let Some(next) = switch_value(mode, current != MediaPlaybackAutoRepeatMode::None) else {
        return Ok(());
    };
    let next = if next {
        MediaPlaybackAutoRepeatMode::List
    } else {
        MediaPlaybackAutoRepeatMode::None
    };
    let _ = smtc_await(session.TryChangeAutoRepeatModeAsync(next)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::{
        Foundation::{HINSTANCE, LRESULT},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, UnregisterClassW,
            WNDCLASSW, WS_POPUP,
        },
    };

    struct FakeWinamp {
        filename: Vec<u16>,
        title: Vec<u16>,
        playing: isize,
        position_ms: isize,
        duration_s: isize,
        volume: isize,
        rating: isize,
        shuffle: isize,
        repeat: isize,
        commands: Vec<usize>,
        jump_ms: Option<isize>,
        set_volume: Option<isize>,
        set_rating: Option<isize>,
        set_shuffle: Option<isize>,
        set_repeat: Option<isize>,
        closed: bool,
    }

    impl Default for FakeWinamp {
        fn default() -> Self {
            Self {
                filename: vec![0; 260],
                title: vec![0; 260],
                playing: 0,
                position_ms: 0,
                duration_s: 0,
                volume: 0,
                rating: 0,
                shuffle: 0,
                repeat: 0,
                commands: Vec::new(),
                jump_ms: None,
                set_volume: None,
                set_rating: None,
                set_shuffle: None,
                set_repeat: None,
                closed: false,
            }
        }
    }

    static FAKE_WINAMP: OnceLock<Mutex<FakeWinamp>> = OnceLock::new();

    fn fake_state() -> &'static Mutex<FakeWinamp> {
        FAKE_WINAMP.get_or_init(|| Mutex::new(FakeWinamp::default()))
    }

    fn set_wide_field(field: &mut [u16], value: &str) {
        field.fill(0);
        let data = wide(value);
        let len = data.len().min(field.len());
        field[..len].copy_from_slice(&data[..len]);
        if len == field.len() {
            field[len - 1] = 0;
        }
    }

    unsafe extern "system" fn fake_winamp_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_WA_IPC {
            let mut state = fake_state().lock().unwrap();
            let result = match lparam.0 as usize {
                IPC_ISPLAYING => state.playing,
                IPC_GETOUTPUTTIME => {
                    if wparam.0 == 0 {
                        state.position_ms
                    } else {
                        state.duration_s
                    }
                }
                IPC_SETVOLUME => {
                    if wparam.0 as isize == -666 {
                        state.volume
                    } else {
                        let value = wparam.0 as isize;
                        state.set_volume = Some(value);
                        state.volume = value;
                        0
                    }
                }
                IPC_JUMPTOTIME => {
                    let value = wparam.0 as isize;
                    state.jump_ms = Some(value);
                    state.position_ms = value;
                    0
                }
                IPC_SETRATING => {
                    let value = wparam.0 as isize;
                    state.set_rating = Some(value);
                    state.rating = value;
                    0
                }
                IPC_SET_SHUFFLE => {
                    let value = wparam.0 as isize;
                    state.set_shuffle = Some(value);
                    state.shuffle = value;
                    0
                }
                IPC_SET_REPEAT => {
                    let value = wparam.0 as isize;
                    state.set_repeat = Some(value);
                    state.repeat = value;
                    0
                }
                IPC_GETLISTPOS => 0,
                IPC_GETPLAYLISTFILE | IPC_GET_PLAYING_FILENAME => state.filename.as_ptr() as isize,
                IPC_GETPLAYLISTTITLE | IPC_GET_PLAYING_TITLE => state.title.as_ptr() as isize,
                IPC_GET_SHUFFLE => state.shuffle,
                IPC_GET_REPEAT => state.repeat,
                IPC_GETRATING => state.rating,
                _ => 0,
            };
            return LRESULT(result);
        }
        if msg == WM_COMMAND {
            fake_state().lock().unwrap().commands.push(wparam.0);
            return LRESULT(0);
        }
        if msg == WM_CLOSE {
            fake_state().lock().unwrap().closed = true;
            return LRESULT(0);
        }
        // SAFETY: unhandled messages are forwarded for a live window created by this test.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    struct FakeWindow {
        hwnd: HWND,
        instance: HINSTANCE,
        class: Vec<u16>,
        registered: bool,
    }

    impl FakeWindow {
        fn create() -> Result<Self> {
            let class = wide("Winamp v1.x");
            // SAFETY: requests the module handle for the current executable.
            let module = unsafe { GetModuleHandleW(PCWSTR::null())? };
            let instance = HINSTANCE::from(module);
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(fake_winamp_proc),
                hInstance: instance,
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            // SAFETY: the class name and window procedure remain valid for the process lifetime.
            let atom = unsafe { RegisterClassW(&window_class) };
            // SAFETY: the class is registered and the window is destroyed in `Drop`.
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    PCWSTR(class.as_ptr()),
                    PCWSTR::null(),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                )?
            };
            Ok(Self {
                hwnd,
                instance,
                class,
                registered: atom != 0,
            })
        }
    }

    impl Drop for FakeWindow {
        fn drop(&mut self) {
            // SAFETY: this test owns the window and class created in `create`.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                if self.registered {
                    let _ = UnregisterClassW(PCWSTR(self.class.as_ptr()), Some(self.instance));
                }
            }
        }
    }

    #[test]
    fn player_names_accept_windows_aliases_and_parent_measures() {
        assert_eq!(Player::parse(None), Player::Wlm);
        assert_eq!(Player::parse(Some("Windows")), Player::Windows);
        assert_eq!(Player::parse(Some("spotify")), Player::Windows);
        assert_eq!(
            Player::parse(Some("[MeasurePlayer]")),
            Player::Parent("MeasurePlayer".into())
        );
        assert_eq!(Player::parse(Some("Winamp")), Player::Winamp);
        assert_eq!(Player::parse(Some("MediaMonkey")), Player::MediaMonkey);
        assert_eq!(Player::parse(Some("AIMP")), Player::Aimp);
        assert_eq!(Player::parse(Some("CAD")), Player::Cad);
        assert_eq!(Player::parse(Some("foobar2000")), Player::Foobar2000);
        assert_eq!(Player::parse(Some("iTunes")), Player::Itunes);
        assert_eq!(Player::parse(Some("WMP")), Player::Wmp);
        assert_eq!(Player::parse(Some("WLM")), Player::Wlm);
        assert_eq!(Player::parse(Some("unknown")), Player::Wlm);
    }

    #[test]
    fn player_types_and_commands_match_upstream_parsing() -> Result<()> {
        assert_eq!(PlayerType::parse("title", "NowPlaying"), PlayerType::Title);
        assert_eq!(
            PlayerType::parse("PROGRESS", "NowPlaying"),
            PlayerType::Progress
        );
        assert_eq!(PlayerType::parse("", "NowPlaying"), PlayerType::None);
        assert_eq!(PlayerType::parse("invalid", "NowPlaying"), PlayerType::None);
        assert_eq!(
            Command::parse_measure("playpause"),
            Some(Command::TogglePlay)
        );
        assert_eq!(Command::parse_measure("Next"), Some(Command::Next));
        assert_eq!(
            Command::parse_measure("OpenPlayer"),
            Some(Command::OpenPlayer)
        );
        assert_eq!(
            Command::parse_measure("ClosePlayer"),
            Some(Command::ClosePlayer)
        );
        assert_eq!(
            Command::parse_measure("TogglePlayer"),
            Some(Command::TogglePlayer)
        );
        assert_eq!(Command::parse_measure("NextTrack"), None);
        assert_eq!(Command::parse_measure("Play extra"), None);
        assert_eq!(Command::parse_measure("Play "), None);
        assert_eq!(
            Command::parse_measure("SetPosition +5"),
            Some(Command::SetPosition {
                value: 5.,
                relative: true
            })
        );
        assert_eq!(
            Command::parse_measure("SetPosition 50%"),
            Some(Command::SetPosition {
                value: 50.,
                relative: false
            })
        );
        assert_eq!(
            Command::parse_measure("SetPosition  +5"),
            Some(Command::SetPosition {
                value: 5.,
                relative: false
            })
        );
        assert_eq!(
            Command::parse_measure("SetPosition foo"),
            Some(Command::SetPosition {
                value: 0.,
                relative: false
            })
        );
        assert_eq!(
            Command::parse_measure("SetRating 4.9"),
            Some(Command::SetRating(4))
        );
        assert_eq!(
            Command::parse_measure("SetVolume +10"),
            Some(Command::SetVolume {
                value: 10,
                relative: true
            })
        );
        assert_eq!(
            Command::parse_measure("SetShuffle -1"),
            Some(Command::SetShuffle(-1))
        );
        assert_eq!(
            Command::parse_measure("SetShuffl 1"),
            Some(Command::SetShuffle(1))
        );
        assert_eq!(
            Command::parse_measure("SetShuffle 2"),
            Some(Command::SetShuffle(2))
        );
        assert_eq!(
            Command::parse_measure("SetRepeat 1"),
            Some(Command::SetRepeat(1))
        );
        assert_eq!(Command::parse_measure("SetPosition"), None);
        assert_eq!(Command::parse_measure("SetRating"), None);
        assert_eq!(Command::parse_measure("SetVolume"), None);
        assert_eq!(Command::parse_measure("SetShuffle"), None);
        assert_eq!(Command::parse_measure("SetRepeat"), None);
        assert_eq!(Command::parse_bang("toggleplay"), Some(Command::TogglePlay));
        assert_eq!(
            Command::parse_bang("setposition (2+3)"),
            Some(Command::SetPosition {
                value: 5.,
                relative: false
            })
        );
        assert_eq!(
            Command::parse_bang("setposition - (2+3)"),
            Some(Command::SetPosition {
                value: -5.,
                relative: true
            })
        );
        assert_eq!(Command::parse_bang("setposition 50abc"), None);
        assert_eq!(Command::parse_bang("setposition --5"), None);
        assert_eq!(Command::parse_bang("setposition  "), None);
        assert_eq!(Command::parse_bang("setposition +"), None);
        assert_eq!(
            Command::parse_bang("setrating 4.9"),
            Some(Command::SetRating(4))
        );
        assert_eq!(
            Command::parse_bang("setshuffle 2"),
            Some(Command::SetShuffle(2))
        );
        Ok(())
    }

    #[test]
    fn omitted_player_type_defaults_to_none() -> Result<()> {
        let opts = Options::from([("measure".into(), "NowPlaying".into())]);
        assert_eq!(
            NowPlaying::parse(&opts, "NowPlaying")?.kind,
            PlayerType::None
        );
        Ok(())
    }

    #[test]
    fn invalid_commands_are_ignored() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Winamp".into()),
            ("playertype".into(), "Title".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
        nowplaying.command("Play extra", false)?;
        nowplaying.command("SetPosition", false)?;
        nowplaying.command("Unknown", false)?;
        nowplaying.bang_command("setposition 50abc", false)?;
        nowplaying.bang_command("setposition +", false)?;
        Ok(())
    }

    #[test]
    fn command_logs_use_the_measure_name_as_source() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Winamp".into()),
            ("playertype".into(), "invalid".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "nowplaying-source-test")?;
        nowplaying.command("Unknown", false)?;
        nowplaying.bang_command("setposition 50abc", false)?;
        let entries = crate::debug::test_log_entries();
        for message in [
            "PlayerType=invalid is not valid",
            "Invalid !CommandMeasure",
            "Invalid numeric bang argument",
        ] {
            assert!(
                entries
                    .iter()
                    .any(|(source, logged)| source == "nowplaying-source-test" && logged == message),
                "missing {message}"
            );
        }
        Ok(())
    }

    #[test]
    fn player_path_is_stored_and_open_player_requires_launch_permission() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Winamp".into()),
            ("playertype".into(), "Title".into()),
            ("playerpath".into(), r"C:\Tools\Winamp\winamp.exe".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
        assert_eq!(
            nowplaying.player_path.as_deref(),
            Some(std::path::Path::new(r"C:\Tools\Winamp\winamp.exe"))
        );
        nowplaying.command("OpenPlayer", false)?;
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
    fn background_readings_publish_changes_before_update_and_track_actions() -> Result<()> {
        use crate::measure::{Clock, Measures};
        let ini = crate::ini::Ini::parse(b"[Song]\nMeasure=NowPlaying\nPlayerName=Windows\nPlayerType=Title\nDynamicVariables=1\nOnChangeAction=change\nOnUpdateAction=update\nTrackChangeAction=track")?;
        let mut measures = Measures::parse(&ini)?;
        measures.background_updates = true;
        let clock = Clock {
            now: Local::now(),
            locale: chrono::Locale::en_US,
        };
        for (title, expected) in [
            ("first", vec!["update", "track"]),
            ("first", vec!["update"]),
            ("second", vec!["change", "update", "track"]),
        ] {
            assert!(measures.update(&ini, clock, None)?.is_none());
            let job = measures.media_jobs().pop().unwrap();
            let result = Snapshot {
                active: true,
                title: title.into(),
                track_key: title.into(),
                ..Default::default()
            };
            let updates = measures.receive_media(&ini, &job, Ok(result))?;
            assert_eq!(measures.values["song"].text.as_deref(), Some(title));
            assert_eq!(updates[0].actions, expected);
        }
        Ok(())
    }

    #[test]
    fn track_changes_fire_once_per_new_track() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Windows".into()),
            ("playertype".into(), "Title".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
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
    fn parent_player_reference_resolves_to_direct_player_kind() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "[MeasurePlayer]".into()),
            ("playertype".into(), "Title".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
        assert_eq!(nowplaying.effective_kind(), None);
        let parents = HashMap::from([("measureplayer".into(), PlayerKind::Winamp)]);
        nowplaying.resolve_parent(&parents);
        assert_eq!(nowplaying.effective_kind(), Some(PlayerKind::Winamp));
        Ok(())
    }

    #[test]
    fn unresolved_parent_returns_no_string_value() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "[MissingParent]".into()),
            ("playertype".into(), "Duration".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
        let mut text = Some("stale".into());
        assert_eq!(nowplaying.read(Local::now(), false, &mut text)?, (0., 1.));
        assert_eq!(text, None);
        Ok(())
    }

    #[test]
    fn wmp_seconds_truncate_to_unsigned_seconds() {
        assert_eq!(wmp_seconds(65.99), 65.);
        assert_eq!(wmp_seconds(-1.), 0.);
        assert_eq!(wmp_seconds(5e9), f64::from(u32::MAX));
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

    #[test]
    fn smtc_timeline_matches_rainmeter_seconds_and_extrapolation() {
        const TICKS: i64 = 10_000_000;
        let (duration, position) = smtc_timeline_seconds(
            10 * TICKS,
            100 * TICKS + TICKS - 1,
            30 * TICKS,
            Some(1_000 * TICKS),
            1_010 * TICKS,
            1,
            1.,
        );
        assert_eq!((duration, position), (90., 30.));

        let (duration, position) =
            smtc_timeline_seconds(0, 0, 5 * TICKS, Some(TICKS), 20 * TICKS, 1, 1.);
        assert_eq!((duration, position), (0., 5.));

        let (_, position) = smtc_timeline_seconds(
            0,
            100 * TICKS,
            20 * TICKS,
            Some(20 * TICKS),
            10 * TICKS,
            1,
            1.,
        );
        assert_eq!(position, 20.);

        let (_, position) = smtc_timeline_seconds(
            0,
            10 * TICKS,
            0,
            Some(TICKS),
            (1 + 2 * 86_400) * TICKS,
            1,
            1.,
        );
        assert_eq!(position, 10.);

        assert!(!smtc_track_key("", "", "", "", 0).is_empty());
    }

    #[test]
    fn local_cover_lookup_prefers_sanitized_album_then_cover() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let track = directory.path().join("track.mp3");
        std::fs::write(&track, b"")?;
        let track = track.to_string_lossy().into_owned();
        let cover = directory.path().join("cover.png");
        std::fs::write(&cover, b"png")?;
        assert_eq!(
            fetch_tag_cover(&track, ""),
            Some(cover.to_string_lossy().into_owned())
        );
        let album = directory.path().join("A_B-C'D(E).jpg");
        std::fs::write(&album, b"jpg")?;
        assert_eq!(
            fetch_tag_cover(&track, "A?B/C\"D<E>"),
            Some(album.to_string_lossy().into_owned())
        );
        assert_eq!(sanitize_album("A?B/C\"D<E>"), "A_B-C'D(E)");
        Ok(())
    }

    #[test]
    fn winamp_ipc_reads_controls_and_clears_stopped_track_state() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("track.mp3");
        std::fs::write(&file, b"")?;
        let file_text = file.to_string_lossy().into_owned();
        {
            let mut state = fake_state().lock().unwrap();
            *state = FakeWinamp::default();
            set_wide_field(&mut state.filename, &file_text);
            set_wide_field(&mut state.title, "Artist - Song (Live)");
            state.playing = 1;
            state.position_ms = 65_000;
            state.duration_s = 180;
            state.volume = 128;
            state.rating = 4;
            state.shuffle = 1;
            state.repeat = 0;
        }
        invalidate_player_snapshot(PlayerKind::Winamp);
        let window = FakeWindow::create()?;
        assert_eq!(find_winamp_window(PlayerKind::Winamp), Some(window.hwnd));

        let snapshot = player_snapshot(PlayerKind::Winamp);
        assert!(snapshot.active);
        assert_eq!(snapshot.state, 1);
        assert_eq!(snapshot.file, file_text);
        assert_eq!(snapshot.artist, "Artist");
        assert_eq!(snapshot.title, "Song (Live)");
        assert_eq!(snapshot.duration, 180.);
        assert_eq!(snapshot.position, 65.);
        assert_eq!(snapshot.volume, 50);
        assert_eq!(snapshot.rating, 4);
        assert!(snapshot.shuffle);
        assert!(!snapshot.repeat);
        assert!((snapshot.progress - 65. * 100. / 180.).abs() < 1e-9);

        let opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Winamp".into()),
            ("playertype".into(), "Title".into()),
        ]);
        let mut nowplaying = NowPlaying::parse(&opts, "NowPlaying")?;
        let mut text = None;
        let (value, total) = nowplaying.read(Local::now(), false, &mut text)?;
        assert_eq!((value, total), (0., 1.));
        assert_eq!(text.as_deref(), Some("Song (Live)"));
        assert!(nowplaying.take_track_changed());

        let status_opts = Options::from([
            ("measure".into(), "NowPlaying".into()),
            ("playername".into(), "Winamp".into()),
            ("playertype".into(), "Status".into()),
        ]);
        let mut status = NowPlaying::parse(&status_opts, "NowPlaying")?;
        let mut text = None;
        assert_eq!(status.read(Local::now(), false, &mut text)?.0, 1.);

        nowplaying.command("SetVolume 100", false)?;
        assert_eq!(fake_state().lock().unwrap().set_volume, Some(255));
        nowplaying.command("SetVolume -10", false)?;
        assert_eq!(fake_state().lock().unwrap().set_volume, Some(230));
        nowplaying.command("SetRating 5", false)?;
        assert_eq!(fake_state().lock().unwrap().set_rating, Some(5));
        nowplaying.command("SetPosition 50", false)?;
        assert_eq!(fake_state().lock().unwrap().jump_ms, Some(90_000));
        nowplaying.command("SetPosition +10", false)?;
        assert_eq!(fake_state().lock().unwrap().jump_ms, Some(108_000));
        nowplaying.command("SetShuffle 0", false)?;
        assert_eq!(fake_state().lock().unwrap().set_shuffle, Some(0));
        nowplaying.command("SetRepeat 1", false)?;
        assert_eq!(fake_state().lock().unwrap().set_repeat, Some(1));
        nowplaying.command("Play", false)?;
        assert_eq!(
            fake_state().lock().unwrap().commands.last(),
            Some(&WINAMP_PLAY)
        );
        nowplaying.command("PlayPause", false)?;
        assert_eq!(
            fake_state().lock().unwrap().commands.last(),
            Some(&WINAMP_PAUSE)
        );
        nowplaying.command("Next", false)?;
        assert_eq!(
            fake_state().lock().unwrap().commands.last(),
            Some(&WINAMP_FASTFWD)
        );
        nowplaying.command("Previous", false)?;
        assert_eq!(
            fake_state().lock().unwrap().commands.last(),
            Some(&WINAMP_REWIND)
        );
        nowplaying.command("Stop", false)?;
        assert_eq!(
            fake_state().lock().unwrap().commands.last(),
            Some(&WINAMP_STOP)
        );

        let refreshed = player_snapshot(PlayerKind::Winamp);
        assert_eq!(refreshed.volume, 90);
        assert!(!refreshed.shuffle);
        assert!(refreshed.repeat);
        fake_state().lock().unwrap().playing = 0;
        invalidate_player_snapshot(PlayerKind::Winamp);
        let stopped = player_snapshot(PlayerKind::Winamp);
        assert!(stopped.active);
        assert_eq!(stopped.state, 0);
        assert!(stopped.file.is_empty());
        assert_eq!(stopped.volume, 90);
        assert!(!stopped.shuffle);
        assert!(stopped.repeat);
        let mut text = None;
        let (value, total) = nowplaying.read(Local::now(), false, &mut text)?;
        assert_eq!((value, total), (0., 1.));
        assert_eq!(text.as_deref(), Some(""));
        assert_eq!(nowplaying.last_track, None);
        let mut text = None;
        assert_eq!(status.read(Local::now(), false, &mut text)?.0, 1.);

        nowplaying.command("ClosePlayer", false)?;
        assert!(fake_state().lock().unwrap().closed);
        Ok(())
    }

    #[test]
    fn aimp_shared_memory_parser_reads_packed_header_and_wide_fields() {
        fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let mut bytes = vec![0u8; AIMP_REMOTE_FILE_SIZE];
        put_u32(&mut bytes, 0, 88);
        put_u32(&mut bytes, 16, 125_000);
        put_u32(&mut bytes, 36, 7);
        let fields = [
            "Album",
            "Artist",
            "2024",
            r"C:\Music\track.flac",
            "Rock",
            "Title",
        ];
        let offsets = [40, 44, 48, 52, 56, 60];
        let mut string_offset = AIMP_STRING_OFFSET;
        for (field, offset) in fields.iter().zip(offsets) {
            let units: Vec<u16> = field.encode_utf16().collect();
            put_u32(&mut bytes, offset, units.len() as u32);
            for unit in units {
                bytes[string_offset..string_offset + 2].copy_from_slice(&unit.to_le_bytes());
                string_offset += 2;
            }
        }
        let info = parse_aimp_info(&bytes).unwrap();
        assert_eq!(info.title, "Title");
        assert_eq!(info.artist, "Artist");
        assert_eq!(info.album, "Album");
        assert_eq!(info.genre, "Rock");
        assert_eq!(info.file, r"C:\Music\track.flac");
        assert_eq!(info.duration, 125.);
        assert_eq!(info.number, 7);
    }

    #[test]
    fn cad_track_notification_parses_tab_delimited_fields() {
        let track = parse_cad_track(
            "Song\tArtist\tAlbum\tRock\t2020\t128\t3\t245\tC:\\Music\\track.mp3\t8\tC:\\cover.jpg\t",
        );
        assert_eq!(track.title, "Song");
        assert_eq!(track.artist, "Artist");
        assert_eq!(track.album, "Album");
        assert_eq!(track.genre, "Rock");
        assert_eq!(track.year, 2020);
        assert_eq!(track.number, 3);
        assert_eq!(track.duration, 245.);
        assert_eq!(track.file, r"C:\Music\track.mp3");
        assert_eq!(track.rating, 4);
        assert_eq!(track.cover, r"C:\cover.jpg");
        let missing_cover = parse_cad_track("\t\t\t\t0\t0\t0\t0\t\t0\t \t");
        assert!(missing_cover.cover.is_empty());
    }

    #[test]
    fn wlm_copy_data_parser_reads_status_and_metadata() {
        assert_eq!(
            parse_wlm_message("player\\0Music\\01\\0Winamp\\0Song\\0Artist\\0Album\\0"),
            Some((true, "Song".into(), "Artist".into(), "Album".into()))
        );
        assert_eq!(
            parse_wlm_message("player\\0Music\\00\\0"),
            Some((false, String::new(), String::new(), String::new()))
        );
    }

    #[test]
    fn wlm_window_receives_copy_data_messages() -> Result<()> {
        let hwnd = ensure_wlm_window().unwrap();
        let playing = wide("player\\0Music\\01\\0Winamp\\0Song\\0Artist\\0Album\\0");
        let data = CopyData {
            dw_data: WLM_COPYDATA_ID,
            cb_data: (playing.len() * 2) as u32,
            lp_data: playing.as_ptr().cast_mut().cast(),
        };
        // SAFETY: the window is live and the copy-data structure references valid wide text.
        unsafe {
            SendMessageW(
                hwnd,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(&data as *const CopyData as isize)),
            );
        }
        let snapshot = wlm_snapshot();
        assert!(snapshot.active);
        assert_eq!(snapshot.state, 1);
        assert_eq!(snapshot.title, "Song");
        assert_eq!(snapshot.artist, "Artist");
        assert_eq!(snapshot.album, "Album");
        let stopped = wide("player\\0Music\\00\\0");
        let data = CopyData {
            dw_data: WLM_COPYDATA_ID,
            cb_data: (stopped.len() * 2) as u32,
            lp_data: stopped.as_ptr().cast_mut().cast(),
        };
        // SAFETY: the window is live and the copy-data structure references valid wide text.
        unsafe {
            SendMessageW(
                hwnd,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(&data as *const CopyData as isize)),
            );
        }
        let snapshot = wlm_snapshot();
        assert!(snapshot.active);
        assert_eq!(snapshot.state, 0);
        assert!(snapshot.title.is_empty());
        Ok(())
    }

    #[test]
    fn lyrics_html_extracts_decoded_lines() {
        let body = "\"letra-cnt\"<p>abcHello &amp; world<br/>Line two</p><p>Third123456789</div>";
        assert_eq!(
            parse_lyrics_html(body).as_deref(),
            Some("Hello & world\nLine two\n\nThird")
        );
    }

    #[test]
    fn lyrics_url_encoding_matches_reserved_characters() {
        assert_eq!(encode_url("A B&C?"), "A%20B%26C%3F");
        assert_eq!(encode_url("café"), "caf%C3%A9");
    }

    #[test]
    fn wmp_rating_thresholds_match_player_scale() {
        assert_eq!(wmp_rating("0"), 0);
        assert_eq!(wmp_rating("1"), 1);
        assert_eq!(wmp_rating("2"), 2);
        assert_eq!(wmp_rating("25"), 2);
        assert_eq!(wmp_rating("26"), 3);
        assert_eq!(wmp_rating("50"), 3);
        assert_eq!(wmp_rating("51"), 4);
        assert_eq!(wmp_rating("75"), 4);
        assert_eq!(wmp_rating("76"), 5);
        assert_eq!(wmp_rating("99"), 5);
    }
}
