use super::walk;
use crate::{ini::Options, pattern::Pattern};
use anyhow::Result;
use std::path::Path;

#[derive(Clone)]
pub(super) struct Folder {
    options: walk::Options,
    filter: Option<Pattern>,
}

#[derive(Clone, Copy)]
pub(super) enum Info {
    Files,
    Folders,
    Size,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct Totals {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
}

impl Info {
    pub fn parse(opts: &Options, source: &str) -> Self {
        let raw = opts.get("infotype").map(String::as_str).unwrap_or("");
        match raw.to_ascii_lowercase().as_str() {
            "" | "filecount" | "filecountstr" => Self::Files,
            "foldercount" | "foldercountstr" => Self::Folders,
            "foldersize" | "foldersizestr" => Self::Size,
            _ => {
                crate::measure::invalid_enum(source, "InfoType", raw);
                Self::Files
            }
        }
    }

    pub fn read(self, totals: &Totals) -> f64 {
        match self {
            Self::Files => totals.files as f64,
            Self::Folders => totals.folders as f64,
            Self::Size => totals.bytes as f64,
        }
    }
}

impl Folder {
    pub fn parse(opts: &Options) -> Result<Self> {
        let enabled = |key| crate::section::enabled(opts, key);
        let filter = opts
            .get("regexpfilter")
            .filter(|v| !v.is_empty())
            .and_then(|v| Pattern::new(v).ok());
        Ok(Self {
            options: walk::Options {
                recursive: enabled("includesubfolders"),
                hidden: enabled("includehiddenfiles"),
                system: enabled("includesystemfiles"),
            },
            filter,
        })
    }

    pub fn scan(&self, path: &Path) -> Result<Totals> {
        let mut totals = Totals::default();
        walk::visit(path, self.options, |_, name, meta, _| {
            if meta.is_dir() {
                totals.folders += 1;
            } else if meta.is_file() {
                if let Some(filter) = &self.filter
                    && !filter.is_match(name)?
                {
                    return Ok(false);
                }
                totals.files += 1;
                totals.bytes = totals.bytes.saturating_add(meta.len());
            }
            Ok(true)
        })?;
        Ok(totals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_info_type_falls_back_and_logs() {
        let info = Info::parse(
            &Options::from([("infotype".into(), "Bogus".into())]),
            "folderinfo-fallback-test",
        );
        assert!(matches!(info, Info::Files));
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "folderinfo-fallback-test" && message == "InfoType=Bogus is not valid"
                })
        );
    }
}
