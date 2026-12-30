use super::{
    Backend, Command, PlayerKind, Snapshot, ensure_cad_window, ensure_wlm_window, player_snapshot,
    snapshot,
};
use crate::com::Com;
use anyhow::{Context, Result, ensure};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};

pub(crate) struct MediaJob {
    pub kind: PlayerKind,
    pub cover: bool,
}

pub(crate) type MediaResult = Result<Snapshot>;

enum Request {
    Read {
        cover: bool,
        reply: mpsc::Sender<MediaResult>,
    },
    Control {
        command: Command,
        path: Option<PathBuf>,
        allow_launch: bool,
    },
}

thread_local! {
    static WORKERS: RefCell<HashMap<PlayerKind, SyncSender<Request>>> = RefCell::default();
}

fn submit(kind: PlayerKind, request: Request) -> Result<()> {
    match kind {
        PlayerKind::Cad | PlayerKind::Foobar2000 => {
            ensure_cad_window().context("CAD notification window")?;
        }
        PlayerKind::Wlm => {
            ensure_wlm_window().context("WLM notification window")?;
        }
        _ => {}
    }
    WORKERS.with_borrow_mut(|workers| {
        let key = if kind == PlayerKind::Foobar2000 {
            PlayerKind::Cad
        } else {
            kind
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = workers.entry(key) {
            let (tx, rx) = mpsc::sync_channel(64);
            thread::Builder::new()
                .name(format!("NowPlaying-{key:?}"))
                .spawn(move || run(key, rx))?;
            entry.insert(tx);
        }
        let result = workers[&key].try_send(request);
        if matches!(result, Err(mpsc::TrySendError::Disconnected(_))) {
            workers.remove(&key);
        }
        ensure!(result.is_ok(), "NowPlaying worker busy or disconnected");
        Ok(())
    })
}

impl MediaJob {
    pub fn start(&self) -> Result<Receiver<MediaResult>> {
        let (reply, receiver) = mpsc::channel();
        submit(
            self.kind,
            Request::Read {
                cover: self.cover,
                reply,
            },
        )?;
        Ok(receiver)
    }
}

pub(super) fn control(
    kind: PlayerKind,
    command: Command,
    path: Option<PathBuf>,
    allow_launch: bool,
) -> Result<()> {
    submit(
        kind,
        Request::Control {
            command,
            path,
            allow_launch,
        },
    )
}

fn run(kind: PlayerKind, requests: Receiver<Request>) {
    let _com = match Com::enter() {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("NowPlaying COM: {error:#}");
            return;
        }
    };
    let mut backend = Backend::default();
    for request in requests {
        match request {
            Request::Read { cover, reply } => {
                let mut data = match kind {
                    PlayerKind::Windows => snapshot(chrono::Local::now()),
                    _ => player_snapshot(kind),
                };
                let result = if cover && data.active {
                    backend.cover_path(&data, kind).map(|path| {
                        data.cover = path;
                        data
                    })
                } else {
                    Ok(data)
                };
                let _ = reply.send(result);
            }
            Request::Control {
                command,
                path,
                allow_launch,
            } => {
                if let Err(error) = backend.execute(kind, command, path.as_deref(), allow_launch) {
                    eprintln!("NowPlaying: {error:#}");
                }
            }
        }
    }
    super::reset_itunes_app();
    super::reset_wmp_player();
}
