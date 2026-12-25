use crate::check;
use anyhow::Result;
use std::{
    collections::HashSet,
    env,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Source {
    pub label: String,
    pub directory: PathBuf,
}

#[derive(Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub title: String,
    pub group: String,
    pub relative: String,
    temporary: bool,
}

pub fn sources(directory: Option<PathBuf>) -> Vec<Source> {
    if let Some(path) = directory {
        return vec![Source {
            label: name(&path),
            directory: path,
        }];
    }
    let mut sources = Vec::new();
    for (prefix, suffix) in [
        ("USERPROFILE", "Documents/Rainmeter/Skins"),
        ("ProgramFiles", "Rainmeter/Defaults/Skins"),
    ] {
        let Some(folder) = env::var_os(prefix) else {
            continue;
        };
        let directory = PathBuf::from(folder).join(suffix);
        if directory.is_dir() {
            sources.push(Source {
                label: "Rainmeter".into(),
                directory,
            });
            break;
        }
    }
    let examples = PathBuf::from("examples");
    if examples.is_dir() {
        sources.push(Source {
            label: crate::language::text(crate::language::id::SAMPLES),
            directory: examples,
        });
    }
    sources
}

fn name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub fn scan(sources: &[Source]) -> Result<Vec<Entry>> {
    let mut paths = HashSet::new();
    let mut entries = Vec::new();
    for source in sources {
        let root = std::path::absolute(&source.directory)?;
        for path in check::discover(&root)? {
            if !paths.insert(path.clone()) {
                continue;
            }
            let relative = path.strip_prefix(&root)?;
            let group = relative
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| source.label.clone());
            entries.push(Entry {
                title: path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                relative: relative.to_string_lossy().into_owned(),
                group,
                path,
                temporary: false,
            });
        }
    }
    Ok(entries)
}

pub fn include_active<'a>(entries: &mut Vec<Entry>, active: impl Iterator<Item = &'a PathBuf>) {
    let mut open: HashSet<_> = active.collect();
    entries.retain(|entry| open.remove(&entry.path) || !entry.temporary);
    let mut extra = Vec::from_iter(open);
    extra.sort();
    for path in extra {
        entries.push(Entry {
            title: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            group: path.parent().map(name).unwrap_or_default(),
            relative: path.to_string_lossy().into_owned(),
            path: path.clone(),
            temporary: true,
        });
    }
}

pub fn append(entries: &mut Vec<Entry>, additional: Vec<Entry>) -> Option<usize> {
    let first = additional.first()?.path.clone();
    entries.retain(|e| !e.temporary || !additional.iter().any(|new| new.path == e.path));
    let mut paths = entries
        .iter()
        .map(|e| e.path.clone())
        .collect::<HashSet<_>>();
    entries.extend(
        additional
            .into_iter()
            .filter(|entry| paths.insert(entry.path.clone())),
    );
    entries.iter().position(|entry| entry.path == first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_distinct_groups_and_keeps_invalid_skins_selectable() -> Result<()> {
        let folder = PathBuf::from("tests/fixtures/scan");
        let mut roots = sources(Some(folder));
        roots.push(roots[0].clone());
        let entries = scan(&roots)?;
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].title, "Broken");
        assert_eq!(entries[1].group, "Sub");
        assert!(entries[1].path.is_absolute());
        assert_eq!(entries[1].relative, r"Sub\Clock.INI");
        Ok(())
    }

    #[test]
    fn absence_is_distinct_from_a_failed_scan() {
        let roots = |path| sources(Some(PathBuf::from(path)));
        assert!(scan(&roots("src/skin")).unwrap().is_empty());
        assert!(scan(&roots("tests/fixtures/does-not-exist")).is_err());
    }

    #[test]
    fn adding_a_subfolder_selects_it_without_duplicate_rows() -> Result<()> {
        let scan_folder = |path| scan(&sources(Some(PathBuf::from(path))));
        let mut current = scan_folder("tests/fixtures/scan")?;
        let folder = scan_folder("tests/fixtures/scan/Sub")?;
        assert_eq!(append(&mut current, folder), Some(1));
        assert_eq!(current.len(), 2);
        assert_eq!(append(&mut current, scan_folder("examples")?), Some(2));
        assert_eq!(current[2].group, "examples");
        Ok(())
    }

    #[test]
    fn skins_opened_by_bangs_follow_their_window_until_indexed() -> Result<()> {
        let folder = sources(Some(PathBuf::from("tests/fixtures/scan/Sub")));
        let file = std::path::absolute("tests/fixtures/scan/Sub/Clock.INI")?;
        let mut current = Vec::new();
        include_active(&mut current, std::iter::once(&file));
        assert_eq!(current.len(), 1);
        assert!(current[0].temporary);
        include_active(&mut current, std::iter::empty());
        assert!(current.is_empty());
        include_active(&mut current, std::iter::once(&file));
        append(&mut current, scan(&folder)?);
        include_active(&mut current, std::iter::empty());
        assert_eq!(current.len(), 1);
        assert!(!current[0].temporary);
        Ok(())
    }
}
