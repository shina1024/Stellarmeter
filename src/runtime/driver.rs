use super::Effects;
use crate::{
    bang::{self, Bang},
    measure::{Clock, Interrupted, Pass},
    section::Target,
    skin::Skin,
};
use anyhow::{Context, Result, ensure};

enum Step {
    Command(String, String),
    Start(Option<Target>),
    Resume(Box<Pass>),
    Meters {
        index: usize,
        target: Option<Target>,
    },
}

#[derive(Default)]
pub(super) struct Work {
    pub(super) effects: Effects,
    pending: Vec<Step>,
    commands: usize,
}

impl Work {
    fn action(&mut self, name: &str, raw: &str) -> Result<()> {
        if raw.is_empty() {
            return Ok(());
        }
        for command in bang::split(raw)?.into_iter().rev() {
            self.commands += 1;
            ensure!(
                self.commands <= 1024,
                "action loop or command limit in [{name}]"
            );
            self.pending
                .push(Step::Command(name.into(), command.into()));
        }
        Ok(())
    }

    pub(super) fn measures(&mut self, target: Target) {
        self.pending.push(Step::Start(Some(target)));
    }
    pub(super) fn meters(&mut self, target: Target) {
        self.pending.push(Step::Meters {
            index: 0,
            target: Some(target),
        });
    }
    pub(super) fn cycle(&mut self, skin: &Skin) -> Result<()> {
        if let Some(action) = skin.config.get("onupdateaction") {
            self.action("rainmeter", action)?;
        }
        self.pending.push(Step::Meters {
            index: 0,
            target: None,
        });
        self.pending.push(Step::Start(None));
        Ok(())
    }

    fn interrupt(&mut self, trigger: Option<Interrupted>) -> Result<()> {
        if let Some(trigger) = trigger {
            self.pending.push(Step::Resume(Box::new(trigger.pass)));
            for action in trigger.actions.iter().rev() {
                self.action(&trigger.name, action)?;
            }
        }
        Ok(())
    }

    fn run(mut self, skin: &mut Skin, clock: Clock) -> Result<Effects> {
        while let Some(step) = self.pending.pop() {
            match step {
                Step::Start(target) => {
                    self.interrupt(skin.measures.update(&skin.ini, clock, target)?)?
                }
                Step::Resume(pass) => self.interrupt(skin.measures.resume(&skin.ini, *pass)?)?,
                Step::Meters { index, target } => {
                    for i in index..skin.layers.len() {
                        let (before, rest) = skin.layers.split_at_mut(i);
                        let layer = &mut rest[0];
                        if !layer.section.due(target.as_ref()) {
                            continue;
                        }
                        let changed =
                            layer.update(&skin.ini, before.last(), &skin.measures.values)?;
                        if changed {
                            skin.ini
                                .meters
                                .insert(layer.section.name.clone(), layer.bounds());
                        }
                        self.effects.redraw |= changed && target.is_none();
                        if let Some(action) = layer
                            .section
                            .options
                            .get("onupdateaction")
                            .filter(|s| !s.is_empty())
                        {
                            self.pending.push(Step::Meters {
                                index: i + 1,
                                target,
                            });
                            self.action(&layer.section.name, action)?;
                            break;
                        }
                    }
                }
                Step::Command(name, command) => {
                    let bang = Bang::parse(&command, &name, &skin.measures.values, &skin.ini)
                        .with_context(|| format!("action in [{name}]"))?;
                    skin.apply(bang, &mut self)?;
                    if self.effects.close {
                        break;
                    }
                }
            }
        }
        Ok(self.effects)
    }
}

impl Skin {
    pub fn tick(&mut self, clock: Clock) -> Result<Effects> {
        let mut work = Work::default();
        let initial = !self.initialized;
        if initial && let Some(command) = self.config.get("onrefreshaction") {
            work.action("rainmeter", command)?;
        }
        work.cycle(self)?;
        let effects = work.run(self, clock)?;
        self.initialized = true;
        ensure!(
            !(initial && effects.refresh),
            "recursive refresh during skin initialization"
        );
        Ok(effects)
    }

    pub fn execute(&mut self, action: &str, current: &str, clock: Clock) -> Result<Effects> {
        let mut work = Work::default();
        work.action(current, action)?;
        work.run(self, clock)
    }

    pub fn receive(&mut self, command: Bang, clock: Clock) -> Result<Effects> {
        let mut work = Work::default();
        self.apply(command, &mut work)?;
        work.run(self, clock)
    }

    pub fn after_fetch(
        &mut self,
        updates: Vec<crate::measure::WebUpdate>,
        clock: Clock,
    ) -> Result<Effects> {
        let mut work = Work::default();
        for layer in self.layers.iter().rev() {
            if layer.section.enabled("dynamicvariables")
                || layer.section.options.iter().any(|(key, binding)| {
                    key.starts_with("measurename")
                        && updates.iter().any(|u| u.name.eq_ignore_ascii_case(binding))
                })
            {
                work.meters(Target::Name(layer.section.name.clone()));
            }
        }
        for update in updates.iter().rev() {
            for action in update.actions.iter().rev() {
                work.action(&update.name, action)?;
            }
        }
        work.effects.redraw = true;
        work.run(self, clock)
    }
}
