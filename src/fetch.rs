use crate::{
    Widget,
    measure::files::{Scan, Snapshot},
    runtime::Effects,
};
use gpui::{AppContext, Context, Window};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct BackgroundJobs {
    web: JobRegistry<crate::measure::Request>,
    pings: JobRegistry<crate::measure::PingJob>,
    runs: JobRegistry<crate::measure::RunJob>,
}

struct JobRegistry<J> {
    active: std::collections::HashMap<String, (Arc<J>, gpui::Task<()>)>,
}

impl<J> Default for JobRegistry<J> {
    fn default() -> Self {
        Self {
            active: Default::default(),
        }
    }
}

type Receive<J, R> = fn(
    &mut crate::skin::Skin,
    &str,
    &Arc<J>,
    R,
) -> anyhow::Result<Vec<crate::measure::MeasureUpdate>>;

struct Jobs<J> {
    label: &'static str,
    registry: fn(&mut BackgroundJobs) -> &mut JobRegistry<J>,
    owner: fn(&crate::measure::Measures, &str, &Arc<J>) -> Option<usize>,
}

impl<J: Send + Sync + 'static> Jobs<J> {
    fn sync<R: Send + 'static>(
        self,
        widget: &mut Widget,
        window: &Window,
        cx: &mut Context<Widget>,
        pending: Vec<(String, Arc<J>)>,
        run: impl Fn(&J) -> R + Clone + Send + 'static,
        receive: Receive<J, R>,
    ) {
        let Self {
            label,
            registry,
            owner,
        } = self;
        let active = &mut registry(&mut widget.jobs).active;
        active.retain(|name, (job, _)| owner(&widget.skin.measures, name, job).is_some());
        for (name, job) in pending {
            if active
                .get(&name)
                .is_some_and(|(old, _)| Arc::ptr_eq(old, &job))
            {
                continue;
            }
            let request = job.clone();
            let execute = run.clone();
            let worker = cx.background_spawn(async move { execute(&request) });
            let key = name.clone();
            let current = job.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |widget, window, cx| {
                    let active = &mut registry(&mut widget.jobs).active;
                    if !active
                        .get(&name)
                        .is_some_and(|(old, _)| Arc::ptr_eq(old, &job))
                    {
                        return;
                    }
                    active.remove(&name);
                    if widget.closing || owner(&widget.skin.measures, &name, &job).is_none() {
                        return;
                    }
                    match receive(&mut widget.skin, &name, &job, result).and_then(|changes| {
                        if changes.is_empty() {
                            Ok(None)
                        } else {
                            finish_updates(widget, window, changes)
                        }
                    }) {
                        Ok(Some(effects)) => widget.apply_effects(effects, window, cx),
                        Ok(None) => {}
                        Err(error) => eprintln!("[{name}] {label}: {error:#}"),
                    }
                });
            });
            active.insert(key, (current, task));
        }
    }
}

pub(crate) fn finish_updates(
    widget: &mut Widget,
    window: &Window,
    updates: Vec<crate::measure::MeasureUpdate>,
) -> anyhow::Result<Option<Effects>> {
    let clock = widget.clock();
    let measure = |label: &crate::meter::Label,
                   text: &str,
                   wrap: Option<f32>,
                   accurate: bool|
     -> anyhow::Result<(f32, f32)> {
        Ok(crate::view::measure_text(
            window, label, text, wrap, accurate,
        ))
    };
    widget
        .skin
        .after_fetch_measured(updates, clock, Some(&measure))
        .map(Some)
}

pub enum Scanned {
    Media(Arc<crate::measure::MediaJob>, crate::measure::MediaResult),
    Files {
        name: String,
        job: Arc<Scan>,
        result: anyhow::Result<Snapshot>,
    },
}

impl Widget {
    pub fn poll_sources<T: 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<T>,
        ready: fn(&mut T, Scanned, &mut Window, &mut Context<T>),
    ) {
        for job in self.skin.measures.media_jobs() {
            let receiver = job.start(&self.skin.measures.services);
            cx.spawn_in(window, async move |this, cx| {
                let result = match receiver {
                    Err(error) => Err(error),
                    Ok(ticket) => {
                        crate::measure::MediaJob::wait(ticket, cx.background_executor()).await
                    }
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    ready(this, Scanned::Media(job, result), window, cx)
                });
            })
            .detach();
        }
        for (name, job) in self.skin.measures.scans() {
            let request = job.clone();
            let worker = cx.background_spawn(async move { request.run() });
            cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    ready(this, Scanned::Files { name, job, result }, window, cx);
                });
            })
            .detach();
        }
    }

    pub fn finish_scan(
        &mut self,
        scan: Scanned,
        window: &Window,
    ) -> anyhow::Result<Option<Effects>> {
        let updates = match scan {
            Scanned::Media(job, result) => {
                self.skin
                    .measures
                    .receive_media(&self.skin.ini, &job, result)?
            }
            Scanned::Files { name, job, result } => {
                let snapshot = result.unwrap_or_else(|error| {
                    eprintln!("[{name}] File scan: {error:#}");
                    Snapshot::Missing
                });
                self.skin
                    .measures
                    .scanned(&self.skin.ini, &name, &job, snapshot)?
            }
        };
        if updates.is_empty() {
            return Ok(None);
        }
        finish_updates(self, window, updates)
    }

    pub fn fetch(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.poll_sources(window, cx, |this, scan, window, cx| {
            match this.finish_scan(scan, window) {
                Ok(Some(effects)) => this.apply_effects(effects, window, cx),
                Ok(None) => {}
                Err(error) => eprintln!("Background measure: {error:#}"),
            }
        });
        use crate::measure::{Measures, Response};
        let permissions = self.skin.measures.permissions;
        let path = self.path.clone();
        let pending = self.skin.measures.requests();
        Jobs {
            label: "WebParser",
            registry: |jobs| &mut jobs.web,
            owner: Measures::request_owner,
        }
        .sync(
            self,
            window,
            cx,
            pending,
            move |request| {
                request.prepare(
                    permissions,
                    path.parent().unwrap_or(std::path::Path::new(".")),
                )
            },
            |skin, name, job, result| {
                let result = result.map(|pending| pending.publish());
                if let Err(error)
                | Ok(Response::ParseError(error) | Response::DownloadError(error)) = &result
                {
                    eprintln!("[{name}] WebParser: {error:#}");
                }
                skin.measures
                    .receive(&skin.ini, name, job, result.ok().as_ref())
            },
        );
        let pending = self.skin.measures.pings();
        Jobs {
            label: "Ping",
            registry: |jobs| &mut jobs.pings,
            owner: Measures::ping_owner,
        }
        .sync(
            self,
            window,
            cx,
            pending,
            |job| job.run(),
            |skin, name, job, result| skin.measures.receive_ping(&skin.ini, name, job, result),
        );
        let pending = self.skin.measures.runs();
        Jobs {
            label: "RunCommand",
            registry: |jobs| &mut jobs.runs,
            owner: Measures::run_owner,
        }
        .sync(
            self,
            window,
            cx,
            pending,
            |job| job.run(),
            |skin, name, job, result| skin.measures.receive_run(&skin.ini, name, job, result),
        );
    }
}
