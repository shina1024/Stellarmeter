use std::path::PathBuf;

pub fn group_matches(groups: &str, selector: &str) -> bool {
    let members = groups.split('|').map(str::trim).collect::<Vec<_>>();
    let selector = selector.trim();
    let mut mode = None;
    let mut matches = false;
    let mut first = true;
    let mut start = 0;
    for (index, delimiter) in selector
        .char_indices()
        .chain(std::iter::once((selector.len(), '\0')))
    {
        if delimiter != '&' && delimiter != '|' && delimiter != '\0' {
            continue;
        }
        if delimiter != '\0' {
            if mode.is_some_and(|mode| mode != delimiter) {
                return false;
            }
            mode = Some(delimiter);
        }
        let token = selector[start..index].trim();
        let belongs = !token.is_empty()
            && members
                .iter()
                .any(|member| member.eq_ignore_ascii_case(token));
        if first {
            matches = belongs;
            first = false;
        } else {
            matches = if mode == Some('&') {
                matches && belongs
            } else {
                matches || belongs
            };
        }
        if delimiter == '\0' {
            return matches;
        }
        start = index + delimiter.len_utf8();
    }
    false
}

#[derive(Clone)]
pub enum Target {
    All,
    Name(String),
    Group(String),
    Path(PathBuf),
}

pub struct Schedule {
    divider: i32,
    remaining: Option<u32>,
}

impl Schedule {
    pub fn new(divider: i32) -> Self {
        Self {
            divider: if divider == 0 { 1 } else { divider },
            remaining: Some(0),
        }
    }

    pub fn divider(&self) -> i32 {
        self.divider
    }

    pub fn set_divider(&mut self, divider: i32) {
        let next = Self::new(divider);
        if next.divider != self.divider {
            *self = next;
        }
    }

    pub fn reset(&mut self) {
        self.remaining = u32::try_from(self.divider).ok().map(|n| n - 1);
    }

    pub fn ready(&self) -> bool {
        self.remaining == Some(0)
    }

    pub fn force_ready(&mut self) {
        if self.remaining.is_some() {
            self.remaining = Some(0);
        }
    }

    pub fn due(&mut self) -> bool {
        match self.remaining {
            None => false,
            Some(0) => {
                self.reset();
                true
            }
            Some(n) => {
                self.remaining = Some(n - 1);
                false
            }
        }
    }

    pub fn advance(&mut self, skipped: u64) {
        if self.divider > 0
            && let Some(remaining) = self.remaining
        {
            self.remaining = Some(u64::from(remaining).saturating_sub(skipped) as u32);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Schedule, group_matches};

    #[test]
    fn updating_a_divider_only_resets_the_phase_when_it_changes() {
        let mut schedule = Schedule::new(4);
        assert!(schedule.due());
        schedule.advance(2);
        schedule.set_divider(4);
        assert!(!schedule.due());
        assert!(schedule.due());
        schedule.set_divider(-1);
        assert!(schedule.due());
        schedule.advance(u64::MAX);
        schedule.force_ready();
        assert!(!schedule.due());
        schedule.set_divider(0);
        assert!(schedule.due() && schedule.due());
    }

    #[test]
    fn group_selectors_support_any_and_all_membership() {
        assert!(group_matches("First|Second", "second"));
        assert!(group_matches("First|Second", "First | Third"));
        assert!(!group_matches("First|Second", "First&Third"));
        assert!(group_matches("First|Second|Third", "First & third"));
        assert!(!group_matches("First|Second|Third", "First|Second&Third"));
        assert!(!group_matches("First|Second", "First&&Second"));
        assert!(group_matches("First|Second", "First|"));
        assert!(!group_matches("", "First"));
        assert!(!group_matches("First", ""));
    }
}
