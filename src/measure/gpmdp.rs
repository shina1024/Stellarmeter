use crate::{
    ini::{Ini, Options},
    section::enabled,
};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::ErrorKind,
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::{
        Arc, Mutex, Weak,
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};
use tungstenite::{Message, protocol::WebSocketConfig};
#[cfg(test)]
mod tests;

#[derive(Default)]
struct Playback {
    commands: Option<SyncSender<Value>>,
    authorized: bool,
    track: Value,
    cover_url: String,
    cover: Option<Arc<tempfile::TempPath>>,
    pending: Option<thread::JoinHandle<Result<tempfile::TempPath>>>,
    queue: Vec<Value>,
    current_index: usize,
    full_theme: bool,
    theme_color: Option<String>,
    time: Value,
    state: u8,
    volume: u8,
    rating: i8,
    repeat: u8,
    shuffle: bool,
    lyrics: String,
}

impl Playback {
    fn artwork(&mut self) -> Option<Arc<tempfile::TempPath>> {
        let url = self.track["albumArt"].as_str().unwrap_or_default();
        if let Some(pending) = &self.pending {
            if !pending.is_finished() {
                return None;
            }
            self.cover = self.pending.take()?.join().ok()?.ok().map(Arc::new);
        }
        if self.cover_url != url {
            self.cover_url = url.to_owned();
            self.cover = None;
            if !url.is_empty() {
                let url = url.to_owned();
                self.pending = thread::Builder::new()
                    .name("GPMDP artwork".into())
                    .spawn(move || {
                        let bytes = super::web::Request::http_bytes(&url)?;
                        super::artwork::store(&bytes)
                    })
                    .ok();
            }
        }
        self.cover.clone()
    }

    fn locate_track(&mut self) {
        if let Some((index, _)) = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                self.track["title"].is_string()
                    && ["title", "artist", "album"]
                        .iter()
                        .all(|key| entry[*key] == self.track[*key])
            })
            .min_by_key(|(index, _)| index.abs_diff(self.current_index))
        {
            self.current_index = index;
        }
    }

    fn current(&self) -> u64 {
        self.time["current"].as_u64().unwrap_or_default()
    }
    fn total(&self) -> u64 {
        self.time["total"].as_u64().unwrap_or_default()
    }
    fn progress(&self) -> f64 {
        if self.total() == 0 {
            0.
        } else {
            self.current() as f64 / self.total() as f64
        }
    }

    fn receive(&mut self, mut frame: Value) -> Result<()> {
        let data = &frame["payload"];
        let string = data.as_str().unwrap_or_default();
        match frame["channel"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "api_version" => ensure!(string.starts_with("1."), "unsupported GPMDP playback API"),
            "track" => {
                self.track = frame["payload"].take();
                self.locate_track();
            }
            "queue" => {
                if let Value::Array(queue) = frame["payload"].take() {
                    self.queue = queue;
                    self.locate_track();
                }
            }
            channel if channel.ends_with("themetype") => {
                self.full_theme = string.eq_ignore_ascii_case("full")
            }
            channel if channel.ends_with("themecolor") => {
                if let Some(color) = theme_color(string) {
                    self.theme_color = Some(color);
                }
            }
            "time" => self.time = data.clone(),
            "playstate" => self.state = if data == true { 1 } else { 2 },
            "volume" => self.volume = data.as_u64().unwrap_or_default().min(100) as u8,
            "shuffle" => self.shuffle = string == "ALL_SHUFFLE",
            "repeat" => {
                self.repeat = match string {
                    "SINGLE_REPEAT" => 1,
                    "LIST_REPEAT" => 2,
                    _ => 0,
                }
            }
            "rating" => {
                self.rating = i8::from(data["liked"] == true) - i8::from(data["disliked"] == true)
            }
            "lyrics" => self.lyrics = string.to_owned(),
            "connect" => {
                self.authorized = false;
                if !string.is_empty()
                    && string != "CODE_REQUIRED"
                    && let Some(tx) = &self.commands
                {
                    tx.try_send(connect(string))?;
                    self.authorized = true;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn request(&self, action: &str) -> Result<Value> {
        let mut words = action.split_whitespace();
        let verb = words.next().unwrap_or_default().to_ascii_lowercase();
        let arg = words.next().unwrap_or_default();
        let percent = |current: f64| -> Result<f64> {
            let base = if arg.starts_with(['+', '-']) {
                current
            } else {
                0.
            };
            Ok((base + crate::formula::number(arg)?).clamp(0., 100.))
        };
        let (namespace, method, argument) = match verb.as_str() {
            "setsong" => {
                ensure!(!self.queue.is_empty(), "GPMDP queue is empty");
                let position = arg.parse::<i32>()?;
                let index = if arg.starts_with(['+', '-']) {
                    self.current_index.saturating_add_signed(position as isize)
                } else {
                    position as usize
                }
                .min(self.queue.len() - 1);
                return Ok(
                    json!({"namespace":"queue","method":"playTrack","arguments":[self.queue[index]],"requestID":2}),
                );
            }
            "playpause" => ("playback", "playPause", None),
            "next" => ("playback", "forward", None),
            "previous" => ("playback", "rewind", None),
            "shuffle" => ("playback", "toggleShuffle", None),
            "repeat" => ("playback", "toggleRepeat", None),
            "togglethumbsup" => ("rating", "toggleThumbsUp", None),
            "togglethumbsdown" => ("rating", "toggleThumbsDown", None),
            "setrating" => (
                "rating",
                "setRating",
                Some(arg.parse::<i64>()?.clamp(-1, 1)),
            ),
            "setvolume" => (
                "volume",
                "setVolume",
                Some(percent(f64::from(self.volume))? as i64),
            ),
            "setposition" => (
                "playback",
                "setCurrentTime",
                Some(
                    (self.total() as f64 * percent(self.progress() * 100.)? / 100.).round() as i64,
                ),
            ),
            "key" | "keycode" => {
                ensure!(
                    arg.len() == 4 && arg.bytes().all(|b| b.is_ascii_digit()),
                    "expected a four-digit GPMDP pairing code"
                );
                return Ok(connect(arg));
            }
            _ => bail!("unsupported GPMDPPlugin command {verb}"),
        };
        let mut request = json!({"namespace": namespace, "method": method});
        if let Some(value) = argument {
            request["arguments"] = json!([value]);
        }
        Ok(request)
    }
}

fn theme_color(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some(hex) = raw.strip_prefix('#') {
        let rgb = u32::from_str_radix(hex.get(..6)?, 16).ok()?;
        return Some(format!(
            "{}, {}, {}",
            rgb >> 16,
            (rgb >> 8) & 255,
            rgb & 255
        ));
    }
    let (prefix, rest) = raw.split_once('(')?;
    let rgb = rest.strip_suffix(')')?;
    (prefix.eq_ignore_ascii_case("rgb")
        && rgb.split(',').count() == 3
        && rgb.split(',').all(|n| n.trim().parse::<u8>().is_ok()))
    .then(|| rgb.to_owned())
}

fn connect(code: &str) -> Value {
    json!({"namespace":"connect","method":"connect","arguments":["Stellarmeter",code]})
}

type Shared = Mutex<Playback>;

fn shared() -> Arc<Shared> {
    static SERVICE: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
    let mut current = SERVICE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(state) = current.upgrade() {
        return state;
    }
    let state = Arc::new(Shared::default());
    *current = Arc::downgrade(&state);
    let weak = current.clone();
    thread::spawn(move || {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, 5672));
        while weak.strong_count() > 0 {
            let _ = session(address, &weak);
            if let Some(state) = weak.upgrade() {
                *state.lock().unwrap_or_else(|e| e.into_inner()) = Playback::default();
            }
            thread::sleep(Duration::from_secs(3));
        }
    });
    state
}

fn session(address: SocketAddr, weak: &Weak<Shared>) -> Result<()> {
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(1))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(4 << 20))
        .max_frame_size(Some(4 << 20));
    let (mut socket, _) =
        tungstenite::client::client_with_config(format!("ws://{address}/"), stream, Some(config))?;
    socket
        .get_mut()
        .set_read_timeout(Some(Duration::from_millis(40)))?;
    let (tx, rx) = mpsc::sync_channel(32);
    if let Some(state) = weak.upgrade() {
        state.lock().unwrap_or_else(|e| e.into_inner()).commands = Some(tx);
    }
    while weak.strong_count() > 0 {
        for request in rx.try_iter() {
            socket.send(Message::text(request.to_string()))?;
        }
        match socket.read() {
            Ok(Message::Text(data)) => {
                let Some(state) = weak.upgrade() else { break };
                let frame = serde_json::from_str(&data)?;
                state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .receive(frame)?;
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) struct Measure {
    kind: String,
    decimal: bool,
    millis: bool,
    no_zero: bool,
    queue_location: i16,
    queue_type: String,
    artwork: super::artwork::Artwork,
    service: Option<Arc<Shared>>,
}

impl Measure {
    pub fn parse(opts: &Options) -> Option<Self> {
        let kind = opts.get("playerinfo")?.trim().to_ascii_lowercase();
        if !matches!(
            kind.as_str(),
            "title"
                | "artist"
                | "album"
                | "coverwebaddress"
                | "cover"
                | "position"
                | "duration"
                | "progress"
                | "state"
                | "status"
                | "connectionstatus"
                | "rating"
                | "repeat"
                | "shuffle"
                | "volume"
                | "lyrics"
                | "queue"
                | "themetype"
                | "themecolor"
        ) {
            return None;
        }
        Some(Self {
            kind,
            artwork: super::artwork::Artwork::parse(opts, "GPMDPPlugin"),
            decimal: enabled(opts, "asdecimal"),
            millis: enabled(opts, "includems"),
            no_zero: enabled(opts, "disableleadingzero"),
            queue_location: opts
                .get("queuelocation")
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or_default(),
            queue_type: opts
                .get("queuetype")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| {
                    matches!(
                        s.as_str(),
                        "artist"
                            | "album"
                            | "title"
                            | "albumart"
                            | "duration"
                            | "playcount"
                            | "index"
                            | "id"
                            | "albumartist"
                            | "albumid"
                            | "artistid"
                            | "artistimage"
                    )
                })
                .unwrap_or_else(|| "title".into()),
            service: None,
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.artwork.inherit(&mut previous.artwork);
        self.service = previous.service.take();
    }

    fn connection(&mut self, allowed: bool) -> Option<Arc<Shared>> {
        if !allowed {
            self.service = None;
            return None;
        }
        Some(self.service.get_or_insert_with(shared).clone())
    }

    pub fn command(&mut self, action: &str, allowed: bool) -> Result<()> {
        let Some(service) = self.connection(allowed) else {
            return Ok(());
        };
        let state = service.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = &state.commands {
            tx.try_send(state.request(action)?)?;
        }
        Ok(())
    }

    fn time_text(&self, ms: u64) -> String {
        let width = if self.no_zero { 1 } else { 2 };
        format!("{:0width$}:{:02}", ms / 60000, ms / 1000 % 60)
    }

    fn queue_text(&self, player: &Playback) -> String {
        let entry = player
            .current_index
            .checked_add_signed(self.queue_location.into())
            .and_then(|index| player.queue.get(index));
        let field = entry
            .and_then(Value::as_object)
            .and_then(|fields| {
                fields
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(&self.queue_type))
            })
            .map(|(_, value)| value);
        let raw = match field {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ if entry.is_none()
                && matches!(self.queue_type.as_str(), "duration" | "index" | "playcount") =>
            {
                "0".into()
            }
            _ => String::new(),
        };
        if self.queue_type == "duration"
            && let Ok(ms) = raw.parse()
        {
            return self.time_text(ms);
        }
        raw
    }

    pub fn read(
        &mut self,
        allowed: bool,
        ini: &Ini,
        write: bool,
        text: &mut Option<String>,
    ) -> (f64, f64) {
        let service = self.connection(allowed);
        if self.kind == "cover" {
            let cover = service
                .as_ref()
                .and_then(|s| s.lock().unwrap_or_else(|e| e.into_inner()).artwork());
            *text = Some(
                self.artwork
                    .name(ini, write, cover.as_deref().map(|p| p.as_ref())),
            );
            return (0., 1.);
        }
        let state = service
            .as_ref()
            .map(|s| s.lock().unwrap_or_else(|e| e.into_inner()));
        let empty = Playback::default();
        let player = state.as_deref().unwrap_or(&empty);
        let max = if self.kind == "volume" || self.kind == "progress" && !self.decimal {
            100.
        } else {
            1.
        };
        let value = match self.kind.as_str() {
            "themetype" => f64::from(player.full_theme),
            "themecolor" => {
                *text = Some(
                    player
                        .theme_color
                        .as_deref()
                        .unwrap_or("222, 79, 44")
                        .into(),
                );
                0.
            }
            "queue" => {
                *text = Some(self.queue_text(player));
                0.
            }
            "title" | "artist" | "album" | "coverwebaddress" => {
                let key = if self.kind == "coverwebaddress" {
                    "albumArt"
                } else {
                    &self.kind
                };
                let field = player.track[key].as_str().unwrap_or_default();
                *text = Some(
                    if (key == "artist" && field.eq_ignore_ascii_case("unknown artist"))
                        || (key == "album" && field.eq_ignore_ascii_case("unknown album"))
                    {
                        String::new()
                    } else {
                        field.into()
                    },
                );
                0.
            }
            "lyrics" => {
                *text = Some(player.lyrics.clone());
                0.
            }
            "position" | "duration" => {
                let ms = if self.kind == "position" {
                    player.current()
                } else {
                    player.total()
                };
                *text = Some(self.time_text(ms));
                if self.millis {
                    ms as f64 / 1000.
                } else {
                    (ms / 1000) as f64
                }
            }
            "status" | "connectionstatus" => {
                f64::from(player.commands.is_some()) + f64::from(player.authorized)
            }
            "state" => f64::from(player.state),
            "progress" => player.progress() * max,
            "volume" => f64::from(player.volume),
            "rating" => f64::from(player.rating),
            "shuffle" => f64::from(player.shuffle),
            "repeat" => f64::from(player.repeat),
            _ => unreachable!(),
        };
        (value, max)
    }
}
