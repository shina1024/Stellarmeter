use super::{List, Request, Step};
use crate::Widget;
use gpui::{Context, Task, Window};
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Hash, PartialEq, Eq)]
enum Key {
    Delay(u64),
    List(List),
}

#[derive(Default)]
pub struct Timers {
    sequence: u64,
    running: HashMap<Key, (u64, Task<()>)>,
}

impl Timers {
    pub fn clear(&mut self) {
        self.running.clear();
    }

    fn owns(&self, key: &Key, id: u64) -> bool {
        self.running
            .get(key)
            .is_some_and(|(active, _)| *active == id)
    }
}

impl Widget {
    pub fn schedule(&mut self, request: Request, window: &Window, cx: &mut Context<Self>) {
        self.timers.sequence = self.timers.sequence.wrapping_add(1);
        let id = self.timers.sequence;
        let mut input = None;
        let (key, section, steps) = match request {
            Request::Stop(list) => {
                self.timers.running.remove(&Key::List(list));
                return;
            }
            Request::Execute { list, steps, quiet } => {
                let key = Key::List(list.clone());
                if self.timers.running.contains_key(&key) {
                    if !quiet {
                        eprintln!("[{}] ActionList{} is running", list.name, list.index);
                    }
                    return;
                }
                (key, list.name, steps)
            }
            Request::After {
                section,
                delay,
                action,
                input: captured,
            } => {
                input = captured;
                (
                    Key::Delay(id),
                    section,
                    vec![Step::Wait(delay), Step::Inline(action)],
                )
            }
        };
        if self.timers.running.len() >= 1024 {
            eprintln!("Too many pending skin timers");
            return;
        }
        let owner = key.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            for step in steps {
                let (name, interval, count) = match &step {
                    Step::Wait(delay) => {
                        cx.background_executor().timer(*delay).await;
                        continue;
                    }
                    Step::Run {
                        key,
                        interval,
                        count,
                    } => (key, *interval, *count),
                    Step::Inline(action) => (action, Duration::ZERO, 1),
                };
                for index in 0..count {
                    if index > 0 {
                        cx.background_executor()
                            .timer(interval.max(Duration::from_millis(1)))
                            .await;
                    }
                    let running = this.update_in(cx, |widget, window, cx| {
                        if !widget.timers.owns(&owner, id) {
                            return false;
                        }
                        let command = if matches!(step, Step::Inline(_)) {
                            Some(name.clone())
                        } else {
                            widget
                                .skin
                                .measures
                                .action_timer(&section)
                                .filter(|s| !s.enabled("disabled") && !s.enabled("paused"))
                                .and_then(|s| s.options.get(name))
                                .cloned()
                        };
                        if let Some(command) = command {
                            if input.is_some() {
                                let result = {
                                    let measure = |label: &crate::meter::Label,
                                                   text: &str,
                                                   wrap: Option<f32>,
                                                   accurate: bool|
                                     -> anyhow::Result<(f32, f32)> {
                                        Ok(crate::view::measure_text(
                                            window, label, text, wrap, accurate,
                                        ))
                                    };
                                    widget.skin.execute_input_measured(
                                        &command,
                                        &section,
                                        widget.clock(),
                                        input.clone(),
                                        Some(&measure),
                                    )
                                };
                                match result {
                                    Ok(effects) => widget.apply_effects(effects, window, cx),
                                    Err(error) => {
                                        eprintln!("[{section}] delayed action: {error:#}")
                                    }
                                }
                            } else {
                                widget.run_action(&section, &command, window, cx);
                            }
                        }
                        widget.timers.owns(&owner, id)
                    });
                    if !matches!(running, Ok(true)) {
                        return;
                    }
                }
            }
            let _ = this.update_in(cx, |widget, _, _| {
                if widget.timers.owns(&owner, id) {
                    widget.timers.running.remove(&owner);
                }
            });
        });
        self.timers.running.insert(key, (id, task));
    }
}
