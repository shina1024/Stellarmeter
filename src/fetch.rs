use crate::{Widget, measure::Request, section::Target};
use anyhow::Result;
use gpui::{AppContext, Context};
use std::sync::Arc;

impl Widget {
    pub fn fetch(&mut self, cx: &mut Context<Self>) {
        for (name, job) in self.skin.measures.requests(self.allow_web) {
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
            let task = cx.spawn(async move |this, cx| {
                let result = worker.await;
                let _ = this.update(cx, |widget, cx| {
                    widget.jobs.remove(&name);
                    if let Err(error) = &result {
                        eprintln!("[{name}] WebParser: {error:#}");
                    }
                    match widget.complete(&name, &job, result.ok().as_deref()) {
                        Ok(true) => cx.notify(),
                        Ok(false) => {}
                        Err(error) => eprintln!("[{name}] WebParser: {error:#}"),
                    }
                });
            });
            self.jobs.insert(key, (active, task));
        }
    }

    fn complete(
        &mut self,
        name: &str,
        job: &Arc<Request>,
        response: Option<&[String]>,
    ) -> Result<bool> {
        let updated = self.skin.measures.receive(name, job, response)?;
        if updated.is_empty() {
            return Ok(false);
        }
        let targets: Vec<_> = self
            .skin
            .layers
            .iter()
            .filter(|layer| {
                layer.section.enabled("dynamicvariables")
                    || layer.section.options.iter().any(|(key, binding)| {
                        key.starts_with("measurename")
                            && updated.iter().any(|n| n.eq_ignore_ascii_case(binding))
                    })
            })
            .map(|layer| Target::Name(layer.section.name.clone()))
            .collect();
        let mut changed = false;
        for target in targets {
            changed |= self.skin.update_meters(Some(&target))?;
        }
        Ok(changed)
    }
}
