//! Capabilities are resolved before parsing the first measure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExecutionMode {
    Check,
    Preview,
    #[default]
    Live,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions {
    pub allow_web: bool,
    pub allow_launch: bool,
    pub allow_script: bool,
    pub allow_write: bool,
    pub allow_clipboard: bool,
    pub allow_media: bool,
    pub allow_plugins: bool,
}

impl Permissions {
    #[must_use]
    pub fn for_mode(self, mode: ExecutionMode) -> Self {
        match mode {
            ExecutionMode::Live => self,
            ExecutionMode::Check | ExecutionMode::Preview => Self {
                allow_plugins: self.allow_plugins,
                ..Self::default()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_does_not_inherit_live_capabilities() {
        let all = Permissions {
            allow_web: true,
            allow_launch: true,
            allow_script: true,
            allow_write: true,
            allow_clipboard: true,
            allow_media: true,
            allow_plugins: true,
        };
        for mode in [ExecutionMode::Preview, ExecutionMode::Check] {
            assert_eq!(
                all.for_mode(mode),
                Permissions {
                    allow_plugins: true,
                    ..Permissions::default()
                }
            );
            assert!(!Permissions::default().for_mode(mode).allow_plugins);
        }
        assert_eq!(all.for_mode(ExecutionMode::Live), all);
    }
}
