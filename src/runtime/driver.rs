mod batch;
mod window;
use super::Effects;
use crate::{
    bang::{self, Bang},
    measure::{Clock, Interrupted, Pass, ScriptCommand},
    section::Target,
    skin::Skin,
};
use anyhow::{Result, ensure};
pub use window::WindowEvent;

enum Step {
    Batch(crate::editor::Batch),
    Action(String, Vec<String>, crate::bang::Input),
    Script(String, Box<Bang>),
    Apply(String, Box<Bang>),
    Initialize(usize),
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
    fn count(&mut self, name: &str, count: usize) -> Result<()> {
        self.commands += count;
        ensure!(
            self.commands <= 1024,
            "action loop or command limit in [{name}]"
        );
        Ok(())
    }

    pub(super) fn script(&mut self, name: &str, commands: Vec<ScriptCommand>) -> Result<()> {
        for command in commands.into_iter().rev() {
            match command {
                ScriptCommand::Raw(text) => self.action(name, &text)?,
                ScriptCommand::Parsed(bang) => {
                    self.count(name, 1)?;
                    self.pending.push(Step::Script(name.into(), bang));
                }
            }
        }
        Ok(())
    }

    fn action(&mut self, name: &str, raw: &str) -> Result<()> {
        self.action_input(name, raw, None)
    }

    pub(super) fn action_input(
        &mut self,
        name: &str,
        raw: &str,
        input: crate::bang::Input,
    ) -> Result<()> {
        if raw.is_empty() {
            return Ok(());
        }
        let commands = bang::split_action(raw, name)?;
        self.count(name, commands.len())?;
        self.pending.push(Step::Action(
            name.into(),
            commands.into_iter().rev().map(str::to_owned).collect(),
            input,
        ));
        Ok(())
    }

    fn ordered_actions(&mut self, actions: &[crate::measure::DragDropAction]) -> Result<()> {
        for item in actions.iter().rev() {
            self.action(&item.name, &item.action)?;
        }
        Ok(())
    }

    pub(super) fn delay(&mut self, delay: std::time::Duration) {
        if let Some(Step::Action(section, commands, input)) = self.pending.pop()
            && !commands.is_empty()
        {
            let mut action = String::new();
            for command in commands.into_iter().rev() {
                action.push('[');
                action.push_str(&command);
                action.push(']');
            }
            self.effects
                .commands
                .push(super::Effect::Timer(crate::timer::Request::After {
                    section,
                    delay,
                    action,
                    input,
                }));
        }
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
            self.script(&trigger.name, trigger.commands)?;
        }
        Ok(())
    }

    pub(super) fn flush_pending(&mut self, skin: &mut Skin) -> Result<()> {
        let pending = std::mem::take(&mut skin.pending_commands);
        for (name, commands) in pending.into_iter().rev() {
            self.script(&name, commands)?;
        }
        Ok(())
    }

    pub(super) fn publish(
        &mut self,
        skin: &Skin,
        updates: &[crate::measure::MeasureUpdate],
    ) -> Result<()> {
        if updates.is_empty() {
            return Ok(());
        }
        for layer in skin.layers.iter().rev() {
            if layer.section.enabled("dynamicvariables")
                || layer.section.options.iter().any(|(key, binding)| {
                    key.starts_with("measurename")
                        && updates.iter().any(|u| u.name.eq_ignore_ascii_case(binding))
                })
            {
                self.meters(Target::Name(layer.section.name.clone()));
            }
        }
        for update in updates.iter().rev() {
            for action in update.actions.iter().rev() {
                self.action(&update.name, action)?;
            }
        }
        self.effects.redraw = true;
        Ok(())
    }

    fn run(
        mut self,
        skin: &mut Skin,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        self.flush_pending(skin)?;
        while let Some(step) = self.pending.pop() {
            match step {
                Step::Batch(batch) => self.advance_batch(batch, skin)?,
                Step::Initialize(start) => {
                    if let Some(init) = skin
                        .measures
                        .initialize_scripts(&skin.ini, start, clock, measure)?
                    {
                        self.pending.push(Step::Initialize(init.next));
                        self.script(&init.name, init.commands)?;
                    }
                }
                Step::Script(name, bang) => {
                    if !matches!(*bang, Bang::Delay(_))
                        && let Err(error) = skin.apply(*bang, &mut self, clock, measure)
                    {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                    if self.effects.close {
                        break;
                    }
                }
                Step::Apply(name, bang) => {
                    if let Err(error) = skin.apply(*bang, &mut self, clock, measure) {
                        let message = format!("{error:#}");
                        crate::debug::push_log("Error", name.clone(), message.clone());
                        eprintln!("[{name}] {message}");
                    }
                    if self.effects.close {
                        break;
                    }
                }
                Step::Start(target) => self.interrupt(
                    skin.measures
                        .update_measured(&skin.ini, clock, target, measure)?,
                )?,
                Step::Resume(pass) => {
                    self.interrupt(skin.measures.resume_measured(&skin.ini, *pass, measure)?)?
                }
                Step::Meters { index, target } => {
                    for i in index..skin.layers.len() {
                        let forced = match target.as_ref() {
                            Some(target) => {
                                if !skin.layers[i].section.matches(target) {
                                    continue;
                                }
                                skin.layers[i].section.force_ready();
                                true
                            }
                            None => false,
                        };
                        if !forced && !skin.layers[i].section.ready() {
                            skin.layers[i].section.due(None);
                            continue;
                        }
                        skin.layers[i].pending_layout = true;
                        let changed = skin.refresh_layer(i, false, measure)?;
                        if forced {
                            skin.layers[i].section.due(target.as_ref());
                        } else {
                            skin.layers[i].section.due(None);
                        }
                        self.effects.redraw |= changed && target.is_none();
                        let pending = std::mem::take(&mut skin.pending_commands);
                        let layer = &skin.layers[i];
                        let onupdate = layer
                            .section
                            .options
                            .get("onupdateaction")
                            .filter(|s| !s.is_empty())
                            .cloned();
                        let name = layer.section.name.clone();
                        if onupdate.is_some() || !pending.is_empty() {
                            if i + 1 < skin.layers.len() {
                                self.pending.push(Step::Meters {
                                    index: i + 1,
                                    target: target.clone(),
                                });
                            }
                            if let Some(action) = onupdate {
                                self.action(&name, &action)?;
                            }
                            for (name, commands) in pending.into_iter().rev() {
                                self.script(&name, commands)?;
                            }
                            break;
                        }
                    }
                }
                Step::Action(name, mut commands, input) => {
                    let Some(command) = commands.pop() else {
                        continue;
                    };
                    let (bang, inline) = {
                        let resolver = skin.measures.resolver_measured(&skin.ini, measure);
                        let bang = match Bang::parse_input_with_custom(
                            &command,
                            &name,
                            &skin.measures.values,
                            &skin.ini,
                            input.as_deref(),
                            Some(&resolver),
                        ) {
                            Ok(bang) => bang,
                            Err(error) => {
                                let message = format!("{error:#}");
                                crate::debug::push_log("Error", name.clone(), message.clone());
                                eprintln!("[{name}] {message}");
                                if !commands.is_empty() {
                                    self.pending
                                        .push(Step::Action(name.clone(), commands, input));
                                }
                                continue;
                            }
                        };
                        (bang, resolver.take_commands())
                    };
                    if !commands.is_empty() || matches!(bang, Bang::Delay(_)) {
                        self.pending
                            .push(Step::Action(name.clone(), commands, input));
                    }
                    self.pending.push(Step::Apply(name.clone(), Box::new(bang)));
                    self.script(&name, inline)?;
                }
            }
        }
        Ok(self.effects)
    }
}

impl Skin {
    pub fn tick(&mut self, clock: Clock) -> Result<Effects> {
        self.tick_measured(clock, None)
    }

    pub fn tick_measured(
        &mut self,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        self.advance_skipped();
        let mut work = Work::default();
        let initial = !self.initialized;
        if initial && let Some(command) = self.config.get("onrefreshaction") {
            work.action("rainmeter", command)?;
        }
        work.cycle(self)?;
        if initial {
            work.pending.push(Step::Initialize(0));
        }
        let effects = work.run(self, clock, measure)?;
        self.initialized = true;
        Ok(effects)
    }

    #[cfg(test)]
    pub fn execute(&mut self, action: &str, current: &str, clock: Clock) -> Result<Effects> {
        self.execute_measured(action, current, clock, None)
    }

    pub fn execute_measured(
        &mut self,
        action: &str,
        current: &str,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let input = self
            .layers
            .iter()
            .find(|l| l.section.name.eq_ignore_ascii_case(current))
            .and_then(|l| l.meter.edit.as_ref())
            .map(|field| field.inputs().map(Into::into))
            .transpose()?;
        self.execute_input_measured(action, current, clock, input, measure)
    }

    #[cfg(test)]
    pub fn execute_input(
        &mut self,
        action: &str,
        current: &str,
        clock: Clock,
        input: crate::bang::Input,
    ) -> Result<Effects> {
        self.execute_input_measured(action, current, clock, input, None)
    }

    pub fn execute_input_measured(
        &mut self,
        action: &str,
        current: &str,
        clock: Clock,
        input: crate::bang::Input,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let mut work = Work::default();
        work.action_input(current, action, input)?;
        work.run(self, clock, measure)
    }

    pub fn receive(&mut self, command: Bang, clock: Clock) -> Result<Effects> {
        self.receive_measured(command, clock, None)
    }

    pub fn receive_measured(
        &mut self,
        command: Bang,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let mut work = Work::default();
        self.apply(command, &mut work, clock, measure)?;
        work.run(self, clock, measure)
    }

    #[cfg(test)]
    pub fn after_fetch(
        &mut self,
        updates: Vec<crate::measure::MeasureUpdate>,
        clock: Clock,
    ) -> Result<Effects> {
        self.after_fetch_measured(updates, clock, None)
    }

    pub fn after_fetch_measured(
        &mut self,
        updates: Vec<crate::measure::MeasureUpdate>,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let mut work = Work::default();
        work.publish(self, &updates)?;
        work.run(self, clock, measure)
    }

    fn dragdrop_layers(&self) -> Vec<(String, [f32; 4])> {
        self.layers
            .iter()
            .map(|layer| {
                let meter = &layer.meter;
                (
                    layer.section.name.clone(),
                    [meter.x, meter.y, meter.w, meter.h],
                )
            })
            .collect()
    }

    pub fn dragdrop_effect(&self, local: [f32; 2]) -> Result<u32> {
        let layers = self.dragdrop_layers();
        self.measures
            .dragdrop_effect(local, [self.width, self.height], &layers)
    }

    #[cfg(test)]
    pub fn dragdrop_move(
        &mut self,
        paths: &[std::path::PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        enter_only: bool,
        clock: Clock,
    ) -> Result<Effects> {
        self.dragdrop_move_measured(paths, local, screen, enter_only, clock, None)
    }

    pub fn dragdrop_move_measured(
        &mut self,
        paths: &[std::path::PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        enter_only: bool,
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let layers = self.dragdrop_layers();
        let actions = self.measures.dragdrop_move(
            paths,
            local,
            screen,
            enter_only,
            [self.width, self.height],
            &layers,
        )?;
        let mut work = Work::default();
        work.ordered_actions(&actions)?;
        work.run(self, clock, measure)
    }

    #[cfg(test)]
    pub fn dragdrop_drop(
        &mut self,
        paths: &[std::path::PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        clock: Clock,
    ) -> Result<Effects> {
        self.dragdrop_drop_measured(paths, local, screen, clock, None)
    }

    pub fn dragdrop_drop_measured(
        &mut self,
        paths: &[std::path::PathBuf],
        local: [f32; 2],
        screen: [i32; 2],
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let layers = self.dragdrop_layers();
        let updates = self.measures.dragdrop_drop(
            paths,
            local,
            screen,
            [self.width, self.height],
            &layers,
        )?;
        let mut work = Work::default();
        work.publish(self, &updates)?;
        work.run(self, clock, measure)
    }

    #[cfg(test)]
    pub fn dragdrop_leave(
        &mut self,
        paths: &[std::path::PathBuf],
        clock: Clock,
    ) -> Result<Effects> {
        self.dragdrop_leave_measured(paths, clock, None)
    }

    pub fn dragdrop_leave_measured(
        &mut self,
        paths: &[std::path::PathBuf],
        clock: Clock,
        measure: Option<&crate::measure::TextMeasure<'_>>,
    ) -> Result<Effects> {
        let actions = self.measures.dragdrop_leave(paths);
        let mut work = Work::default();
        work.ordered_actions(&actions)?;
        work.run(self, clock, measure)
    }
}
