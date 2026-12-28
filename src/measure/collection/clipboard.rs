use super::{Measures, Source};

impl Measures {
    fn clips(&mut self) -> impl Iterator<Item = (&str, &mut String)> {
        self.entries.iter_mut().filter_map(|(section, measure)| {
            if let Source::Clipboard(value) = &mut measure.source {
                Some((section.name.as_str(), value))
            } else {
                None
            }
        })
    }

    pub(crate) fn sample_clipboard(
        &mut self,
        allowed: bool,
        read: impl FnOnce() -> Option<String>,
    ) {
        if !allowed || self.clips().next().is_none() {
            return;
        }
        let Some(mut text) = read().filter(|s| !s.is_empty()) else {
            return;
        };
        if self.last_clip.as_ref() == Some(&text) {
            return;
        }
        let latest = text.clone();
        for (_, slot) in self.clips() {
            std::mem::swap(slot, &mut text);
            if text.is_empty() || text == latest {
                break;
            }
        }
        self.last_clip = Some(latest);
    }

    pub(crate) fn restore_clipboard(&mut self, previous: &Self) {
        let history = previous.entries.iter().filter_map(|(_, measure)| {
            if let Source::Clipboard(value) = &measure.source {
                Some(value)
            } else {
                None
            }
        });
        for ((_, slot), value) in self.clips().zip(history) {
            slot.clone_from(value);
        }
        self.last_clip.clone_from(&previous.last_clip);
    }

    pub(crate) fn clipboard_command(
        &mut self,
        name: &str,
        command: &str,
        output: &mut Option<String>,
    ) -> bool {
        let mut clips = self.clips();
        let Some((_, mut current)) = clips.find(|(key, _)| *key == name) else {
            return false;
        };
        if command.eq_ignore_ascii_case("set") && !current.is_empty() {
            *output = Some(current.clone());
        } else if command.eq_ignore_ascii_case("delete") {
            for (_, next) in clips {
                *current = std::mem::take(next);
                current = next;
            }
            current.clear();
        }
        true
    }
}
