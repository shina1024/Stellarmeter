mod field;
mod platform;
pub(super) use field::Selection;

use super::{folder::Totals, walk};
use crate::ini::Options;
use anyhow::Result;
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

fn date_type(value: &str, source: &str, option: &str) -> usize {
    match value.to_ascii_lowercase().as_str() {
        "" | "modified" => 0,
        "created" => 1,
        "accessed" => 2,
        _ => {
            crate::measure::invalid_enum(source, option, value);
            0
        }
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
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let raw = |key: &str| opts.get(key).map_or("", String::as_str);
        let option = |key, default| crate::section::enabled_or(opts, key, default);
        let recursive = match crate::measure::string::read_int(raw("recursive"), 0) {
            1 => Recursion::Totals,
            2 => Recursion::Files,
            0 => Recursion::None,
            _ => {
                crate::debug::push_log("Warning", source.to_owned(), "Invalid Recursive type");
                Recursion::None
            }
        };
        let sort_type = raw("sorttype");
        let order = match sort_type.to_ascii_lowercase().as_str() {
            "" | "name" => Sort::Name,
            "size" => Sort::Size,
            "type" => Sort::Extension,
            "date" => Sort::Date(date_type(raw("sortdatetype"), source, "SortDateType")),
            _ => {
                crate::measure::invalid_enum(source, "SortType", sort_type);
                Sort::Name
            }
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
            count: crate::measure::string::read_int(raw("count"), 1).max(1) as usize,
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
        name: &str,
    ) -> Result<super::Navigation> {
        use super::Navigation;
        if let Some(selection) = selection {
            let Some(entry) = selection.entry(self) else {
                unknown_command(name, command);
                return Ok(Navigation::Ignore);
            };
            if command.eq_ignore_ascii_case("open") {
                return Ok(Navigation::Open(self.entry_command_path(entry)));
            }
            if command.eq_ignore_ascii_case("properties") {
                return Ok(Navigation::Properties(self.entry_command_path(entry)));
            }
            if command.eq_ignore_ascii_case("contextmenu") {
                return Ok(Navigation::ContextMenu(self.entry_command_path(entry)));
            }
            if command.eq_ignore_ascii_case("followpath") {
                if self.recursive == Recursion::Files {
                    unknown_command(name, command);
                    return Ok(Navigation::Ignore);
                }
                if !entry.folder {
                    return Ok(Navigation::Open(entry.full_path()));
                }
                let path = if entry.name == ".." {
                    self.parent_folder()
                } else {
                    entry.full_path()
                };
                return Ok(Navigation::Read(Some(path)));
            }
            unknown_command(name, command);
            return Ok(Navigation::Ignore);
        }
        if self.entries.len() > self.count {
            if command.eq_ignore_ascii_case("pageup") {
                return Ok(self.page(self.offset.saturating_sub(self.count)));
            }
            if command.eq_ignore_ascii_case("pagedown") {
                let last = self.entries.len().saturating_sub(self.count);
                return Ok(self.page(self.offset.saturating_add(self.count).min(last)));
            }
            if let Some(rest) = strip_prefix_ignore_ascii_case(command, "indexup")
                && (rest.is_empty() || rest.starts_with(' '))
            {
                let shift = if rest.is_empty() {
                    1
                } else {
                    crate::measure::string::read_int_prefix(&rest[1..]).max(1)
                };
                return Ok(self.page(self.offset.saturating_sub(shift as usize)));
            }
            if let Some(rest) = strip_prefix_ignore_ascii_case(command, "indexdown")
                && (rest.is_empty() || rest.starts_with(' '))
            {
                let shift = if rest.is_empty() {
                    1
                } else {
                    crate::measure::string::read_int_prefix(&rest[1..]).max(1)
                };
                let last = self.entries.len().saturating_sub(self.count);
                return Ok(self.page(self.offset.saturating_add(shift as usize).min(last)));
            }
        }
        if command.eq_ignore_ascii_case("update") {
            return Ok(Navigation::Read(None));
        }
        if command.eq_ignore_ascii_case("contextmenu") {
            return Ok(if self.folder.as_os_str().is_empty() {
                Navigation::Ignore
            } else {
                Navigation::ContextMenu(self.folder.clone())
            });
        }
        if command.eq_ignore_ascii_case("properties") {
            return Ok(if self.folder.as_os_str().is_empty() {
                Navigation::Ignore
            } else {
                Navigation::Properties(self.folder.clone())
            });
        }
        if self.recursive != Recursion::Files && command.eq_ignore_ascii_case("previousfolder") {
            return Ok(Navigation::Read(Some(self.parent_folder())));
        }
        if let Some(space) = command.find(' ') {
            let argument = &command[space + 1..];
            if argument.is_empty() {
                return Ok(Navigation::Ignore);
            }
            if strip_prefix_ignore_ascii_case(command, "contextmenu").is_some() {
                return Ok(Navigation::ContextMenu(PathBuf::from(argument)));
            }
            if strip_prefix_ignore_ascii_case(command, "properties").is_some() {
                return Ok(Navigation::Properties(PathBuf::from(argument)));
            }
            crate::debug::push_log(
                "Warning",
                name.to_owned(),
                format!("!CommandMeasure: Unknown path: {argument}"),
            );
        }
        Ok(Navigation::Ignore)
    }

    fn parent_folder(&self) -> PathBuf {
        self.folder.parent().map(Path::to_owned).unwrap_or_default()
    }

    fn entry_command_path(&self, entry: &Entry) -> PathBuf {
        if entry.name == ".." {
            self.parent_folder()
        } else {
            entry.full_path()
        }
    }

    fn page(&self, offset: usize) -> super::Navigation {
        if offset == self.offset {
            super::Navigation::Ignore
        } else {
            let mut page = self.clone();
            page.offset = offset;
            super::Navigation::Page(page)
        }
    }
}

fn strip_prefix_ignore_ascii_case<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    value
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &value[prefix.len()..])
}

pub(super) fn unknown_command(name: &str, command: &str) {
    crate::debug::push_log(
        "Warning",
        name.to_owned(),
        format!("!CommandMeasure: Unknown command: {command}"),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_sort_options_fall_back_and_log() {
        let config = Config::parse(
            &Options::from([("sorttype".into(), "Bogus".into())]),
            "fileview-sorttype-fallback-test",
        )
        .unwrap();
        assert!(matches!(config.order, Sort::Name));

        let config = Config::parse(
            &Options::from([
                ("sorttype".into(), "date".into()),
                ("sortdatetype".into(), "Bogus".into()),
            ]),
            "fileview-sortdatetype-fallback-test",
        )
        .unwrap();
        assert!(matches!(config.order, Sort::Date(0)));

        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "fileview-sorttype-fallback-test" && message == "SortType=Bogus is not valid"
        }));
        assert!(entries.iter().any(|(source, message)| {
            source == "fileview-sortdatetype-fallback-test"
                && message == "SortDateType=Bogus is not valid"
        }));
    }

    #[test]
    fn invalid_recursive_type_falls_back_and_logs() {
        let config = Config::parse(
            &Options::from([("recursive".into(), "3".into())]),
            "fileview-recursive-fallback-test",
        )
        .unwrap();
        assert!(matches!(config.recursive, Recursion::None));
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "fileview-recursive-fallback-test"
                        && message == "Invalid Recursive type"
                })
        );
    }
}
