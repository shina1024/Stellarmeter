use crate::{background, measure::Clock, skin::Skin, system_locale};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use stellarmeter_policy::Permissions;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub fn discover(root: &Path) -> Result<Vec<PathBuf>> {
    let mut pending = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).with_context(|| dir.display().to_string())? {
            let entry = entry?;
            let info = entry.metadata()?;
            if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
                continue;
            }
            let path = entry.path();
            if info.is_dir() {
                let name = entry.file_name();
                if !name.eq_ignore_ascii_case("@Resources") && !name.eq_ignore_ascii_case("@Vault")
                {
                    pending.push(path);
                }
            } else if info.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
            {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn inspect(path: &Path, clock: Clock, permissions: Permissions) -> Result<(usize, usize)> {
    let mut skin = Skin::load_with(path, permissions)?;
    skin.measures.validate_plugins()?;
    skin.measures.validate_scripts(&skin.ini)?;
    skin.tick(clock)?;
    skin.measures.validate_plugins()?;
    skin.measures.validate_static_formulas()?;
    background::load(&skin)?;
    Ok((skin.measures.values.len(), skin.layers.len()))
}

pub fn run(input: &Path, permissions: Permissions) -> Result<()> {
    let folder = input.is_dir();
    let paths = if folder {
        discover(input)?
    } else {
        vec![input.to_owned()]
    };
    ensure!(
        !paths.is_empty(),
        "no skins found under {}",
        input.display()
    );
    let clock = Clock {
        now: Local::now(),
        locale: system_locale(),
    };
    let mut passed = 0;
    for path in &paths {
        let name = if folder {
            path.strip_prefix(input)?
        } else {
            path
        };
        match inspect(path, clock, permissions) {
            Ok((measures, meters)) => {
                passed += 1;
                println!(
                    "OK    {}  (measures={measures}, meters={meters})",
                    name.display()
                );
            }
            Err(error) => println!("FAIL  {}  {error:#}", name.display()),
        }
    }
    println!("Initialized {passed}/{} skins.", paths.len());
    ensure!(
        passed == paths.len(),
        "failed to initialize {} skin(s)",
        paths.len() - passed
    );
    Ok(())
}
