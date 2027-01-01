use super::{Measures, Source};
use anyhow::Result;
use std::time::Instant;

impl Measures {
    pub fn has_hotkeys(&self) -> bool {
        self.entries.iter().any(|(section, measure)| {
            matches!(measure.source, Source::HotKey(_))
                && (section.options.contains_key("keydownaction")
                    || section.options.contains_key("keyupaction"))
        })
    }

    pub fn hotkey_actions(&mut self, now: Instant) -> Vec<(String, String)> {
        self.entries
            .iter_mut()
            .filter_map(|(section, measure)| {
                let Source::HotKey(hotkey) = &mut measure.source else {
                    return None;
                };
                let enabled = !section.enabled("disabled") && !section.enabled("paused");
                let key = hotkey.poll(enabled, now)?;
                let action = section.options.get(key).filter(|s| !s.is_empty())?;
                Some((section.name.clone(), action.clone()))
            })
            .collect()
    }

    pub fn has_mouse_measure(&self) -> bool {
        self.entries
            .iter()
            .any(|(_, measure)| matches!(measure.source, Source::Mouse(_)))
    }

    pub fn has_mouse_drag_action(&self) -> bool {
        self.entries.iter().any(|(section, measure)| {
            matches!(measure.source, Source::Mouse(_))
                && !section.enabled("paused")
                && !section.enabled("disabled")
                && ["left", "right", "middle", "x1", "x2"]
                    .iter()
                    .any(|button| {
                        section
                            .options
                            .get(&format!("{button}mousedragaction"))
                            .is_some_and(|value| !value.is_empty())
                    })
        })
    }

    pub fn mouse_measure_active(&self, name: &str) -> bool {
        self.entries.iter().any(|(section, measure)| {
            section.name.eq_ignore_ascii_case(name)
                && matches!(measure.source, Source::Mouse(_))
                && !section.enabled("paused")
                && !section.enabled("disabled")
        })
    }

    pub fn mouse_command(
        &mut self,
        name: &str,
        action: &str,
    ) -> Result<Option<crate::measure::MouseCommandResult>> {
        let Some((section, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(None);
        };
        let Source::Mouse(mouse) = &mut measure.source else {
            return Ok(None);
        };
        Ok(Some(mouse.command(&section.name, action)?))
    }

    pub fn mouse_bang_command(
        &mut self,
        name: &str,
        action: &str,
    ) -> Result<Option<crate::measure::MouseCommandResult>> {
        let Some((section, measure)) = self
            .entries
            .iter_mut()
            .find(|(section, _)| section.name == name)
        else {
            return Ok(None);
        };
        let Source::Mouse(mouse) = &mut measure.source else {
            crate::debug::push_log(
                "Error",
                name.to_owned(),
                format!("Invalid bang for [{name}]"),
            );
            return Ok(Some(crate::measure::MouseCommandResult::Handled));
        };
        if action.eq_ignore_ascii_case("StartCapture")
            && (section.enabled("paused") || section.enabled("disabled"))
        {
            return Ok(Some(crate::measure::MouseCommandResult::Handled));
        }
        Ok(Some(mouse.bang_command(&section.name, action)?))
    }

    pub fn mouse_bang_group(
        &mut self,
        group: &str,
        action: &str,
    ) -> Result<Vec<crate::measure::MouseCaptureCommand>> {
        let target = crate::section::Target::Group(group.to_owned());
        let names: Vec<_> = self
            .entries
            .iter()
            .filter(|(section, measure)| {
                section.matches(&target) && matches!(measure.source, Source::Mouse(_))
            })
            .map(|(section, _)| section.name.clone())
            .collect();
        let mut commands = Vec::new();
        for name in names {
            if let Some(crate::measure::MouseCommandResult::Capture(command)) =
                self.mouse_bang_command(&name, action)?
            {
                commands.push(command);
            }
        }
        Ok(commands)
    }

    pub fn mouse_capture_event(
        &self,
        name: &str,
        button: &str,
    ) -> Option<crate::measure::MouseEvent> {
        let (section, measure) = self
            .entries
            .iter()
            .find(|(section, _)| section.name.eq_ignore_ascii_case(name))?;
        if section.enabled("paused") || section.enabled("disabled") {
            return None;
        }
        let Source::Mouse(mouse) = &measure.source else {
            return None;
        };
        let action = section
            .options
            .get(&format!("{button}mouseupaction"))
            .filter(|value| !value.is_empty())?;
        Some(crate::measure::MouseEvent {
            name: section.name.clone(),
            action: action.clone(),
            relative_to_skin: mouse.relative_to_skin,
        })
    }

    pub fn mouse_events(&mut self, event: &str) -> Vec<crate::measure::MouseEvent> {
        let fallback = event
            .strip_suffix("mousedoubleclickaction")
            .map(|button| format!("{button}mousedownaction"));
        let mut events = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("paused") || section.enabled("disabled") {
                continue;
            }
            let Source::Mouse(mouse) = &measure.source else {
                continue;
            };
            if !mouse.ready() {
                continue;
            }
            let action = section
                .options
                .get(event)
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    fallback
                        .as_ref()
                        .and_then(|key| section.options.get(key))
                        .filter(|value| !value.is_empty())
                });
            if let Some(action) = action {
                events.push(crate::measure::MouseEvent {
                    name: section.name.clone(),
                    action: action.clone(),
                    relative_to_skin: mouse.relative_to_skin,
                });
            }
        }
        events
    }

    pub fn mouse_move_events(
        &mut self,
        pressed: &[&str],
        now: Instant,
    ) -> Vec<crate::measure::MouseEvent> {
        let mut events = Vec::new();
        for (section, measure) in &mut self.entries {
            if section.enabled("paused") || section.enabled("disabled") {
                continue;
            }
            let Source::Mouse(mouse) = &mut measure.source else {
                continue;
            };
            if !mouse.movement_ready(now) {
                continue;
            }
            if let Some(action) = section
                .options
                .get("mousemoveaction")
                .filter(|value| !value.is_empty())
            {
                events.push(crate::measure::MouseEvent {
                    name: section.name.clone(),
                    action: action.clone(),
                    relative_to_skin: mouse.relative_to_skin,
                });
            }
            for button in ["left", "middle", "right", "x1", "x2"] {
                if !pressed.contains(&button) {
                    continue;
                }
                let key = format!("{button}mousedragaction");
                if let Some(action) = section.options.get(&key).filter(|value| !value.is_empty()) {
                    events.push(crate::measure::MouseEvent {
                        name: section.name.clone(),
                        action: action.clone(),
                        relative_to_skin: mouse.relative_to_skin,
                    });
                }
            }
        }
        events
    }

    pub fn has_mouse_action(&self, actions: &[&str]) -> bool {
        self.entries.iter().any(|(section, measure)| {
            let Source::Mouse(mouse) = &measure.source else {
                return false;
            };
            mouse.ready()
                && !section.enabled("paused")
                && !section.enabled("disabled")
                && actions.iter().any(|key| {
                    section
                        .options
                        .get(*key)
                        .is_some_and(|value| !value.is_empty())
                })
        })
    }
}
