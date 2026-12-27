mod field;
mod platform;
pub(super) use field::Selection;

use super::{folder::Totals, walk};
use crate::{formula::number, ini::Options};
use anyhow::{Result, bail};
use std::{
    fs::Metadata,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};
use windows::{
    Win32::Storage::FileSystem::{FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM},
    core::HSTRING,
};

#[derive(Clone, Copy, PartialEq)]
enum Recursion {
    None,
    Totals,
    Files,
}

enum Sort {
    Name,
    Size,
    Extension,
    Date(usize),
}

pub(super) struct Config {
    count: usize,
    recursive: Recursion,
    order: Sort,
    ascending: bool,
    show_parent: bool,
    show_folders: bool,
    show_files: bool,
    show_hidden: bool,
    show_system: bool,
    hide_extensions: bool,
    extensions: Vec<String>,
    exclude: bool,
    wildcard: Option<HSTRING>,
}

struct Entry {
    name: String,
    directory: PathBuf,
    folder: bool,
    size: u64,
    times: [u64; 3],
    icon: OnceLock<Option<i32>>,
}

impl Entry {
    fn folder(name: String, directory: PathBuf) -> Self {
        Self {
            name,
            directory,
            folder: true,
            size: 0,
            times: [0; 3],
            icon: OnceLock::new(),
        }
    }

    fn extension(&self) -> &str {
        if self.folder {
            ""
        } else {
            extension(&self.name)
        }
    }

    fn full_path(&self) -> PathBuf {
        if self.name == ".." {
            self.directory.clone()
        } else {
            self.directory.join(&self.name)
        }
    }
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, tail)| tail)
}

fn directory(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return String::new();
    }
    format!("{}\\", path.to_string_lossy().trim_end_matches(['/', '\\']))
}

fn date_type(s: &str) -> usize {
    match s.to_ascii_lowercase().as_str() {
        "created" => 1,
        "accessed" => 2,
        _ => 0,
    }
}

#[derive(Clone)]
pub(crate) struct Listing {
    folder: PathBuf,
    totals: Totals,
    entries: Arc<[Entry]>,
    count: usize,
    offset: usize,
    hide_extensions: bool,
    recursive: Recursion,
}

impl Config {
    pub fn parse(opts: &Options) -> Result<Self> {
        let raw = |key: &str| opts.get(key).map_or("", String::as_str);
        let option = |key, default| crate::section::enabled_or(opts, key, default);
        let recursive = match crate::formula::integer(raw("recursive"))? {
            1 => Recursion::Totals,
            2 => Recursion::Files,
            _ => Recursion::None,
        };
        let order = match raw("sorttype").to_ascii_lowercase().as_str() {
            "" | "name" => Sort::Name,
            "size" => Sort::Size,
            "type" => Sort::Extension,
            "date" => Sort::Date(date_type(raw("sortdatetype"))),
            s => bail!("invalid FileView SortType={s}"),
        };
        let exclude = !opts.contains_key("extensions");
        let extensions = raw(if exclude {
            "excludeextensions"
        } else {
            "extensions"
        })
        .split(';')
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_lowercase)
        .collect();
        let wildcard = raw("wildcardsearch");
        Ok(Self {
            count: opts.get("count").map_or(Ok(1.), |s| number(s))?.max(1.) as usize,
            recursive,
            order,
            ascending: option("sortascending", true),
            show_parent: option("showdotdot", true),
            show_folders: option("showfolder", true),
            show_files: option("showfile", true),
            show_hidden: option("showhidden", true),
            show_system: option("showsystem", false),
            hide_extensions: option("hideextensions", false),
            extensions,
            exclude,
            wildcard: (!matches!(wildcard, "" | "*" | "*.*")).then(|| HSTRING::from(wildcard)),
        })
    }

    fn accept(&self, name: &str, meta: &Metadata) -> bool {
        let attributes = meta.file_attributes();
        if !self.show_hidden && attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0
            || !self.show_system && attributes & FILE_ATTRIBUTE_SYSTEM.0 != 0
        {
            return false;
        }
        let flat = self.recursive == Recursion::Files;
        if flat && meta.is_dir() {
            return true;
        }
        if self
            .wildcard
            .as_ref()
            .is_some_and(|f| !walk::matches(name, f))
        {
            return false;
        }
        if meta.is_dir() {
            return self.show_folders;
        }
        if !flat && !self.show_files {
            return false;
        }
        self.extensions.is_empty()
            || self.extensions.contains(&extension(name).to_lowercase()) != self.exclude
    }

    pub fn scan(&self, root: &Path) -> Result<Listing> {
        let mut entries = Vec::new();
        let mut totals = Totals::default();
        let flat = self.recursive == Recursion::Files;
        if root.as_os_str().is_empty() {
            entries.extend(platform::drives().map(|s| Entry::folder(s, PathBuf::new())));
            totals.folders = entries.len() as u64;
        } else {
            let options = walk::Options {
                recursive: self.recursive != Recursion::None,
                hidden: true,
                system: true,
            };
            walk::visit(root, options, |path, name, meta, depth| {
                let nested_totals = self.recursive == Recursion::Totals && depth > 0;
                if !nested_totals && !self.accept(name, meta) {
                    return Ok(false);
                }
                if meta.is_dir() {
                    if flat {
                        return Ok(true);
                    }
                    totals.folders += 1;
                } else {
                    totals.files += 1;
                    totals.bytes = totals.bytes.saturating_add(meta.len());
                }
                if !nested_totals {
                    entries.push(Entry {
                        name: name.into(),
                        directory: path.parent().unwrap_or(root).to_owned(),
                        folder: meta.is_dir(),
                        icon: OnceLock::new(),
                        size: if meta.is_dir() { 0 } else { meta.len() },
                        times: [
                            meta.last_write_time(),
                            meta.creation_time(),
                            meta.last_access_time(),
                        ],
                    });
                }
                Ok(true)
            })?;
            if self.show_parent && !flat && !root.as_os_str().is_empty() {
                entries.insert(0, Entry::folder("..".into(), root.to_owned()));
            }
        }
        let start = usize::from(entries.first().is_some_and(|e| e.name == ".."));
        entries[start..].sort_by_cached_key(|entry| {
            let name = entry.name.to_lowercase();
            let (value, ext) = match self.order {
                Sort::Name => (0, String::new()),
                Sort::Size => (entry.size, String::new()),
                Sort::Extension => (0, entry.extension().to_lowercase()),
                Sort::Date(index) => (entry.times[index], String::new()),
            };
            (!entry.folder, value, ext, name)
        });
        if !self.ascending {
            let folders = entries[start..].partition_point(|e| e.folder);
            let (dirs, files) = entries[start..].split_at_mut(folders);
            dirs.reverse();
            files.reverse();
        }
        Ok(Listing {
            folder: root.to_owned(),
            totals,
            entries: entries.into(),
            count: self.count,
            offset: 0,
            hide_extensions: self.hide_extensions,
            recursive: self.recursive,
        })
    }
}
impl Listing {
    pub(super) fn command(
        &self,
        selection: Option<Selection>,
        command: &str,
    ) -> Result<super::Navigation> {
        use super::Navigation;
        let command = command.trim();
        let (verb, argument) = match command.split_once(char::is_whitespace) {
            Some((verb, rest)) => (verb, rest.trim()),
            None => (command, ""),
        };
        let verb = verb.to_ascii_lowercase();
        let parent = || self.folder.parent().map(Path::to_owned).unwrap_or_default();
        let target = || {
            if argument.is_empty() {
                self.folder.clone()
            } else {
                PathBuf::from(argument.trim_matches('"'))
            }
        };
        if let Some(selection) = selection {
            let Some(entry) = selection.entry(self) else {
                return Ok(Navigation::Ignore);
            };
            match verb.as_str() {
                "open" => return Ok(Navigation::Open(entry.full_path())),
                "properties" => return Ok(Navigation::Properties(entry.full_path())),
                "contextmenu" => return Ok(Navigation::ContextMenu(entry.full_path())),
                "followpath" if self.recursive == Recursion::Files => {
                    return Ok(Navigation::Ignore);
                }
                "followpath" if !entry.folder => return Ok(Navigation::Open(entry.full_path())),
                "followpath" => {
                    let path = if entry.name == ".." {
                        parent()
                    } else {
                        entry.full_path()
                    };
                    return Ok(Navigation::Read(Some(path)));
                }
                _ => bail!("unsupported FileView child command {command}"),
            }
        }
        let step = argument
            .split_ascii_whitespace()
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        if matches!(verb.as_str(), "properties" | "contextmenu") {
            let navigation = if verb == "properties" {
                Navigation::Properties(target())
            } else {
                Navigation::ContextMenu(target())
            };
            return Ok(
                if self.folder.as_os_str().is_empty() && argument.is_empty() {
                    Navigation::Ignore
                } else {
                    navigation
                },
            );
        }
        let last = self.entries.len().saturating_sub(self.count);
        let offset = match verb.as_str() {
            "update" => return Ok(Navigation::Read(None)),
            "previousfolder" if self.recursive == Recursion::Files => {
                return Ok(Navigation::Ignore);
            }
            "previousfolder" => return Ok(Navigation::Read(Some(parent()))),
            "pageup" => self.offset.saturating_sub(self.count),
            "pagedown" => self.offset.saturating_add(self.count).min(last),
            "indexup" => self.offset.saturating_sub(step),
            "indexdown" => self.offset.saturating_add(step).min(last),
            _ => bail!("unsupported FileView command {command}"),
        };
        Ok(if offset == self.offset {
            Navigation::Ignore
        } else {
            let mut page = self.clone();
            page.offset = offset;
            Navigation::Page(page)
        })
    }
}
