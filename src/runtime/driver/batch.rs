use super::{Clock, Effects, Skin, Step, Work};
use crate::editor::{Batch, Prompt};
use anyhow::Result;

impl Work {
    pub(in crate::runtime) fn batch(&mut self, batch: Batch) {
        self.pending.push(Step::Batch(batch));
    }

    pub(super) fn advance_batch(&mut self, mut batch: Batch, skin: &mut Skin) -> Result<()> {
        if self.effects.refresh || self.effects.close || self.effects.editor.is_some() {
            return Ok(());
        }
        if let Some((command, overrides)) = batch.next()? {
            if command.contains("$UserInput$") {
                self.effects.editor = Some(Box::new(batch.prompt(command, overrides, skin)?));
            } else {
                let name = batch.name.clone();
                self.batch(batch);
                self.action(&name, &command)?;
            }
        }
        Ok(())
    }
}

impl Skin {
    pub fn submit_input(&mut self, prompt: Prompt, value: String, clock: Clock) -> Result<Effects> {
        self.measures.set_input(&prompt.name, value)?;
        let mut work = Work::default();
        work.batch(prompt.remaining);
        work.action(&prompt.name, &prompt.action)?;
        work.run(self, clock, None)
    }
}
