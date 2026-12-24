use crate::ini::Options;

pub const ACTIONS: [&str; 21] = [
    "leftmouseupaction",
    "leftmousedownaction",
    "leftmousedoubleclickaction",
    "middlemouseupaction",
    "middlemousedownaction",
    "middlemousedoubleclickaction",
    "rightmouseupaction",
    "rightmousedownaction",
    "rightmousedoubleclickaction",
    "x1mouseupaction",
    "x1mousedownaction",
    "x1mousedoubleclickaction",
    "x2mouseupaction",
    "x2mousedownaction",
    "x2mousedoubleclickaction",
    "mousescrollupaction",
    "mousescrolldownaction",
    "mousescrollleftaction",
    "mousescrollrightaction",
    "mouseoveraction",
    "mouseleaveaction",
];

const BUTTON_ACTIONS: usize = 15;
const ALL_ACTIONS: u32 = (1 << ACTIONS.len()) - 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseActionMode {
    Disable,
    Clear,
    Enable,
    Toggle,
}

impl MouseActionMode {
    pub fn from_verb(verb: &str) -> Option<Self> {
        match verb {
            "disablemouseaction" => Some(Self::Disable),
            "clearmouseaction" => Some(Self::Clear),
            "enablemouseaction" => Some(Self::Enable),
            "togglemouseaction" => Some(Self::Toggle),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseActionState {
    #[default]
    Enabled,
    Disabled,
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    state: MouseActionState,
    previous: MouseActionState,
    known: bool,
}

impl Default for Entry {
    fn default() -> Self {
        Self {
            state: MouseActionState::Enabled,
            previous: MouseActionState::Disabled,
            known: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MouseActions {
    entries: [Entry; ACTIONS.len()],
}

impl MouseActions {
    pub fn new(options: &Options) -> Self {
        let mut actions = Self::default();
        actions.sync(options);
        actions
    }

    pub fn sync(&mut self, options: &Options) {
        for (index, action) in ACTIONS.iter().enumerate() {
            if options.contains_key(*action) {
                self.entries[index].known = true;
            }
        }
    }

    fn index(key: &str) -> Option<usize> {
        ACTIONS
            .iter()
            .position(|action| action.eq_ignore_ascii_case(key))
    }

    fn selection(options: &str) -> Option<u32> {
        let options = options.trim();
        if options == "*" {
            return Some(ALL_ACTIONS);
        }
        let mut selection = 0;
        for token in options.split('|').map(str::trim).filter(|s| !s.is_empty()) {
            let index = Self::index(token)?;
            selection |= 1 << index;
        }
        Some(selection)
    }

    pub fn apply(&mut self, mode: MouseActionMode, options: &str) -> bool {
        let Some(selection) = Self::selection(options) else {
            return false;
        };
        let mut changed = false;
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if !entry.known || selection & (1 << index) == 0 {
                continue;
            }
            let before = (entry.state, entry.previous);
            match mode {
                MouseActionMode::Disable => {
                    entry.previous = MouseActionState::Disabled;
                    entry.state = MouseActionState::Disabled;
                }
                MouseActionMode::Clear => {
                    entry.previous = MouseActionState::Cleared;
                    entry.state = MouseActionState::Cleared;
                }
                MouseActionMode::Enable => {
                    entry.state = MouseActionState::Enabled;
                }
                MouseActionMode::Toggle => {
                    entry.state = if entry.state == MouseActionState::Enabled {
                        entry.previous
                    } else {
                        MouseActionState::Enabled
                    };
                }
            }
            changed |= before != (entry.state, entry.previous);
        }
        changed
    }

    #[cfg(test)]
    pub fn state(&self, key: &str) -> Option<MouseActionState> {
        let index = Self::index(key)?;
        let entry = self.entries[index];
        entry.known.then_some(entry.state)
    }

    pub fn action<'a>(&self, options: &'a Options, key: &str) -> Option<&'a str> {
        let index = Self::index(key)?;
        let entry = self.entries[index];
        if !entry.known || entry.state != MouseActionState::Enabled {
            return None;
        }
        options
            .get(ACTIONS[index])
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    pub fn has_enabled_button_action(&self, options: &Options) -> bool {
        ACTIONS[..BUTTON_ACTIONS]
            .iter()
            .any(|action| self.action(options, action).is_some())
    }

    pub fn has_action(&self, options: &Options, keys: &[&str], enabled_only: bool) -> bool {
        keys.iter().any(|key| {
            let Some(index) = Self::index(key) else {
                return false;
            };
            let entry = self.entries[index];
            if !entry.known {
                return false;
            }
            let state_matches = if enabled_only {
                entry.state == MouseActionState::Enabled
            } else {
                entry.state != MouseActionState::Cleared
            };
            state_matches
                && options
                    .get(ACTIONS[index])
                    .is_some_and(|value| !value.is_empty())
        })
    }

    #[cfg(test)]
    pub fn has_any_action(&self, options: &Options, enabled_only: bool) -> bool {
        self.has_action(options, &ACTIONS, enabled_only)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options() -> Options {
        Options::from([
            (
                "leftmouseupaction".into(),
                "[!SetVariable Last left]".into(),
            ),
            ("mouseoveraction".into(), "[!SetVariable Last over]".into()),
        ])
    }

    #[test]
    fn state_transitions_remember_the_last_non_enabled_state() {
        let options = options();
        let mut actions = MouseActions::new(&options);
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );

        assert!(actions.apply(MouseActionMode::Disable, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Disabled)
        );
        assert!(actions.apply(MouseActionMode::Toggle, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );
        assert!(actions.apply(MouseActionMode::Toggle, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Disabled)
        );

        assert!(actions.apply(MouseActionMode::Clear, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Cleared)
        );
        assert!(actions.apply(MouseActionMode::Toggle, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );
        assert!(actions.apply(MouseActionMode::Toggle, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Cleared)
        );

        assert!(actions.apply(MouseActionMode::Enable, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );
        assert!(actions.apply(MouseActionMode::Toggle, "LeftMouseUpAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Cleared)
        );
    }

    #[test]
    fn selections_support_all_pipe_lists_and_reject_unknown_names() {
        let options = options();
        let mut actions = MouseActions::new(&options);
        assert!(actions.apply(
            MouseActionMode::Disable,
            "LeftMouseUpAction | MouseOverAction"
        ));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Disabled)
        );
        assert_eq!(
            actions.state("mouseoveraction"),
            Some(MouseActionState::Disabled)
        );

        assert!(!actions.apply(MouseActionMode::Enable, "LeftMouseUpAction|NotAMouseAction"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Disabled)
        );

        assert!(actions.apply(MouseActionMode::Enable, "*"));
        assert_eq!(
            actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );
        assert_eq!(
            actions.state("mouseoveraction"),
            Some(MouseActionState::Enabled)
        );
    }

    #[test]
    fn absent_actions_are_not_affected_until_they_exist() {
        let options = Options::from([(
            "leftmouseupaction".into(),
            "[!SetVariable Last left]".into(),
        )]);
        let mut actions = MouseActions::new(&options);
        assert!(!actions.apply(MouseActionMode::Disable, "MouseOverAction"));
        assert_eq!(actions.state("mouseoveraction"), None);

        let mut next = options;
        next.insert("mouseoveraction".into(), "[!SetVariable Last over]".into());
        actions.sync(&next);
        assert_eq!(
            actions.state("mouseoveraction"),
            Some(MouseActionState::Enabled)
        );
        assert_eq!(
            actions.action(&next, "mouseoveraction"),
            Some("[!SetVariable Last over]")
        );
    }

    #[test]
    fn effective_actions_and_queries_respect_enabled_disabled_and_cleared() {
        let options = options();
        let mut actions = MouseActions::new(&options);
        assert_eq!(
            actions.action(&options, "leftmouseupaction"),
            Some("[!SetVariable Last left]")
        );
        assert!(actions.has_enabled_button_action(&options));
        assert!(actions.has_any_action(&options, true));

        actions.apply(MouseActionMode::Disable, "*");
        assert_eq!(actions.action(&options, "leftmouseupaction"), None);
        assert!(!actions.has_enabled_button_action(&options));
        assert!(!actions.has_any_action(&options, true));
        assert!(actions.has_any_action(&options, false));

        actions.apply(MouseActionMode::Clear, "*");
        assert!(!actions.has_any_action(&options, false));
    }
}
