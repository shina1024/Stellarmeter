use crate::{
    Widget,
    measure::files::{Scan, Snapshot},
    runtime::Effects,
};
use gpui::{AppContext, Context, Window};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct BackgroundJobs {
    web: std::collections::HashMap<String, (Arc<crate::measure::Request>, gpui::Task<()>)>,
    pings: std::collections::HashMap<String, (Arc<crate::measure::PingJob>, gpui::Task<()>)>,
    runs: std::collections::HashMap<String, (Arc<crate::measure::RunJob>, gpui::Task<()>)>,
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
            let receiver = job.start();
            cx.spawn_in(window, async move |this, cx| {
                let result = match receiver {
                    Err(error) => Err(error),
                    Ok(receiver) => {
                        let start = std::time::Instant::now();
                        loop {
                            match receiver.try_recv() {
                                Ok(result) => break result,
                                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                                    break Err(anyhow::anyhow!("player disconnected"));
                                }
                                Err(std::sync::mpsc::TryRecvError::Empty) => {
                                    if Arc::strong_count(&job) == 1 {
                                        return;
                                    }
                                    if start.elapsed().as_secs() >= 15 {
                                        break Err(anyhow::anyhow!("player timed out"));
                                    }
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(16))
                                        .await;
                                }
                            }
                        }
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
        self.jobs
            .web
            .retain(|name, (job, _)| self.skin.measures.request_owner(name, job).is_some());
        for (name, job) in self
            .skin
            .measures
            .requests(self.flags.permissions.allow_web)
        {
            if self
                .jobs
                .web
                .get(&name)
                .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
            {
                continue;
            }
            let request = job.clone();
            let permissions = self.flags.permissions;
            let skin = self.path.clone();
            let worker = cx.background_spawn(async move {
                request.prepare(
                    permissions,
                    skin.parent().unwrap_or(std::path::Path::new(".")),
                )
            });
            let key = name.clone();
            let active = job.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |widget, window, cx| {
                    if !widget
                        .jobs
                        .web
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.jobs.web.remove(&name);
                    if widget.closing || widget.skin.measures.request_owner(&name, &job).is_none() {
                        return;
                    }
                    let result = result.map(|pending| pending.publish());
                    if let Err(error)
                    | Ok(crate::measure::Response::ParseError(error))
                    | Ok(crate::measure::Response::DownloadError(error)) = &result
                    {
                        eprintln!("[{name}] WebParser: {error:#}");
                    }
                    let response = result.ok();
                    let updated = widget.skin.measures.receive(
                        &widget.skin.ini,
                        &name,
                        &job,
                        response.as_ref(),
                    );
                    match updated.and_then(|changes| {
                        if changes.is_empty() {
                            Ok(None)
                        } else {
                            finish_updates(widget, window, changes)
                        }
                    }) {
                        Ok(Some(effects)) => widget.apply_effects(effects, window, cx),
                        Ok(None) => {}
                        Err(error) => eprintln!("[{name}] WebParser: {error:#}"),
                    }
                });
            });
            self.jobs.web.insert(key, (active, task));
        }
        self.jobs
            .pings
            .retain(|name, (job, _)| self.skin.measures.ping_owner(name, job).is_some());
        for (name, job) in self.skin.measures.pings(self.flags.permissions.allow_web) {
            if self
                .jobs
                .pings
                .get(&name)
                .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
            {
                continue;
            }
            let request = job.clone();
            let worker = cx.background_spawn(async move { request.run() });
            let key = name.clone();
            let active = job.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |widget, window, cx| {
                    if !widget
                        .jobs
                        .pings
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.jobs.pings.remove(&name);
                    let updated =
                        widget
                            .skin
                            .measures
                            .receive_ping(&widget.skin.ini, &name, &job, result);
                    match updated.and_then(|changes| {
                        if changes.is_empty() {
                            Ok(None)
                        } else {
                            finish_updates(widget, window, changes)
                        }
                    }) {
                        Ok(Some(effects)) => widget.apply_effects(effects, window, cx),
                        Ok(None) => {}
                        Err(error) => eprintln!("[{name}] Ping: {error:#}"),
                    }
                });
            });
            self.jobs.pings.insert(key, (active, task));
        }
        self.jobs
            .runs
            .retain(|name, (job, _)| self.skin.measures.run_owner(name, job).is_some());
        for (name, job) in self.skin.measures.runs(self.flags.permissions.allow_launch) {
            if self
                .jobs
                .runs
                .get(&name)
                .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
            {
                continue;
            }
            let request = job.clone();
            let worker = cx.background_spawn(async move { request.run() });
            let key = name.clone();
            let active = job.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |widget, window, cx| {
                    if !widget
                        .jobs
                        .runs
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.jobs.runs.remove(&name);
                    let updated =
                        widget
                            .skin
                            .measures
                            .receive_run(&widget.skin.ini, &name, &job, result);
                    match updated.and_then(|changes| {
                        if changes.is_empty() {
                            Ok(None)
                        } else {
                            finish_updates(widget, window, changes)
                        }
                    }) {
                        Ok(Some(effects)) => widget.apply_effects(effects, window, cx),
                        Ok(None) => {}
                        Err(error) => eprintln!("[{name}] RunCommand: {error:#}"),
                    }
                });
            });
            self.jobs.runs.insert(key, (active, task));
        }
    }
}
