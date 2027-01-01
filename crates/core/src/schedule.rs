use anyhow::{Context, Result};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Unknown,
    Visible,
    Occluded,
    Hidden,
}

impl Visibility {
    pub fn visible(self) -> bool {
        !matches!(self, Self::Occluded | Self::Hidden)
    }
}

pub struct VisibilityChange {
    pub action: bool,
    pub resume: bool,
    pub shown: bool,
}

#[derive(Default)]
pub struct Schedule {
    pub interval: Option<Duration>,
    pub invisible_update: Option<Duration>,
    pub visibility: Visibility,
    pub force_visible: bool,
    skipped_updates: u64,
    last_update: Option<Instant>,
}

impl Schedule {
    pub fn parse(raw: &str) -> Result<Self> {
        let (interval, invisible_update) = parse_update(raw)?;
        Ok(Self {
            interval,
            invisible_update,
            ..Self::default()
        })
    }

    pub fn due(&mut self, now: Instant) -> bool {
        if !self.force_visible
            && let Some(invisible) = self.invisible_update
            && !self.visibility.visible()
            && (invisible.is_zero()
                || self
                    .last_update
                    .is_some_and(|last| now.saturating_duration_since(last) < invisible))
        {
            self.skipped_updates += 1;
            return false;
        }
        if self.invisible_update.is_some() {
            self.last_update = Some(now);
        }

        true
    }

    pub fn take_skipped_updates(&mut self) -> u64 {
        std::mem::take(&mut self.skipped_updates)
    }

    pub fn set_visibility(&mut self, visibility: Visibility) -> VisibilityChange {
        if self.force_visible && !visibility.visible() {
            return VisibilityChange {
                action: false,
                resume: false,
                shown: false,
            };
        }
        let previous = self.visibility;
        self.visibility = visibility;
        VisibilityChange {
            action: previous != Visibility::Unknown
                && visibility != Visibility::Unknown
                && previous != visibility,
            resume: !previous.visible() && visibility.visible() && self.skipped_updates > 0,
            shown: !previous.visible() && visibility.visible(),
        }
    }

    pub fn force_visible_mode(&mut self) -> VisibilityChange {
        if self.force_visible {
            return VisibilityChange {
                action: false,
                resume: false,
                shown: false,
            };
        }
        self.force_visible = true;
        self.set_visibility(Visibility::Visible)
    }
}

fn parse_update(raw: &str) -> Result<(Option<Duration>, Option<Duration>)> {
    let delimiter = raw.match_indices('|').find_map(|(index, _)| {
        let rest = raw[index + 1..].trim_start();
        rest.get(.."invisible".len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("invisible"))
            .then_some(index)
    });
    let (update, invisible) = match delimiter {
        Some(index) => (&raw[..index], Some(&raw[index + 1..])),
        None => (raw, None),
    };
    let value = crate::formula::number(update.trim()).context("Invalid Update")?;
    let update = (value >= 0.).then(|| Duration::from_millis(value.max(16.) as u64));
    let invisible = invisible
        .map(|rest| -> Result<Duration> {
            let rest = rest.trim_start();
            let tail = rest
                .get("invisible".len()..)
                .filter(|_| {
                    rest.get(.."invisible".len())
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("invisible"))
                })
                .context("Invalid Update: expected Invisible")?;
            let value = crate::formula::number(tail.trim()).context("Invalid Invisible update")?;
            Ok(Duration::from_millis(value.max(0.) as u64))
        })
        .transpose()?;
    Ok((update, invisible))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_ticks_resume_once_and_keep_the_visible_interval() -> Result<()> {
        let mut schedule = Schedule::parse("(10 * 2) | Invisible 100")?;
        let start = Instant::now();
        assert_eq!(schedule.interval, Some(Duration::from_millis(20)));
        assert!(schedule.due(start));
        schedule.set_visibility(Visibility::Hidden);
        assert!(!schedule.due(start + Duration::from_millis(99)));
        assert!(schedule.due(start + Duration::from_millis(100)));
        let change = schedule.set_visibility(Visibility::Visible);
        assert!(change.action && change.resume && change.shown);
        assert_eq!(schedule.take_skipped_updates(), 1);
        assert_eq!(schedule.take_skipped_updates(), 0);
        Ok(())
    }
}
