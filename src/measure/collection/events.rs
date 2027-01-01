use super::{Measure, Reading, Readings, Section, Source, files};
use crate::ini::Ini;
use anyhow::{Context, Result};

impl Measure {
    pub(super) fn publish(
        &mut self,
        section: &Section,
        values: &mut Readings,
        next: Reading,
        pending_change: bool,
        ini: &Ini,
    ) -> Result<Vec<String>> {
        let current = values
            .get_mut(&section.name)
            .context("missing measure state")?;
        let changed = current.value != next.value || current.text != next.text || pending_change;
        *current = next;
        let mut actions = self
            .events
            .evaluate(section, values, changed, ini)
            .with_context(|| format!("[{}]", section.name))?;
        let mut push = |key: &str| {
            if let Some(action) = section.options.get(key).filter(|s| !s.is_empty()) {
                actions.push(action.clone());
            }
        };
        match &mut self.source {
            Source::NowPlaying(player) => {
                if player.take_track_changed() {
                    push("trackchangeaction");
                }
            }
            Source::AudioLevel(level) => {
                let (started, ended) = level.take_audio_events();
                if started {
                    push("onaudiostartaction");
                }
                if ended {
                    push("onaudioendaction");
                }
            }
            Source::File(_) => files::finish(self, section, &mut actions),
            _ => {}
        }
        Ok(actions)
    }
}
