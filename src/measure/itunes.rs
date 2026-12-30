use super::nowplaying::{
    cached_itunes_app, dispatch_method, dispatch_method_bstr, dispatch_method_i32,
    dispatch_property_bool, dispatch_property_dispatch, dispatch_property_i32,
    dispatch_property_string, dispatch_put_bool, dispatch_put_i32, find_itunes_window, itunes_app,
    reset_itunes_app, variant_dispatch,
};
use crate::{
    com::Com,
    ini::{Ini, Options},
};
use anyhow::Result;
use std::{
    path::Path,
    time::{Duration, Instant},
};
use windows::Win32::System::Com::IDispatch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command {
    Power,
    ToggleItunes,
    ToggleVisuals,
    SoundVolumeUp,
    SoundVolumeDown,
    BackTrack,
    FastForward,
    NextTrack,
    Pause,
    Play,
    PlayPause,
    PreviousTrack,
    Resume,
    Rewind,
    Stop,
    GotoMusicStoreHomePage,
    UpdateIpod,
    Quit,
    UpdatePodcastFeeds,
    GetSoundVolume,
    GetPlayerPositionPercent,
    GetPlayerPosition,
    GetCurrentTrackAlbum,
    GetCurrentTrackArtist,
    GetCurrentTrackBitrate,
    GetCurrentTrackBpm,
    GetCurrentTrackComment,
    GetCurrentTrackComposer,
    GetCurrentTrackEq,
    GetCurrentTrackGenre,
    GetCurrentTrackKindAsString,
    GetCurrentTrackName,
    GetCurrentTrackRating,
    GetCurrentTrackSampleRate,
    GetCurrentTrackSize,
    GetCurrentTrackTime,
    GetCurrentTrackTrackCount,
    GetCurrentTrackTrackNumber,
    GetCurrentTrackYear,
    GetCurrentTrackArtwork,
    NoOp,
}

const NOOP_COMMANDS: &[&str] = &[
    "playfile",
    "getplayerbuttonsstate",
    "playerbuttonclicked",
    "convertfile",
    "convertfiles",
    "converttrack",
    "converttracks",
    "convertfile2",
    "convertfiles2",
    "converttrack2",
    "converttracks2",
    "checkversion",
    "getitobjectbyid",
    "createplaylist",
    "openurl",
    "createeqpreset",
    "createplaylistinsource",
    "subscribetopodcast",
    "createfolder",
    "createfolderinsource",
    "getitobjectpersistentids",
    "setsoundvolume",
    "getmute",
    "setmute",
    "getplayerstate",
    "setplayerposition",
    "geteqenabled",
    "seteqenabled",
    "getcurrenteqpreset",
    "setcurrenteqpreset",
    "getcurrentstreamtitle",
    "getcurrentstreamurl",
    "getversion",
];

fn parse_option(raw: &str) -> Option<Command> {
    let key = raw.to_ascii_lowercase();
    Some(match key.as_str() {
        "power" => Command::Power,
        "toggleitunes" => Command::ToggleItunes,
        "togglevisuals" => Command::ToggleVisuals,
        "soundvolumeup" => Command::SoundVolumeUp,
        "soundvolumedown" => Command::SoundVolumeDown,
        "backtrack" => Command::BackTrack,
        "fastforward" => Command::FastForward,
        "nexttrack" => Command::NextTrack,
        "pause" => Command::Pause,
        "play" => Command::Play,
        "playpause" => Command::PlayPause,
        "previoustrack" => Command::PreviousTrack,
        "resume" => Command::Resume,
        "rewind" => Command::Rewind,
        "stop" => Command::Stop,
        "gotomusicstorehomepage" => Command::GotoMusicStoreHomePage,
        "updateipod" => Command::UpdateIpod,
        "quit" => Command::Quit,
        "updatepodcastfeeds" => Command::UpdatePodcastFeeds,
        "getsoundvolume" => Command::GetSoundVolume,
        "getplayerpositionpercent" => Command::GetPlayerPositionPercent,
        "getplayerposition" => Command::GetPlayerPosition,
        "getcurrenttrackalbum" => Command::GetCurrentTrackAlbum,
        "getcurrenttrackartist" => Command::GetCurrentTrackArtist,
        "getcurrenttrackbitrate" => Command::GetCurrentTrackBitrate,
        "getcurrenttrackbpm" => Command::GetCurrentTrackBpm,
        "getcurrenttrackcomment" => Command::GetCurrentTrackComment,
        "getcurrenttrackcomposer" => Command::GetCurrentTrackComposer,
        "getcurrenttrackeq" => Command::GetCurrentTrackEq,
        "getcurrenttrackgenre" => Command::GetCurrentTrackGenre,
        "getcurrenttrackkindasstring" => Command::GetCurrentTrackKindAsString,
        "getcurrenttrackname" => Command::GetCurrentTrackName,
        "getcurrenttrackrating" => Command::GetCurrentTrackRating,
        "getcurrenttracksamplerate" => Command::GetCurrentTrackSampleRate,
        "getcurrenttracksize" => Command::GetCurrentTrackSize,
        "getcurrenttracktime" => Command::GetCurrentTrackTime,
        "getcurrenttracktrackcount" => Command::GetCurrentTrackTrackCount,
        "getcurrenttracktracknumber" => Command::GetCurrentTrackTrackNumber,
        "getcurrenttrackyear" => Command::GetCurrentTrackYear,
        "getcurrenttrackartwork" => Command::GetCurrentTrackArtwork,
        other if NOOP_COMMANDS.contains(&other) => Command::NoOp,
        _ => return None,
    })
}

fn parse_bang(raw: &str) -> Option<Command> {
    Some(match raw.to_ascii_lowercase().as_str() {
        "backtrack" => Command::BackTrack,
        "fastforward" => Command::FastForward,
        "nexttrack" => Command::NextTrack,
        "pause" => Command::Pause,
        "play" => Command::Play,
        "playpause" => Command::PlayPause,
        "power" => Command::Power,
        "previoustrack" => Command::PreviousTrack,
        "resume" => Command::Resume,
        "rewind" => Command::Rewind,
        "stop" => Command::Stop,
        "soundvolumeup" => Command::SoundVolumeUp,
        "soundvolumedown" => Command::SoundVolumeDown,
        "toggleitunes" => Command::ToggleItunes,
        "togglevisuals" => Command::ToggleVisuals,
        "updateipod" => Command::UpdateIpod,
        "updatepodcastfeeds" => Command::UpdatePodcastFeeds,
        "gotomusicstorehomepage" => Command::GotoMusicStoreHomePage,
        "quit" => Command::Quit,
        _ => return None,
    })
}

fn is_track_string(command: Option<Command>) -> bool {
    matches!(
        command,
        Some(
            Command::GetCurrentTrackAlbum
                | Command::GetCurrentTrackArtist
                | Command::GetCurrentTrackBitrate
                | Command::GetCurrentTrackBpm
                | Command::GetCurrentTrackComment
                | Command::GetCurrentTrackComposer
                | Command::GetCurrentTrackEq
                | Command::GetCurrentTrackGenre
                | Command::GetCurrentTrackKindAsString
                | Command::GetCurrentTrackName
                | Command::GetCurrentTrackRating
                | Command::GetCurrentTrackSampleRate
                | Command::GetCurrentTrackSize
                | Command::GetCurrentTrackTime
                | Command::GetCurrentTrackTrackCount
                | Command::GetCurrentTrackTrackNumber
                | Command::GetCurrentTrackYear
                | Command::GetCurrentTrackArtwork
        )
    )
}

fn format_size(value: i32) -> String {
    let value = i64::from(value);
    if value < 1024 {
        format!("{value}bytes")
    } else if value < 1024 * 1024 {
        format!("{}.{}Kbytes", value / 1024, (value * 10 / 1024) % 10)
    } else {
        format!(
            "{}.{}Mbytes",
            value / 1024 / 1024,
            (value * 10 / 1024 / 1024) % 10
        )
    }
}

pub struct Itunes {
    name: String,
    command: Option<Command>,
    default_artwork: String,
    current_artwork: String,
    current_track: Option<IDispatch>,
    last_track_check: Option<Instant>,
}

impl Itunes {
    pub fn parse(opts: &Options, name: &str) -> Result<Self> {
        Ok(Self {
            name: name.to_owned(),
            command: opts.get("command").and_then(|raw| parse_option(raw)),
            default_artwork: opts.get("defaultartwork").cloned().unwrap_or_default(),
            current_artwork: String::new(),
            current_track: None,
            last_track_check: None,
        })
    }

    pub fn read(&mut self, ini: &Ini, text: &mut Option<String>) -> Result<f64> {
        let _com = Com::enter().ok();
        let base_dir = ini.variable("currentpath").unwrap_or("");
        let app = if find_itunes_window().is_some() {
            itunes_app()
        } else {
            reset_itunes_app();
            None
        };
        let value = app
            .as_ref()
            .map_or(0., |app| self.numeric_value(app, base_dir));
        let string = match &app {
            Some(app) => self.string_value(app, base_dir),
            None => self.default_artwork_value(base_dir),
        };
        *text = Some(string);
        Ok(value)
    }

    pub fn command(&mut self, action: &str, allow_launch: bool) -> Result<()> {
        let command = if action.is_empty() {
            self.command
        } else {
            parse_bang(action)
        };
        let Some(command) = command else {
            crate::debug::push_log("Notice", self.name.clone(), "iTunes: Invalid Command");
            return Ok(());
        };
        let _com = Com::enter().ok();
        let Some(app) = cached_itunes_app() else {
            if allow_launch
                && command == Command::Power
                && let Some(app) = itunes_app()
                && let Some(browser) = dispatch_property_dispatch(&app, "BrowserWindow")
            {
                let _ = dispatch_put_bool(&browser, "Minimized", true);
            }
            return Ok(());
        };
        match command {
            Command::Power => {
                let _ = dispatch_method(&app, "Quit");
                reset_itunes_app();
            }
            Command::ToggleItunes => {
                if let Some(browser) = dispatch_property_dispatch(&app, "BrowserWindow") {
                    let minimized = dispatch_property_bool(&browser, "Minimized").unwrap_or(false);
                    let _ = dispatch_put_bool(&browser, "Minimized", !minimized);
                }
            }
            Command::ToggleVisuals => {
                let visuals = dispatch_property_bool(&app, "VisualsEnabled").unwrap_or(false);
                let _ = dispatch_put_bool(&app, "VisualsEnabled", !visuals);
            }
            Command::SoundVolumeUp => {
                let volume = dispatch_property_i32(&app, "SoundVolume").unwrap_or(0);
                let _ = dispatch_put_i32(&app, "SoundVolume", (volume + 5).min(100));
            }
            Command::SoundVolumeDown => {
                let volume = dispatch_property_i32(&app, "SoundVolume").unwrap_or(0);
                let _ = dispatch_put_i32(&app, "SoundVolume", (volume - 5).max(0));
            }
            Command::BackTrack => {
                let _ = dispatch_method(&app, "BackTrack");
            }
            Command::FastForward => {
                let _ = dispatch_method(&app, "FastForward");
            }
            Command::NextTrack => {
                let _ = dispatch_method(&app, "NextTrack");
            }
            Command::Pause => {
                let _ = dispatch_method(&app, "Pause");
            }
            Command::Play => {
                let _ = dispatch_method(&app, "Pause");
                let _ = dispatch_method(&app, "Play");
            }
            Command::PlayPause => {
                let _ = dispatch_method(&app, "PlayPause");
            }
            Command::PreviousTrack => {
                let _ = dispatch_method(&app, "PreviousTrack");
            }
            Command::Resume => {
                let _ = dispatch_method(&app, "Resume");
            }
            Command::Rewind => {
                let _ = dispatch_method(&app, "Rewind");
            }
            Command::Stop => {
                let _ = dispatch_method(&app, "Stop");
            }
            Command::GotoMusicStoreHomePage => {
                let _ = dispatch_method(&app, "GotoMusicStoreHomePage");
            }
            Command::UpdateIpod => {
                let _ = dispatch_method(&app, "UpdateIPod");
            }
            Command::Quit => {
                let _ = dispatch_method(&app, "Quit");
            }
            Command::UpdatePodcastFeeds => {
                let _ = dispatch_method(&app, "UpdatePodcastFeeds");
            }
            _ => {}
        }
        Ok(())
    }

    fn numeric_value(&mut self, app: &IDispatch, base_dir: &str) -> f64 {
        match self.command {
            Some(Command::GetSoundVolume) => {
                f64::from(dispatch_property_i32(app, "SoundVolume").unwrap_or(0))
            }
            Some(Command::GetPlayerPositionPercent) => {
                let position = dispatch_property_i32(app, "PlayerPosition").unwrap_or(0);
                if !self.update_current_track(app, base_dir) {
                    return 0.;
                }
                let duration = self
                    .current_track
                    .as_ref()
                    .and_then(|track| dispatch_property_i32(track, "Duration"))
                    .unwrap_or(0);
                if duration == 0 {
                    0.
                } else {
                    (i64::from(position) * 100 / i64::from(duration)) as f64
                }
            }
            Some(Command::GetPlayerPosition) => {
                f64::from(dispatch_property_i32(app, "PlayerPosition").unwrap_or(0))
            }
            _ => 0.,
        }
    }

    fn string_value(&mut self, app: &IDispatch, base_dir: &str) -> String {
        if !is_track_string(self.command) {
            return "Type Incorrect".to_owned();
        }
        if !self.update_current_track(app, base_dir) {
            return String::new();
        }
        let Some(track) = self.current_track.as_ref() else {
            return String::new();
        };
        match self.command {
            Some(Command::GetCurrentTrackAlbum) => {
                dispatch_property_string(track, "Album").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackArtist) => {
                dispatch_property_string(track, "Artist").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackBitrate) => dispatch_property_i32(track, "BitRate")
                .map(|value| format!("{value}kbps"))
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackBpm) => dispatch_property_i32(track, "BPM")
                .map(|value| format!("{value}bpm"))
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackComment) => {
                dispatch_property_string(track, "Comment").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackComposer) => {
                dispatch_property_string(track, "Composer").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackEq) => {
                dispatch_property_string(track, "EQ").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackGenre) => {
                dispatch_property_string(track, "Genre").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackKindAsString) => {
                dispatch_property_string(track, "KindAsString").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackName) => {
                dispatch_property_string(track, "Name").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackRating) => dispatch_property_i32(track, "Rating")
                .map(|value| format!("{value}/100"))
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackSampleRate) => dispatch_property_i32(track, "SampleRate")
                .map(|value| format!("{value}Hz"))
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackSize) => dispatch_property_i32(track, "Size")
                .map(format_size)
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackTime) => {
                dispatch_property_string(track, "Time").unwrap_or_default()
            }
            Some(Command::GetCurrentTrackTrackCount) => dispatch_property_i32(track, "TrackCount")
                .map(|value| value.to_string())
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackTrackNumber) => {
                dispatch_property_i32(track, "TrackNumber")
                    .map(|value| value.to_string())
                    .unwrap_or_default()
            }
            Some(Command::GetCurrentTrackYear) => dispatch_property_i32(track, "Year")
                .map(|value| value.to_string())
                .unwrap_or_default(),
            Some(Command::GetCurrentTrackArtwork) => self.current_artwork.clone(),
            _ => String::new(),
        }
    }

    fn update_current_track(&mut self, app: &IDispatch, base_dir: &str) -> bool {
        let now = Instant::now();
        if self
            .last_track_check
            .is_none_or(|last| now.saturating_duration_since(last) > Duration::from_secs(1))
        {
            self.current_artwork = self.default_artwork_value(base_dir);
            self.current_track = dispatch_property_dispatch(app, "CurrentTrack");
            let Some(track) = self.current_track.clone() else {
                return false;
            };
            self.last_track_check = Some(now);
            self.save_artwork(&track, base_dir);
        }
        self.current_track.is_some()
    }

    fn save_artwork(&mut self, track: &IDispatch, base_dir: &str) {
        let Some(collection) = dispatch_property_dispatch(track, "Artwork") else {
            return;
        };
        if dispatch_property_i32(&collection, "Count").unwrap_or(0) <= 0 {
            return;
        }
        let Some(mut item) = dispatch_method_i32(&collection, "Item", 1) else {
            return;
        };
        let Some(artwork) = variant_dispatch(&mut item) else {
            return;
        };
        let extension = match dispatch_property_i32(&artwork, "Format").unwrap_or(0) {
            1 => "jpg",
            2 => "png",
            3 => "bmp",
            _ => return,
        };
        let directory = Path::new(base_dir).join("iTunesArtwork");
        if std::fs::create_dir_all(&directory).is_err() {
            return;
        }
        let path = directory.join(format!("artwork.{extension}"));
        if dispatch_method_bstr(&artwork, "SaveArtworkToFile", &path.to_string_lossy())
            && path.is_file()
        {
            self.current_artwork = path.to_string_lossy().into_owned();
        }
    }

    fn default_artwork_value(&self, base_dir: &str) -> String {
        if self.command == Some(Command::GetCurrentTrackArtwork) {
            format!("{base_dir}{}", self.default_artwork)
        } else {
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_options_match_rainmeter_names_and_bang_subset() {
        assert_eq!(
            parse_option("GetCurrentTrackName"),
            Some(Command::GetCurrentTrackName)
        );
        assert_eq!(parse_option("toggleitunes"), Some(Command::ToggleItunes));
        assert_eq!(parse_option("ConvertFile"), Some(Command::NoOp));
        assert_eq!(parse_option("missing"), None);
        assert_eq!(parse_option(""), None);

        assert_eq!(parse_bang("PlayPause"), Some(Command::PlayPause));
        assert_eq!(parse_bang("updateipod"), Some(Command::UpdateIpod));
        assert_eq!(parse_bang("GetCurrentTrackName"), None);
        assert_eq!(parse_bang("missing"), None);
    }

    #[test]
    fn track_string_formatting_matches_rainmeter_units() {
        assert_eq!(format_size(1023), "1023bytes");
        assert_eq!(format_size(1024), "1.0Kbytes");
        assert_eq!(format_size(1536), "1.5Kbytes");
        assert_eq!(format_size(1024 * 1024), "1.0Mbytes");
        assert_eq!(format_size(1024 * 1024 + 1024 * 1024 / 2), "1.5Mbytes");
    }

    #[test]
    fn artwork_without_an_instance_uses_the_skin_relative_default() -> Result<()> {
        let opts = Options::from([
            ("command".into(), "GetCurrentTrackArtwork".into()),
            ("defaultartwork".into(), "Images\\default.png".into()),
        ]);
        let measure = Itunes::parse(&opts, "iTunes")?;
        assert_eq!(
            measure.default_artwork_value("C:\\Skins\\Test\\"),
            "C:\\Skins\\Test\\Images\\default.png"
        );
        assert!(is_track_string(measure.command));

        let other = Itunes::parse(
            &Options::from([("command".into(), "GetSoundVolume".into())]),
            "iTunes",
        )?;
        assert_eq!(other.default_artwork_value("C:\\Skins\\Test\\"), "");
        Ok(())
    }

    #[test]
    fn invalid_command_logs_use_the_measure_name_as_source() -> Result<()> {
        let mut itunes = Itunes::parse(&Options::default(), "itunes-source-test")?;
        itunes.command("bogus", false)?;
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "itunes-source-test" && message == "iTunes: Invalid Command"
                })
        );
        Ok(())
    }
}
