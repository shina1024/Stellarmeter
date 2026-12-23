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
            audio.command(command);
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
}
