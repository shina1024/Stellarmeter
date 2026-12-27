use super::Player;
use anyhow::{Result, ensure};
use std::{
    collections::{BTreeMap, HashMap},
    io::{ErrorKind, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::Duration,
};
use tungstenite::{
    Message,
    handshake::server::{Request, Response},
    protocol::WebSocketConfig,
};

pub(super) struct Session {
    client: u64,
    port: u64,
    pub player: Player,
    commands: SyncSender<String>,
}

impl Session {
    pub fn send(&mut self, event: usize, value: i64) -> Result<()> {
        if self.player.number(15 + event) == 0 {
            return Ok(());
        }
        static EVENT_ID: AtomicU32 = AtomicU32::new(1);
        let id = EVENT_ID.fetch_add(1, Ordering::Relaxed);
        self.commands
            .try_send(format!("{} {id} {event} {value}", self.port))?;
        match event {
            0 => self.player.fields[6] = value.to_string(),
            3 => self.player.fields[7] = value.to_string(),
            4..=7 => self.player.fields[event + 5] = value.to_string(),
            _ => {}
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct State {
    pub players: BTreeMap<usize, Session>,
}

impl State {
    pub fn select(&self, id: Option<usize>) -> Option<&Session> {
        self.players.get(&id.or_else(|| self.active_id())?)
    }

    pub fn active_id(&self) -> Option<usize> {
        self.players
            .iter()
            .rev()
            .max_by_key(|(_, session)| session.player.priority())
            .map(|(&id, _)| id)
    }

    pub fn adjacent_id(&self, raw: &str, next: bool) -> Option<usize> {
        let raw = raw.trim();
        let id = raw
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .unwrap_or(raw);
        let current = id.parse().ok().or_else(|| self.active_id())?;
        let mut others = self.players.keys().copied().filter(|&id| id != current);
        if next {
            others
                .find(|&id| id > current)
                .or_else(|| self.players.keys().copied().find(|&id| id < current))
        } else {
            others
                .rfind(|&id| id < current)
                .or_else(|| self.players.keys().copied().rfind(|&id| id > current))
        }
    }

    fn find(&self, client: u64, port: u64) -> Option<usize> {
        self.players
            .iter()
            .find_map(|(&id, s)| (s.client == client && s.port == port).then_some(id))
    }

    fn receive(
        &mut self,
        client: u64,
        commands: &SyncSender<String>,
        msg: &str,
        pending: &mut HashMap<u32, tempfile::TempPath>,
    ) -> Option<()> {
        let mut parts = msg.splitn(3, ' ');
        let kind = parts.next()?;
        let port = parts.next()?.parse::<u64>().ok()?;
        let cover_id = port as u32;
        let existing = self.find(client, port);
        match kind {
            "0" => {
                let data = parts.next()?;
                let id = existing.or_else(|| (0..64).find(|id| !self.players.contains_key(id)))?;
                let mut player = Player::default();
                player.update(data, || pending.remove(&cover_id));
                self.players.insert(
                    id,
                    Session {
                        client,
                        port,
                        player,
                        commands: commands.clone(),
                    },
                );
            }
            "1" => self
                .players
                .get_mut(&existing?)?
                .player
                .update(parts.next()?, || pending.remove(&cover_id)),
            "2" => {
                pending.remove(&cover_id);
                self.players.remove(&existing?);
            }
            _ => return None,
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Hub(Mutex<State>);

impl Hub {
    pub fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn shared() -> Arc<Self> {
        static SERVICE: Mutex<Weak<Hub>> = Mutex::new(Weak::new());
        let mut current = SERVICE.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(service) = current.upgrade() {
            return service;
        }
        let service = Arc::new(Self::default());
        *current = Arc::downgrade(&service);
        if let Err(error) = service.bind((Ipv4Addr::LOCALHOST, 8974).into()) {
            crate::debug::push_log("Error", "WebNowPlaying", format!("localhost:8974: {error}"));
        }
        service
    }

    pub(super) fn bind(self: &Arc<Self>, addr: SocketAddr) -> std::io::Result<()> {
        match TcpListener::bind(addr) {
            Ok(listener) => return self.listen(listener),
            Err(error) if error.kind() == ErrorKind::AddrInUse => {}
            Err(error) => return Err(error),
        }
        let hub = Arc::downgrade(self);
        thread::Builder::new()
            .name("WebNowPlaying bind".into())
            .spawn(move || {
                // The previous skin's listener can still be shutting down during a refresh.
                let mut delay = Duration::from_millis(50);
                while hub.strong_count() > 0 {
                    thread::sleep(delay);
                    let Some(hub) = hub.upgrade() else { break };
                    let result = TcpListener::bind(addr).and_then(|listener| hub.listen(listener));
                    match result {
                        Ok(()) => break,
                        Err(error) if error.kind() == ErrorKind::AddrInUse => {
                            if delay == Duration::from_millis(50) {
                                crate::debug::push_log(
                                    "Warning",
                                    "WebNowPlaying",
                                    format!("{addr}: {error}, retrying"),
                                );
                            }
                            delay = (delay * 2).min(Duration::from_secs(2));
                        }
                        Err(error) => {
                            crate::debug::push_log(
                                "Error",
                                "WebNowPlaying",
                                format!("{addr}: {error}"),
                            );
                            break;
                        }
                    }
                }
            })?;
        Ok(())
    }

    pub(super) fn listen(self: &Arc<Self>, listener: TcpListener) -> std::io::Result<()> {
        listener.set_nonblocking(true)?;
        let hub = Arc::downgrade(self);
        thread::Builder::new()
            .name("WebNowPlaying".into())
            .spawn(move || {
                let mut clients = Vec::<thread::JoinHandle<()>>::new();
                let mut id = 0;
                while hub.strong_count() > 0 {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            clients.retain(|client| !client.is_finished());
                            if clients.len() >= 8 {
                                continue;
                            }
                            id += 1;
                            let hub = hub.clone();
                            clients.push(thread::spawn(move || {
                                let _ = serve(&hub, id, stream);
                                if let Some(hub) = hub.upgrade() {
                                    hub.lock().players.retain(|_, session| session.client != id);
                                }
                            }));
                        }
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(25))
                        }
                        Err(_) => break,
                    }
                }
            })?;
        Ok(())
    }
}

fn cover(bytes: &[u8]) -> Result<tempfile::TempPath> {
    let format = image::guess_format(bytes)?;
    ensure!(
        matches!(
            format,
            image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
        ),
        "unsupported cover image"
    );
    let mut file = tempfile::Builder::new()
        .suffix(&format!(".{}", format.extensions_str()[0]))
        .tempfile()?;
    file.write_all(bytes)?;
    let (width, height) = image::image_dimensions(file.path())?;
    crate::raster::check_size(width, height)?;
    Ok(file.into_temp_path())
}

fn serve(hub: &Weak<Hub>, client: u64, stream: TcpStream) -> Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(8 << 20))
        .max_frame_size(Some(8 << 20));
    let mut ws = tungstenite::accept_hdr_with_config(
        stream,
        |req: &Request, response: Response| {
            if let Some(origin) = req.headers().get("origin") {
                let origin = origin.to_str().unwrap_or_default();
                if !origin.starts_with("chrome-extension://")
                    && !origin.starts_with("moz-extension://")
                {
                    return Err(tungstenite::http::Response::builder()
                        .status(403)
                        .body(None)
                        .unwrap());
                }
            }
            Ok(response)
        },
        Some(config),
    )
    .map_err(|error| anyhow::anyhow!("{error}"))?;
    ws.get_mut()
        .set_read_timeout(Some(Duration::from_millis(30)))?;
    ws.send(Message::text("ADAPTER_VERSION 3.0.0;WNPLIB_REVISION 3"))?;
    let (tx, rx) = mpsc::sync_channel::<String>(64);
    let mut pending = HashMap::new();
    while hub.strong_count() > 0 {
        for command in rx.try_iter() {
            ws.send(Message::text(command))?;
        }
        let incoming = match ws.read() {
            Ok(message) => message,
            Err(tungstenite::Error::Io(error))
                if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let Some(hub) = hub.upgrade() else { break };
        match incoming {
            Message::Text(text) if text.len() <= 65536 => {
                hub.lock().receive(client, &tx, &text, &mut pending);
            }
            Message::Binary(data) if data.len() > 4 => {
                let port = u32::from_le_bytes(data[..4].try_into()?);
                if (pending.len() < 8 || pending.contains_key(&port))
                    && let Ok(path) = cover(&data[4..])
                {
                    pending.insert(port, path);
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_tab_ids_keep_full_precision_while_cover_headers_use_low_bits() -> Result<()> {
        let mut state = State::default();
        let (sender, receiver) = mpsc::sync_channel(2);
        let cover = tempfile::NamedTempFile::new()?.into_temp_path();
        let mut pending = HashMap::from([(42, cover)]);
        let id = (1u64 << 32) + 42;
        let add = format!("0 {id} {id}|Browser|Title|||test:cover|0|1|2|30|0|1|0|0|1|1|");
        state.receive(1, &sender, &add, &mut pending).unwrap();
        let session = state.players.get_mut(&0).unwrap();
        assert!(session.player.cover.is_some());
        session.send(0, 1)?;
        assert!(receiver.try_recv()?.starts_with(&format!("{id} ")));
        state
            .receive(1, &sender, &format!("2 {id}"), &mut pending)
            .unwrap();
        assert!(state.players.is_empty());
        Ok(())
    }
}
