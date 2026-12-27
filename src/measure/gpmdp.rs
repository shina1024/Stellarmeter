use crate::{ini::Options, section::enabled};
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
    time: Value,
    state: u8,
    volume: u8,
    rating: i8,
    repeat: u8,
    shuffle: bool,
    lyrics: String,
}

impl Playback {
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

    fn receive(&mut self, frame: Value) -> Result<()> {
        let data = &frame["payload"];
        let string = data.as_str().unwrap_or_default();
        match frame["channel"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "api_version" => ensure!(string.starts_with("1."), "unsupported GPMDP playback API"),
            "track" => self.track = data.clone(),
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
        ) {
            return None;
        }
        Some(Self {
            kind,
            decimal: enabled(opts, "asdecimal"),
            millis: enabled(opts, "includems"),
            no_zero: enabled(opts, "disableleadingzero"),
            service: None,
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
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

    pub fn read(&mut self, allowed: bool, text: &mut Option<String>) -> (f64, f64) {
        let service = self.connection(allowed);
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
                let width = if self.no_zero { 1 } else { 2 };
                *text = Some(format!("{:0width$}:{:02}", ms / 60000, ms / 1000 % 60));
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
