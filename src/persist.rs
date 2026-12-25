mod document;
#[cfg(test)]
mod tests;

use crate::{
    config,
    formula::{format_result, number},
    ini::Ini,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

#[derive(Clone)]
pub struct Change {
    section: String,
    key: String,
    value: String,
    path: Option<PathBuf>,
}

impl Change {
    pub fn new(section: &str, key: &str, value: &str, file: Option<&str>) -> Result<Self> {
        let section = section.trim();
        let key = key.trim();
        ensure!(
            !section.is_empty() && !section.contains(['[', ']', '\n', '\r', '\0']),
            "invalid WriteKeyValue section"
        );
        ensure!(
            !key.is_empty()
                && !key.starts_with(['[', ';'])
                && !key.contains(['=', '\n', '\r', '\0']),
            "invalid WriteKeyValue key"
        );
        ensure!(!value.contains('\0'), "invalid WriteKeyValue value");
        let value = if value.starts_with('(')
            && value.ends_with(')')
            && let Ok(n) = number(value)
        {
            format_result(n)
        } else {
            value.replace("\r\n", "\n").replace(['\r', '\n'], "#CRLF#")
        };
        Ok(Self {
            section: section.into(),
            key: key.into(),
            value,
            path: file.map(PathBuf::from),
        })
    }

    fn destination(&self, ini: &Ini) -> Result<PathBuf> {
        let current = ini
            .variable("currentfile")
            .context("missing skin filename")?;
        destination(
            ini,
            self.path.as_deref().unwrap_or_else(|| Path::new(current)),
            true,
        )
    }
}

pub fn destination(ini: &Ini, file: &Path, existing: bool) -> Result<PathBuf> {
    let dir = Path::new(
        ini.variable("currentpath")
            .context("missing skin directory")?,
    );
    let path = dir.join(file);
    ensure!(
        config::local_path(&path) && !file.as_os_str().is_empty(),
        "expected a local file"
    );
    for part in file.components() {
        match part {
            Component::ParentDir => anyhow::bail!("parent traversal is not allowed"),
            Component::Normal(name) => ensure!(
                !name.to_string_lossy().contains([':', '\0']),
                "invalid filename"
            ),
            _ => {}
        }
    }
    let parent = path
        .parent()
        .context("missing parent directory")?
        .canonicalize()?;
    let roots = [ini.library().map(Path::to_owned), config::settings()];
    ensure!(
        config::local_path(&parent)
            && roots
                .into_iter()
                .flatten()
                .filter(|root| config::local_path(root))
                .filter_map(|root| root.canonicalize().ok())
                .any(|root| parent.starts_with(root)),
        "file outside skin and settings folders"
    );
    let target = parent.join(path.file_name().context("missing filename")?);
    match target.symlink_metadata() {
        Ok(metadata) => {
            ensure!(
                metadata.is_file()
                    && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
                "expected a regular file"
            );
            ensure!(!metadata.permissions().readonly(), "file is read-only");
        }
        Err(error) if !existing && error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(target)
}

pub fn replace(path: &Path, data: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().context("missing target directory")?)?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}

pub fn save(ini: &Ini, changes: Vec<Change>) {
    let mut by_file: BTreeMap<PathBuf, Vec<Change>> = BTreeMap::new();
    for change in changes {
        match change.destination(ini) {
            Ok(path) => by_file.entry(path).or_default().push(change),
            Err(error) => eprintln!("WriteKeyValue: {error:#}"),
        }
    }
    for (path, edits) in by_file {
        if let Err(error) = update(&path, &edits) {
            eprintln!("WriteKeyValue {}: {error:#}", path.display());
        }
    }
}

pub fn write(ini: &Ini, change: &Change) -> Result<()> {
    let path = change.destination(ini)?;
    update(&path, std::slice::from_ref(change))
}

pub fn update(path: &Path, edits: &[Change]) -> Result<()> {
    ensure!(
        path.metadata()?.len() <= 16 * 1024 * 1024,
        "INI exceeds 16 MiB"
    );
    let original = fs::read(path)?;
    let bytes = document::edit(&original, edits)?;
    if bytes != original {
        ensure!(fs::read(path)? == original, "file changed while editing");
        replace(path, &bytes)?;
    }
    Ok(())
}

pub fn replace_section(path: &Path, section: &str, entries: &[(String, String)]) -> Result<()> {
    ensure!(config::local_path(path), "expected a local INI file");
    let (existed, original) = match path.symlink_metadata() {
        Ok(metadata) => {
            ensure!(
                metadata.is_file()
                    && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
                "expected a regular INI file"
            );
            ensure!(metadata.len() <= 16 * 1024 * 1024, "INI exceeds 16 MiB");
            (true, fs::read(path)?)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (false, Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let bytes = document::replace_section(&original, section, entries)?;
    if !existed || bytes != original {
        ensure!(
            !existed || fs::read(path)? == original,
            "file changed while editing"
        );
        replace(path, &bytes)?;
    }
    Ok(())
}
