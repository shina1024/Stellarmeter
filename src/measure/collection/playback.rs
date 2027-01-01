use super::{MeasureUpdate, Measures, Source};
use crate::measure::nowplaying::PlayerKind;
use crate::{
    ini::Ini,
    measure::{MediaJob, MediaResult},
};
use anyhow::Result;
use std::{collections::HashMap, sync::Arc};

impl Measures {
    fn nowplaying_parents(&self) -> HashMap<String, PlayerKind> {
        self.entries
            .iter()
            .filter_map(|(section, measure)| {
                let Source::NowPlaying(nowplaying) = &measure.source else {
                    return None;
                };
                nowplaying
                    .direct_kind()
                    .map(|kind| (section.name.to_ascii_lowercase(), kind))
            })
            .collect()
    }

    pub(super) fn resolve_nowplaying_parents(&mut self) -> HashMap<String, PlayerKind> {
        let parents = self.nowplaying_parents();
        for (_, measure) in &mut self.entries {
            if let Source::NowPlaying(nowplaying) = &mut measure.source {
                nowplaying.service = self.services.media.clone();
                nowplaying.resolve_parent(&parents);
            }
        }
        parents
    }

    pub fn media_jobs(&mut self) -> Vec<Arc<MediaJob>> {
        let mut pending = HashMap::new();
        for (section, measure) in &mut self.entries {
            let Source::NowPlaying(player) = &mut measure.source else {
                continue;
            };
            if section.enabled("disabled") || section.enabled("paused") {
                player.job = None;
                player.due = false;
                continue;
            }
            let Some(kind) = player.effective_kind() else {
                player.job = None;
                continue;
            };
            if player.job.as_ref().is_some_and(|job| job.kind != kind) {
                player.job = None;
            }
            if player.due && player.job.is_none() {
                *pending.entry(kind).or_insert(false) |= player.needs_cover();
            }
        }
        let jobs: HashMap<_, _> = pending
            .into_iter()
            .map(|(kind, cover)| (kind, Arc::new(MediaJob { kind, cover })))
            .collect();
        for (_, measure) in &mut self.entries {
            if let Source::NowPlaying(player) = &mut measure.source
                && std::mem::take(&mut player.due)
                && player.job.is_none()
                && let Some(kind) = player.effective_kind()
            {
                player.job = jobs.get(&kind).cloned();
            }
        }
        jobs.into_values().collect()
    }

    pub fn receive_media(
        &mut self,
        ini: &Ini,
        job: &Arc<MediaJob>,
        result: MediaResult,
    ) -> Result<Vec<MeasureUpdate>> {
        let mut recipients = Vec::new();
        for (section, measure) in &mut self.entries {
            let Source::NowPlaying(player) = &mut measure.source else {
                continue;
            };
            if !player
                .job
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(active, job))
            {
                continue;
            }
            player.job = None;
            if player.effective_kind() == Some(job.kind)
                && !section.enabled("disabled")
                && !section.enabled("paused")
            {
                recipients.push((section, measure));
            }
        }
        if recipients.is_empty() {
            return Ok(Vec::new());
        }
        let snapshot = result?;
        let mut updates = Vec::with_capacity(recipients.len());
        for (section, measure) in recipients {
            let Source::NowPlaying(player) = &mut measure.source else {
                continue;
            };
            let mut text = None;
            let (raw, total) =
                player.read_snapshot(snapshot.clone(), self.permissions.allow_web, &mut text)?;
            let next = measure.reading(raw, total, text)?;
            let actions = measure.publish(section, &mut self.values, next, false, ini)?;
            updates.push(MeasureUpdate {
                name: section.name.clone(),
                actions,
            });
        }
        Ok(updates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Clock;

    #[test]
    fn replacement_ignores_late_media_while_parent_and_child_share_one_read() -> Result<()> {
        let ini = Ini::parse(b"[Player]\nMeasure=NowPlaying\nPlayerName=Windows\nPlayerType=Title\nTrackChangeAction=changed\n[Artist]\nMeasure=NowPlaying\nPlayerName=[Player]\nPlayerType=Artist")?;
        let mut measures = Measures::parse(&ini)?;
        measures.background_updates = true;
        let clock = Clock {
            now: chrono::Local::now(),
            locale: chrono::Locale::en_US,
        };
        measures.update(&ini, clock, None)?;
        let jobs = measures.media_jobs();
        assert_eq!(jobs.len(), 1);
        assert!(measures.media_jobs().is_empty());
        assert!(
            measures
                .receive_media(&ini, &jobs[0], Err(anyhow::anyhow!("timeout")))
                .is_err()
        );
        measures.update(&ini, clock, None)?;
        assert_eq!(measures.media_jobs().len(), 1);
        let mut replacement = Measures::parse(&ini)?;
        replacement.background_updates = true;
        replacement.update(&ini, clock, None)?;
        let fresh = replacement.media_jobs();
        assert!(
            replacement
                .receive_media(&ini, &jobs[0], Err(anyhow::anyhow!("late failure")))?
                .is_empty()
        );
        assert!(
            replacement
                .receive_media(&ini, &jobs[0], Ok(Default::default()))?
                .is_empty()
        );
        assert_eq!(
            replacement
                .receive_media(&ini, &fresh[0], Ok(Default::default()))?
                .len(),
            2
        );
        assert!(
            replacement
                .receive_media(&ini, &fresh[0], Ok(Default::default()))?
                .is_empty()
        );
        Ok(())
    }
}
