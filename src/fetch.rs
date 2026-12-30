use crate::{
    Widget,
    measure::files::{Scan, Snapshot},
    runtime::Effects,
};
use gpui::{AppContext, Context, Window};
use std::sync::Arc;

fn finish_updates(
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

pub struct Scanned {
    name: String,
    job: Arc<Scan>,
    result: anyhow::Result<Snapshot>,
}

impl Widget {
    pub fn scan_files<T: 'static>(
        &mut self,
        window: &Window,
        cx: &mut Context<T>,
        ready: fn(&mut T, Scanned, &mut Window, &mut Context<T>),
    ) {
        for (name, job) in self.skin.measures.scans() {
            let request = job.clone();
            let worker = cx.background_spawn(async move { request.run() });
            cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    ready(this, Scanned { name, job, result }, window, cx);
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
        let result = scan.result.unwrap_or_else(|error| {
            eprintln!("[{}] File scan: {error:#}", scan.name);
            Snapshot::Missing
        });
        let updates = self
            .skin
            .measures
            .scanned(&self.skin.ini, &scan.name, &scan.job, result)?;
        if updates.is_empty() {
            return Ok(None);
        }
        finish_updates(self, window, updates)
    }

    pub fn fetch(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.scan_files(window, cx, |this, scan, window, cx| {
            match this.finish_scan(scan, window) {
                Ok(Some(effects)) => this.apply_effects(effects, window, cx),
                Ok(None) => {}
                Err(error) => eprintln!("File measure: {error:#}"),
            }
        });
        self.jobs
            .retain(|name, (job, _)| self.skin.measures.request_owner(name, job).is_some());
        for (name, job) in self.skin.measures.requests(self.flags.allow_web) {
            if self
                .jobs
                .get(&name)
                .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
            {
                continue;
            }
            let request = job.clone();
            let worker = cx.background_spawn(async move { request.fetch() });
            let key = name.clone();
            let active = job.clone();
            let task = cx.spawn_in(window, async move |this, cx| {
                let result = worker.await;
                let _ = this.update_in(cx, |widget, window, cx| {
                    if !widget
                        .jobs
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.jobs.remove(&name);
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
            self.jobs.insert(key, (active, task));
        }
        self.pings
            .retain(|name, (job, _)| self.skin.measures.ping_owner(name, job).is_some());
        for (name, job) in self.skin.measures.pings(self.flags.allow_web) {
            if self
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
                        .pings
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.pings.remove(&name);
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
            self.pings.insert(key, (active, task));
        }
        self.runs
            .retain(|name, (job, _)| self.skin.measures.run_owner(name, job).is_some());
        for (name, job) in self.skin.measures.runs(self.flags.allow_launch) {
            if self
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
                        .runs
                        .get(&name)
                        .is_some_and(|(active, _)| Arc::ptr_eq(active, &job))
                    {
                        return;
                    }
                    widget.runs.remove(&name);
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
            self.runs.insert(key, (active, task));
        }
    }
}
