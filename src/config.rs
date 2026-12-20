use anyhow::{Context, Result, ensure};
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(path.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
}

pub fn settings() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("Stellarmeter"))
}

pub fn library(directory: &Path) -> &Path {
    directory
        .ancestors()
        .find(|p| {
            p.parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n.eq_ignore_ascii_case("Skins"))
                || p.join("@Resources").is_dir()
        })
        .unwrap_or(directory)
        .parent()
        .unwrap_or(directory)
}

pub fn same_name(a: &str, b: &str) -> bool {
    a.replace('/', "\\").to_lowercase() == b.replace('/', "\\").to_lowercase()
}

fn validate_part(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\0'])
        && !name.ends_with([' ', '.'])
        && !name.eq_ignore_ascii_case("@Resources")
        && !name.eq_ignore_ascii_case("@Vault")
}

pub fn variants(library: &Path, config: &str) -> Result<Vec<PathBuf>> {
    let mut directory = library.to_owned();
    for name in config.split(['/', '\\']) {
        ensure!(validate_part(name), "invalid config name: {config}");
        directory.push(name);
        let metadata = directory.symlink_metadata()?;
        ensure!(
            metadata.is_dir() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "not a skin folder: {config}"
        );
    }
    let canonical = directory.canonicalize()?;
    let relative = canonical
        .strip_prefix(library.canonicalize()?)
        .with_context(|| format!("config outside the skins folder: {config}"))?;
    let directory = library.join(relative);
    let mut files = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
        let path = entry.path();
        if path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("ini"))
        {
            continue;
        }
        let metadata = entry.metadata()?;
        if metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
            files.push(path);
        }
    }
    files.sort_by_cached_key(|path| path.to_string_lossy().to_lowercase());
    ensure!(!files.is_empty(), "no skin variants found for {config}");
    Ok(files)
}

pub fn choose<'a>(
    variants: &'a [PathBuf],
    requested: Option<&str>,
    active: Option<&Path>,
) -> Result<&'a Path> {
    let matches_file = |path: &Path, name: &str| {
        path.file_name()
            .is_some_and(|p| same_name(&p.to_string_lossy(), name))
    };
    if let Some(file) = requested {
        ensure!(validate_part(file), "invalid skin filename: {file}");
        return variants
            .iter()
            .find(|p| matches_file(p, file))
            .map(PathBuf::as_path)
            .with_context(|| format!("missing skin variant: {file}"));
    }
    ensure!(!variants.is_empty(), "no skin variants");
    let index = active
        .and_then(Path::file_name)
        .and_then(|name| {
            variants
                .iter()
                .position(|p| matches_file(p, &name.to_string_lossy()))
        })
        .map_or(0, |index| (index + 1) % variants.len());
    Ok(&variants[index])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_the_top_level_even_without_resources() {
        assert_eq!(
            library(Path::new(r"C:\Demo\Skins\Suite\Clock\Compact")),
            Path::new(r"C:\Demo\Skins")
        );
        assert!(same_name("Suite/Clock", r"SUITE\clock"));
        assert!(!same_name("Suite", "Suite/Clock"));
    }

    #[test]
    fn variants_cycle_and_match_only_direct_ini_files() -> Result<()> {
        let files = variants(Path::new("tests/fixtures"), "scan")?;
        assert_eq!(files, [PathBuf::from("tests/fixtures/scan/Broken.ini")]);
        let files = vec![PathBuf::from("A.ini"), PathBuf::from("Small B.ini")];
        assert_eq!(choose(&files, None, None)?, files[0]);
        assert_eq!(choose(&files, None, Some(&files[0]))?, files[1]);
        assert_eq!(choose(&files, None, Some(&files[1]))?, files[0]);
        assert_eq!(choose(&files, Some("small B.INI"), None)?, files[1]);
        assert!(choose(&files, Some("../A.ini"), None).is_err());
        assert!(choose(&files, Some("absent.ini"), None).is_err());
        Ok(())
    }

    #[test]
    fn excludes_non_config_paths() {
        for key in [
            r"..\examples",
            "scan/../scan",
            "scan/@Resources",
            "scan/@vault",
            r"C:\examples",
            r"\\server\share",
            "scan/.",
            "scan/",
            "",
        ] {
            assert!(variants(Path::new("tests/fixtures"), key).is_err(), "{key}");
        }
    }
}
