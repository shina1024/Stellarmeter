use crate::Widget;
use gpui::{AppContext, Context, Window};
use std::sync::Arc;

impl Widget {
    pub fn fetch(&mut self, window: &Window, cx: &mut Context<Self>) {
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
                    if let Err(error) | Ok(crate::measure::Response::ParseError(error)) = &result {
                        eprintln!("[{name}] WebParser: {error:#}");
                    }
                    let response = result.ok();
                    let updated = widget.skin.measures.receive(&name, &job, response.as_ref());
                    let clock = widget.clock();
                    match updated.and_then(|changes| {
                        if changes.is_empty() {
                            Ok(None)
                        } else {
                            widget.skin.after_fetch(changes, clock).map(Some)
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
    }
}
