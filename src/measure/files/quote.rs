use super::walk;
use crate::ini::{self, Options};
use anyhow::{Result, ensure};
use std::{
    fs::{File, Metadata},
    io::Read,
    path::Path,
    time::SystemTime,
};
use windows::core::HSTRING;

const TEXT_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Quote {
    recursive: bool,
    filters: Vec<HSTRING>,
    separator: String,
}

pub(crate) enum Quotes {
    Paths(Vec<String>),
    Text(Text),
}

pub(crate) struct Text {
    contents: String,
    units: usize,
    separators: Vec<(u32, u32)>,
    separator_len: usize,
    stamp: (u64, Option<SystemTime>),
}

impl Quote {
    pub fn parse(opts: &Options) -> Self {
        let filters: Vec<HSTRING> = opts
            .get("filefilter")
            .filter(|filter| !filter.is_empty())
            .map(|filter| filter.split(';').map(HSTRING::from).collect())
            .unwrap_or_default();
        Self {
            recursive: opts
                .get("subfolders")
                .is_none_or(|v| crate::formula::integer(v).is_ok_and(|n| n == 1)),
            filters,
            separator: opts.get("separator").map_or("\n", String::as_str).into(),
        }
    }

    pub fn load(&self, path: &Path, meta: &Metadata) -> Result<Quotes> {
        if meta.is_dir() {
            let mut paths = Vec::new();
            let options = walk::Options {
                recursive: self.recursive,
                hidden: true,
                system: true,
            };
            walk::visit(path, options, |path, name, meta, _| {
                if meta.is_file()
                    && (self.filters.is_empty()
                        || self
                            .filters
                            .iter()
                            .any(|filter| !filter.is_empty() && walk::matches(name, filter)))
                {
                    paths.push(path.to_string_lossy().into_owned());
                }
                Ok(true)
            })?;
            return Ok(Quotes::Paths(paths));
        }
        ensure!(meta.is_file(), "expected a text file or folder");
        ensure!(meta.len() <= TEXT_LIMIT, "quote file exceeds 8 MiB");
        let mut bytes = Vec::new();
        File::open(path)?
            .take(TEXT_LIMIT + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= TEXT_LIMIT, "quote file exceeds 8 MiB");
        let contents = ini::decode(&bytes)?;
        Ok(Quotes::Text(Text::new(contents, &self.separator, meta)))
    }
}

impl Quotes {
    pub fn unchanged(&self, path: &Path) -> bool {
        match self {
            Self::Paths(_) => true,
            Self::Text(text) => path
                .symlink_metadata()
                .is_ok_and(|meta| text.stamp == (meta.len(), meta.modified().ok())),
        }
    }

    pub fn choose(&self) -> &str {
        match self {
            Self::Paths(paths) => fastrand::choice(paths).map_or("", String::as_str),
            Self::Text(text) if text.units != 0 => text.at(fastrand::usize(..text.units)),
            _ => "",
        }
    }
}

impl Text {
    fn new(contents: String, separator: &str, meta: &Metadata) -> Self {
        let mut units = 0;
        let mut prev = 0;
        let mut separators = Vec::new();
        if !separator.is_empty() {
            for (offset, _) in contents.match_indices(separator) {
                units += contents[prev..offset].encode_utf16().count();
                separators.push((units as u32, offset as u32));
                prev = offset;
            }
            units += contents[prev..].encode_utf16().count();
        }
        Self {
            contents,
            units,
            separators,
            separator_len: separator.len(),
            stamp: (meta.len(), meta.modified().ok()),
        }
    }

    fn at(&self, position: usize) -> &str {
        let next = self
            .separators
            .partition_point(|&(unit, _)| (unit as usize) < position);
        let (start, end) = if let Some(&(_, start)) = self.separators.get(next) {
            (start as usize + self.separator_len, next + 1)
        } else {
            (0, 0)
        };
        let end = self
            .separators
            .get(end)
            .map_or(self.contents.len(), |&(_, end)| end as usize);
        &self.contents[start..end]
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_offset_selects_the_following_quote_in_utf16_units() -> Result<()> {
        let temp = tempfile::NamedTempFile::new()?;
        let meta = temp.as_file().metadata()?;
        let text = Text::new("𠮷::snow::東京".into(), "::", &meta);
        assert_eq!(text.units, 12);
        assert_eq!(text.at(0), "snow");
        assert_eq!(text.at(2), "snow");
        assert_eq!(text.at(3), "東京");
        assert_eq!(text.at(9), "𠮷");
        let line = Text::new("single line\n".into(), "\n", &meta);
        assert_eq!(line.at(0), "");
        Ok(())
    }
}
