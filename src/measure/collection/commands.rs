use super::{Clock, FileCommand, MeasureUpdate, Measures, MediaCommand, Source};
use crate::{
    effect::Effect,
    ini::Ini,
    measure::{MouseCommandResult, ScriptCommand, TextMeasure, storage::Storage},
};
use anyhow::Result;

pub(crate) enum Outcome {
    Handled,
    Unsupported,
    Publish(Vec<MeasureUpdate>),
    Script(Vec<ScriptCommand>),
    Prompt,
}

pub(crate) struct CommandContext<'a> {
    pub ini: &'a Ini,
    pub clock: Clock,
    pub text: Option<&'a TextMeasure<'a>>,
    pub effects: &'a mut Vec<Effect>,
}

impl Measures {
    pub(crate) fn command(
        &mut self,
        name: &str,
        action: &str,
        context: CommandContext<'_>,
    ) -> Result<Outcome> {
        let CommandContext {
            ini,
            clock,
            text,
            effects,
        } = context;
        let Some((section, measure)) = self
            .entries
            .iter()
            .find(|(s, _)| s.name.eq_ignore_ascii_case(name))
        else {
            return Ok(Outcome::Unsupported);
        };
        match &measure.source {
            Source::Clipboard(_) => {
                let mut output = None;
                self.clipboard_command(name, action, &mut output);
                effects.extend(output.map(Effect::Clipboard));
            }
            Source::File(_) => match self.file_command(ini, name, action)? {
                Some(FileCommand::Open(path)) => effects.push(Effect::Open(vec![path])),
                Some(FileCommand::Properties(path)) => effects.push(Effect::Properties(path)),
                Some(FileCommand::ContextMenu(path)) => effects.push(Effect::ContextMenu(path)),
                Some(FileCommand::Changed(updates)) => return Ok(Outcome::Publish(updates)),
                None => return Ok(Outcome::Unsupported),
            },
            Source::Mouse(_) => match self.mouse_command(name, action)? {
                Some(MouseCommandResult::Capture(command)) => {
                    effects.push(Effect::MouseCapture(command))
                }
                None => return Ok(Outcome::Unsupported),
                Some(_) => {}
            },
            Source::Web(_) => {
                self.web_command(name, action)?;
            }
            Source::Loop(_) => {
                self.loop_command(name, action)?;
            }
            Source::UDisk(_) => effects.extend(
                self.udisk_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::UDisk),
            ),
            Source::MediaKey => effects.extend(
                self.media_key_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::Key),
            ),
            Source::WindowMessage(_) => effects.extend(
                self.window_message_command(name, action)?
                    .into_iter()
                    .flatten()
                    .map(Effect::WindowMessage),
            ),
            Source::Audio(_)
            | Source::NowPlaying(_)
            | Source::WebNowPlaying(_)
            | Source::Gpmdp(_)
            | Source::Itunes(_) => effects.push(Effect::Media(MediaCommand::Measure(
                section.name.clone(),
                action.into(),
            ))),
            Source::Plugin(_)
            | Source::HotKey(_)
            | Source::CursorColor(_)
            | Source::FrostedGlass(_) => {
                return Ok(self
                    .plugin_command(ini, name, action)?
                    .map_or(Outcome::Unsupported, Outcome::Script));
            }
            Source::RunCommand(_) => {
                return Ok(self
                    .run_command(ini, name, action)?
                    .map_or(Outcome::Unsupported, Outcome::Publish));
            }
            Source::Input(_) => return Ok(Outcome::Prompt),
            Source::ActionTimer => {
                effects.extend(crate::timer::command(section, action).map(Effect::Timer))
            }
            Source::Script(_) => {
                return Ok(self
                    .script_command(ini, name, action, clock, text)?
                    .map_or(Outcome::Unsupported, Outcome::Script));
            }
            Source::Storage(Storage::Count | Storage::Size) => {
                effects.extend(crate::recycle::RecycleCommand::parse(action).map(Effect::Recycle))
            }
            _ => return Ok(Outcome::Unsupported),
        }
        Ok(Outcome::Handled)
    }
}
