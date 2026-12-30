use super::{Bang, Clock, Effects, Skin, Step, Work};
use crate::editor::{Batch, InputAction, Prompt};
use anyhow::Result;

impl Work {
    pub(in crate::runtime) fn batch(&mut self, batch: Batch) {
        self.pending.push(Step::Batch(batch));
    }

    pub(super) fn advance_batch(&mut self, mut batch: Batch, skin: &mut Skin) -> Result<()> {
        if self.effects.refresh || self.effects.close || self.effects.editor.is_some() {
            return Ok(());
        }
        if let Some((action, overrides)) = batch.next()? {
            if let InputAction::Command(command) = &action
                && !command.contains("$UserInput$")
            {
                let name = batch.name.clone();
                self.batch(batch);
                self.action(&name, command)?;
            } else {
                self.effects.editor = Some(Box::new(batch.prompt(action, overrides, skin)?));
            }
        }
        Ok(())
    }
}

impl Skin {
    pub fn submit_input(&mut self, prompt: Prompt, value: String, clock: Clock) -> Result<Effects> {
        let mut work = Work::default();
        work.batch(prompt.remaining);
        match prompt.action {
            InputAction::Variable(key) => {
                self.measures.set_input(&prompt.name, value.clone())?;
                if !key.is_empty() {
                    work.pending.push(Step::Apply(
                        prompt.name,
                        Box::new(Bang::Variable(key, value)),
                    ));
                }
            }
            InputAction::Command(command) => {
                self.measures.set_input(&prompt.name, value)?;
                work.action(&prompt.name, &command)?;
            }
        }
        work.run(self, clock, None)
    }
}
