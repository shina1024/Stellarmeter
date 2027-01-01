use super::{
    Backend, Command, PlayerKind, Snapshot, ensure_cad_window, ensure_wlm_window, player_snapshot,
    snapshot,
};
use crate::com::Com;
use anyhow::{Context, Result, ensure};
use futures::{
    FutureExt,
    channel::oneshot,
    future::{Shared, WeakShared},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::mpsc::{self, Receiver, SyncSender},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

pub(crate) struct MediaJob {
    pub kind: PlayerKind,
    pub cover: bool,
}

pub(crate) type MediaResult = Result<Snapshot>;

enum Request {
    Read {
        cover: bool,
        reply: oneshot::Sender<Reply>,
    },
    Control {
        command: Command,
        path: Option<PathBuf>,
        allow_launch: bool,
    },
}

const TIMEOUT: Duration = Duration::from_secs(15);
type Reply = Result<Snapshot, String>;
type Ticket = oneshot::Receiver<Reply>;
type QueueItem = (Instant, Request);

struct Worker {
    sender: SyncSender<QueueItem>,
    busy: Arc<Mutex<Option<Instant>>>,
    thread: thread::JoinHandle<()>,
    pending: Option<(bool, Instant, WeakShared<Ticket>)>,
}

impl Worker {
    fn spawn(kind: PlayerKind) -> Result<Self> {
        let (sender, rx) = mpsc::sync_channel(64);
        let busy = Arc::new(Mutex::new(Some(Instant::now())));
        let status = busy.clone();
        let thread = thread::Builder::new()
            .name(format!("NowPlaying-{kind:?}"))
            .spawn(move || run(kind, rx, status))?;
        Ok(Self {
            sender,
            busy,
            thread,
            pending: None,
        })
    }

    fn send(&mut self, request: Request) -> Result<()> {
        self.sender
            .try_send((Instant::now(), request))
            .map_err(|_| anyhow::anyhow!("NowPlaying worker busy or disconnected"))?;
        self.pending = None;
        Ok(())
    }

    fn read(&mut self, cover: bool) -> Result<Shared<Ticket>> {
        if let Some((has_cover, at, ticket)) = &self.pending
            && (!cover || *has_cover)
            && at.elapsed() < TIMEOUT
            && let Some(active) = ticket.upgrade()
            && active.peek().is_none()
        {
            return Ok(active);
        }
        let (reply, receiver) = oneshot::channel();
        self.send(Request::Read { cover, reply })?;
        let ticket = receiver.shared();
        self.pending = ticket.downgrade().map(|weak| (cover, Instant::now(), weak));
        Ok(ticket)
    }
}

#[derive(Default)]
struct Slot {
    current: Option<Worker>,
    retired: Option<thread::JoinHandle<()>>,
}

impl Slot {
    fn worker(&mut self, kind: PlayerKind) -> Result<&mut Worker> {
        if let Some(worker) = &self.current {
            if worker.thread.is_finished() {
                self.current = None;
            } else if worker
                .busy
                .lock()
                .unwrap()
                .is_some_and(|at| at.elapsed() >= TIMEOUT)
            {
                ensure!(
                    self.retired
                        .as_ref()
                        .is_none_or(thread::JoinHandle::is_finished),
                    "NowPlaying worker recovery limit reached"
                );
                self.retired = self.current.take().map(|worker| worker.thread);
            }
        }
        if self.current.is_none() {
            self.current = Some(Worker::spawn(kind)?);
        }
        Ok(self.current.as_mut().unwrap())
    }
}

#[derive(Default)]
pub(crate) struct Workers(RefCell<HashMap<PlayerKind, Slot>>);

fn submit<T>(
    pool: &Workers,
    kind: PlayerKind,
    action: impl FnOnce(&mut Worker) -> Result<T>,
) -> Result<T> {
    match kind {
        PlayerKind::Cad | PlayerKind::Foobar2000 => {
            ensure_cad_window().context("CAD notification window")?;
        }
        PlayerKind::Wlm => {
            ensure_wlm_window().context("WLM notification window")?;
        }
        _ => {}
    }
    let workers = &mut *pool.0.borrow_mut();
    let key = if kind == PlayerKind::Foobar2000 {
        PlayerKind::Cad
    } else {
        kind
    };
    action(workers.entry(key).or_default().worker(key)?)
}

impl MediaJob {
    pub fn start(&self, services: &crate::measure::RuntimeServices) -> Result<Shared<Ticket>> {
        submit(&services.media.workers, self.kind, |worker| {
            worker.read(self.cover)
        })
    }

    pub async fn wait(ticket: Shared<Ticket>, executor: &gpui::BackgroundExecutor) -> MediaResult {
        let timer = executor.timer(TIMEOUT);
        match futures::future::select(ticket, timer).await {
            futures::future::Either::Left((result, _)) => result
                .context("player disconnected")?
                .map_err(anyhow::Error::msg),
            futures::future::Either::Right(_) => anyhow::bail!("player timed out"),
        }
    }
}

pub(super) fn control(
    pool: &Workers,
    kind: PlayerKind,
    command: Command,
    path: Option<PathBuf>,
    allow_launch: bool,
) -> Result<()> {
    submit(pool, kind, |worker| {
        worker.send(Request::Control {
            command,
            path,
            allow_launch,
        })
    })
}

fn run(kind: PlayerKind, requests: Receiver<QueueItem>, busy: Arc<Mutex<Option<Instant>>>) {
    let _com = match Com::enter() {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("NowPlaying COM: {error:#}");
            return;
        }
    };
    let mut backend = Backend::default();
    *busy.lock().unwrap() = None;
    for (at, request) in requests {
        if Arc::strong_count(&busy) == 1 {
            break;
        }
        if at.elapsed() >= TIMEOUT
            || matches!(&request, Request::Read {reply, ..} if reply.is_canceled())
        {
            continue;
        }
        *busy.lock().unwrap() = Some(at);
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
                let _ = reply.send(result.map_err(|error| error.to_string()));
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
        *busy.lock().unwrap() = None;
    }
    super::reset_itunes_app();
    super::reset_wmp_player();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stalled() -> Worker {
        let (sender, rx) = mpsc::sync_channel(64);
        Worker {
            sender,
            busy: Arc::new(Mutex::new(Some(Instant::now() - TIMEOUT))),
            thread: thread::spawn(move || while rx.recv().is_ok() {}),
            pending: None,
        }
    }

    #[test]
    fn shared_read_and_recovery_are_bounded() -> Result<()> {
        let mut worker = stalled();
        let first = worker.read(true)?;
        let second = worker.read(false)?;
        assert!(first.ptr_eq(&second));
        let mut slot = Slot {
            current: Some(worker),
            retired: None,
        };
        let replacement = slot.worker(PlayerKind::Wlm)?;
        assert!(replacement.pending.is_none());
        assert!(slot.retired.is_some());

        let blocker = stalled();
        let mut full = Slot {
            current: Some(stalled()),
            retired: Some(blocker.thread),
        };
        assert!(full.worker(PlayerKind::Wlm).is_err());
        drop(blocker.sender);
        full.retired.take().unwrap().join().unwrap();
        Ok(())
    }

    #[test]
    fn expired_read_is_discarded_before_player_access() {
        let worker = Worker::spawn(PlayerKind::Wlm).unwrap();
        let (reply, receiver) = oneshot::channel();
        worker
            .sender
            .send((
                Instant::now() - TIMEOUT,
                Request::Read {
                    cover: false,
                    reply,
                },
            ))
            .unwrap();
        assert!(futures::executor::block_on(receiver).is_err());
    }
}
