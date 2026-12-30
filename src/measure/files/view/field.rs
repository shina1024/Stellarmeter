use super::{Entry, Listing, date_type, directory, platform};
use crate::{ini::Options, raster::system_image};
use anyhow::Result;

#[derive(Clone, Copy)]
enum Type {
    FolderPath,
    FolderSize,
    FileCount,
    FolderCount,
    Name,
    Extension,
    Size,
    Date(usize),
    Icon(u32),
    FilePath,
    PathToFile,
}

#[derive(Clone, Copy)]
pub(in crate::measure::files) struct Selection {
    kind: Type,
    index: usize,
    absolute: bool,
}

impl Selection {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let raw = |key: &str| opts.get(key).map_or("", String::as_str);
        let kind_raw = raw("type");
        let kind = match kind_raw.to_ascii_lowercase().as_str() {
            "" | "folderpath" => Type::FolderPath,
            "foldersize" => Type::FolderSize,
            "filecount" => Type::FileCount,
            "foldercount" => Type::FolderCount,
            "filename" => Type::Name,
            "filetype" => Type::Extension,
            "filesize" => Type::Size,
            "filedate" => Type::Date(date_type(raw("datetype"), source, "DateType")),
            "icon" => {
                let icon_size = raw("iconsize");
                let size = match icon_size.to_ascii_lowercase().as_str() {
                    "" | "small" | "medium" | "large" | "extralarge" => {
                        system_image::size(icon_size)
                    }
                    _ => {
                        crate::measure::invalid_enum(source, "IconSize", icon_size);
                        system_image::size("medium")
                    }
                };
                Type::Icon(size)
            }
            "filepath" => Type::FilePath,
            "pathtofile" => Type::PathToFile,
            _ => {
                crate::measure::invalid_enum(source, "Type", kind_raw);
                Type::FolderPath
            }
        };
        let index = crate::measure::string::read_int(raw("index"), 1);
        Ok(Self {
            kind,
            index: if index < 1 { 1 } else { (index as usize) - 1 },
            absolute: crate::section::enabled(opts, "ignorecount"),
        })
    }

    pub fn textual(&self) -> bool {
        !matches!(
            self.kind,
            Type::FolderSize | Type::FileCount | Type::FolderCount
        )
    }

    pub fn is_icon(&self) -> bool {
        matches!(self.kind, Type::Icon(_))
    }

    pub(super) fn entry(self, listing: &Listing) -> Option<&Entry> {
        let index = if self.absolute {
            self.index
        } else {
            listing.offset + self.index % listing.count
        };
        listing.entries.get(index)
    }

    pub fn value(self, listing: &Listing) -> (f64, Option<String>) {
        let text = |s| (0., Some(s));
        match self.kind {
            Type::FolderPath => return text(directory(&listing.folder)),
            Type::FolderSize => return (listing.totals.bytes as f64, None),
            Type::FileCount => return (listing.totals.files as f64, None),
            Type::FolderCount => return (listing.totals.folders as f64, None),
            _ => {}
        }
        let Some(entry) = self.entry(listing) else {
            return text(String::new());
        };
        match self.kind {
            Type::Name if listing.hide_extensions && !entry.folder => text(
                entry
                    .name
                    .rsplit_once('.')
                    .map_or(&entry.name[..], |(base, _)| base)
                    .into(),
            ),
            Type::Name => text(entry.name.clone()),
            Type::Extension => text(entry.extension().into()),
            Type::Icon(size) => {
                let index = entry
                    .icon
                    .get_or_init(|| system_image::index(&entry.full_path(), entry.folder));
                text(index.map_or_else(String::new, |index| format!("SystemImage:{index},{size}")))
            }
            Type::Size => (if entry.folder { 0. } else { entry.size as f64 }, None),
            Type::Date(index) => platform::date(entry.times[index]).map_or_else(
                || text(String::new()),
                |(seconds, date)| (seconds, Some(date)),
            ),
            Type::FilePath if entry.name == ".." => text(directory(&listing.folder)),
            Type::FilePath => text(entry.full_path().to_string_lossy().into_owned()),
            Type::PathToFile => text(directory(&entry.directory)),
            _ => text(String::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_selection_enums_fall_back_and_log() {
        let selection = Selection::parse(
            &Options::from([("type".into(), "Bogus".into())]),
            "fileview-type-fallback-test",
        )
        .unwrap();
        assert!(matches!(selection.kind, Type::FolderPath));

        let selection = Selection::parse(
            &Options::from([
                ("type".into(), "FileDate".into()),
                ("datetype".into(), "Bogus".into()),
            ]),
            "fileview-datetype-fallback-test",
        )
        .unwrap();
        assert!(matches!(selection.kind, Type::Date(0)));

        let selection = Selection::parse(
            &Options::from([
                ("type".into(), "Icon".into()),
                ("iconsize".into(), "Bogus".into()),
            ]),
            "fileview-iconsize-fallback-test",
        )
        .unwrap();
        assert!(matches!(selection.kind, Type::Icon(size) if size == system_image::size("medium")));

        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "fileview-type-fallback-test" && message == "Type=Bogus is not valid"
        }));
        assert!(entries.iter().any(|(source, message)| {
            source == "fileview-datetype-fallback-test" && message == "DateType=Bogus is not valid"
        }));
        assert!(entries.iter().any(|(source, message)| {
            source == "fileview-iconsize-fallback-test" && message == "IconSize=Bogus is not valid"
        }));
    }
}
