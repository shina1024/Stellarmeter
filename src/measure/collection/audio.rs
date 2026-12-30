use super::{MeasureUpdate, Measures, Source};
use crate::measure::AudioAction;
use anyhow::Result;

impl Measures {
    pub fn audio_action(
        &mut self,
        name: &str,
        action: AudioAction,
    ) -> Result<Option<Vec<MeasureUpdate>>> {
        let (name, next) = {
            let Some((section, measure)) = self
                .entries
                .iter_mut()
                .find(|(section, _)| section.name.eq_ignore_ascii_case(name))
            else {
                return Ok(None);
            };
            let name = section.name.clone();
            let Source::Audio(audio) = &mut measure.source else {
                return Ok(None);
            };
            audio.action(action);
            let mut text = None;
            let (raw, total) = audio.read(&mut text)?;
            (name, measure.reading(raw, total, text)?)
        };
        self.values.insert(name.clone(), next);
        Ok(Some(vec![MeasureUpdate {
            name,
            actions: Vec::new(),
        }]))
    }

    pub fn audio_command(
        &mut self,
        name: &str,
        command: &str,
    ) -> Result<Option<Vec<MeasureUpdate>>> {
        let (name, next) = {
            let Some((section, measure)) = self
                .entries
                .iter_mut()
                .find(|(section, _)| section.name.eq_ignore_ascii_case(name))
            else {
                return Ok(None);
            };
            let name = section.name.clone();
            let Source::Audio(audio) = &mut measure.source else {
                return Ok(None);
            };
            audio.command(&name, command);
            let mut text = None;
            let (raw, total) = audio.read(&mut text)?;
            (name, measure.reading(raw, total, text)?)
        };
        self.values.insert(name.clone(), next);
        Ok(Some(vec![MeasureUpdate {
            name,
            actions: Vec::new(),
        }]))
    }

    pub fn audio_group_action(
        &mut self,
        group: &str,
        action: AudioAction,
    ) -> Result<Vec<MeasureUpdate>> {
        let target = crate::section::Target::Group(group.to_owned());
        let names: Vec<_> = self
            .entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target) && matches!(measure.source, Source::Audio(_))
            })
            .map(|(section, _)| section.name.clone())
            .collect();
        let mut updates = Vec::new();
        for name in names {
            if let Some(mut result) = self.audio_action(&name, action)? {
                updates.append(&mut result);
            }
        }
        Ok(updates)
    }
}
