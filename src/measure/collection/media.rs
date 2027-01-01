use super::{MeasureUpdate, Measures, Source};
use crate::measure::AudioAction;
use anyhow::{Context, Result, ensure};

pub enum MediaCommand {
    Audio(String, AudioAction),
    AudioGroup(String, AudioAction),
    Measure(String, String),
    Bang(String, String),
    Group(String, String),
}

impl Measures {
    pub fn execute_media(&mut self, command: MediaCommand) -> Result<Vec<MeasureUpdate>> {
        match command {
            MediaCommand::Audio(name, action) => {
                return self
                    .audio_action(&name, action)?
                    .with_context(|| format!("audio bang requires an Audio measure [{name}]"));
            }
            MediaCommand::AudioGroup(group, action) => {
                return self.audio_group_action(&group, action);
            }
            MediaCommand::Measure(name, action) => {
                if let Some(updates) = self.audio_command(&name, &action)? {
                    return Ok(updates);
                }
                self.nowplaying_command(&name, &action)?;
            }
            MediaCommand::Bang(name, action) => {
                ensure!(
                    self.nowplaying_bang_command(&name, &action)?,
                    "NowPlaying: [{name}] not found"
                );
            }
            MediaCommand::Group(group, action) => self.nowplaying_bang_group(&group, &action)?,
        }
        Ok(Vec::new())
    }
    fn nowplaying_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let allow_launch = self.permissions.allow_launch;
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        if let Source::Gpmdp(player) = &mut measure.source {
            player.command(action, self.permissions.allow_web)?;
            return Ok(true);
        }
        if let Source::WebNowPlaying(player) = &mut measure.source {
            player.command(action, self.permissions.allow_web)?;
            return Ok(true);
        }
        if let Source::Itunes(itunes) = &mut measure.source {
            itunes.command(action, allow_launch)?;
            return Ok(true);
        }
        let Source::NowPlaying(nowplaying) = &mut measure.source else {
            return Ok(false);
        };
        nowplaying.background = self.background_updates;
        nowplaying.command(action, allow_launch)?;
        Ok(true)
    }

    fn nowplaying_bang_command(&mut self, name: &str, action: &str) -> Result<bool> {
        let allow_launch = self.permissions.allow_launch;
        let Some((_, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(false);
        };
        let Source::NowPlaying(nowplaying) = &mut measure.source else {
            crate::debug::push_log(
                "Error",
                name.to_owned(),
                format!("Invalid bang for [{name}]"),
            );
            return Ok(true);
        };
        nowplaying.background = self.background_updates;
        nowplaying.bang_command(action, allow_launch)?;
        Ok(true)
    }

    fn nowplaying_bang_group(&mut self, group: &str, action: &str) -> Result<()> {
        let target = crate::section::Target::Group(group.to_owned());
        let names: Vec<_> = self
            .entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target) && matches!(measure.source, Source::NowPlaying(_))
            })
            .map(|(section, _)| section.name.clone())
            .collect();
        for name in names {
            self.nowplaying_bang_command(&name, action)?;
        }
        Ok(())
    }
}
