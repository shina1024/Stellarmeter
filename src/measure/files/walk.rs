use anyhow::{Result, ensure};
use std::{
    fs::{self, Metadata},
    os::windows::fs::MetadataExt,
    path::Path,
};
use windows::{
    Win32::{
        Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
        },
        UI::Shell::PathMatchSpecW,
    },
    core::HSTRING,
};

#[derive(Clone, Copy, Default)]
pub(super) struct Options {
    pub recursive: bool,
    pub hidden: bool,
    pub system: bool,
}

pub(super) fn matches(name: &str, filter: &HSTRING) -> bool {
    let name = HSTRING::from(name);
    // SAFETY: Both HSTRINGs own NUL-terminated UTF-16 buffers through the call.
    unsafe { PathMatchSpecW(&name, filter).as_bool() }
}

pub(super) fn visit(
    root: &Path,
    options: Options,
    mut visit: impl FnMut(&Path, &str, &Metadata, usize) -> Result<bool>,
) -> Result<()> {
    let mut stack = vec![(root.to_owned(), 0)];
    let mut count = 0;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            count += 1;
            ensure!(count <= 250_000, "directory scan exceeds 250000 entries");
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let attr = meta.file_attributes();
            if attr & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
                || (!options.hidden && attr & FILE_ATTRIBUTE_HIDDEN.0 != 0)
                || (!options.system && attr & FILE_ATTRIBUTE_SYSTEM.0 != 0)
            {
                continue;
            }
            let path = entry.path();
            let descend = visit(&path, &entry.file_name().to_string_lossy(), &meta, depth)?;
            if descend && meta.is_dir() && options.recursive {
                stack.push((path, depth + 1));
            }
        }
    }
    Ok(())
}
