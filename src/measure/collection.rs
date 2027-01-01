mod audio;
mod builder;
mod clipboard;
mod commands;
mod dragdrop;
mod events;
mod files;
mod inherit;
mod input;
mod media;
mod ping;
mod playback;
mod resolver;
mod run;
mod scripts;
mod update;
mod web;

use super::Source;
use super::{Measure, Reading, Readings, plugin::PluginHandle as NativePlugin};
use crate::section::Section;
use chrono::{DateTime, Local, Locale};
pub(crate) use commands::{CommandContext, Outcome};
use files::FileCommand;
pub use media::MediaCommand;
use resolver::{MeasureResolver, ScriptAccess};
use std::collections::HashMap;
use stellarmeter_policy::Permissions;
pub use update::{Interrupted, Pass};

#[derive(Clone, Copy)]
pub struct Clock {
    pub now: DateTime<Local>,
    pub locale: Locale,
}

pub struct MeasureUpdate {
    pub name: String,
    pub actions: Vec<String>,
}

pub(super) enum PluginHandle {
    Native(NativePlugin),
    WebNowPlaying(super::web_now_playing::Access),
    ConfigActive(crate::desktop::ActiveConfig),
}

pub struct Measures {
    pub(crate) services: crate::measure::RuntimeServices,
    entries: Vec<(Section, Measure)>,
    plugins: HashMap<String, PluginHandle>,
    pub(crate) permissions: Permissions,
    last_clip: Option<String>,
    pub background_updates: bool,
    pub values: Readings,
    pub counter: u64,
}

impl Measures {
    pub fn sections(&mut self) -> impl Iterator<Item = &mut Section> {
        self.entries.iter_mut().map(|(section, _)| section)
    }

    pub fn notify_skin_setting_change(&self, setting: u8, window: super::WindowSettings) {
        for plugin in self.plugins.values() {
            if let PluginHandle::Native(plugin) = plugin {
                plugin.handle_skin_setting_change(setting, window);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, measure::nowplaying::PlayerKind};
    use anyhow::Result;

    #[test]
    fn nowplaying_children_resolve_parent_player_kind() -> Result<()> {
        let ini = Ini::parse(
            b"[Parent]\nMeasure=NowPlaying\nPlayerName=Winamp\nPlayerType=Title\n\
              [Child]\nMeasure=NowPlaying\nPlayerName=[Parent]\nPlayerType=Artist\n",
        )?;
        let measures = Measures::parse(&ini)?;
        let (_, measure) = measures
            .entries
            .iter()
            .find(|(section, _)| section.name.eq_ignore_ascii_case("Child"))
            .unwrap();
        let Source::NowPlaying(child) = &measure.source else {
            panic!("expected NowPlaying child");
        };
        assert_eq!(child.effective_kind(), Some(PlayerKind::Winamp));
        Ok(())
    }

    #[test]
    fn measure_bang_groups_filter_to_the_registered_measure_type() -> Result<()> {
        let ini = Ini::parse(
            br#"[Timer]
Measure=ActionTimer
Group=Targets
[Counter]
Measure=Loop
Group=Targets
[Feed]
Measure=WebParser
URL=http://example.com
Group=Targets
[Runner]
Measure=RunCommand
Group=Targets
[Bin]
Measure=RecycleManager
Group=Targets
[Window]
Measure=WindowMessage
Group=Targets
[Other]
Measure=Calc
Formula=1
Group=Targets
"#,
        )?;
        let measures = Measures::parse(&ini)?;
        for (kind, expected) in [
            (crate::measure::MeasureBangKind::ActionTimer, "Timer"),
            (crate::measure::MeasureBangKind::Loop, "Counter"),
            (crate::measure::MeasureBangKind::WebParser, "Feed"),
            (crate::measure::MeasureBangKind::RunCommand, "Runner"),
            (crate::measure::MeasureBangKind::RecycleManager, "Bin"),
            (crate::measure::MeasureBangKind::WindowMessage, "Window"),
        ] {
            let names = measures.measure_bang_group_names("Targets", kind);
            assert_eq!(names.len(), 1, "{kind:?}");
            assert!(
                names[0].eq_ignore_ascii_case(expected),
                "{kind:?}: {names:?}"
            );
        }
        Ok(())
    }
}
