use super::walk;
use crate::{ini::Options, pattern::Pattern};
use anyhow::{Result, bail};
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
    pub fn parse(opts: &Options) -> Result<Self> {
        let name = opts.get("infotype").map_or("FileCount", String::as_str);
        Ok(match name.to_ascii_lowercase().as_str() {
            "filecount" | "filecountstr" => Self::Files,
            "foldercount" | "foldercountstr" => Self::Folders,
            "foldersize" | "foldersizestr" => Self::Size,
            _ => bail!("invalid FolderInfo InfoType={name}"),
        })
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
        let enabled = |key: &str| opts.get(key).is_some_and(|v| v == "1");
        let filter = opts
            .get("regexpfilter")
            .filter(|v| !v.is_empty())
            .map(|v| Pattern::new(v))
            .transpose()?;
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
