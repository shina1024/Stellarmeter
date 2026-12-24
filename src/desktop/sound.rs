use crate::{config, ini::Ini};
use anyhow::{Context, Result, ensure};
use std::{
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::Media::Audio::{
        PlaySoundW, SND_ASYNC, SND_FILENAME, SND_LOOP, SND_NODEFAULT, SND_PURGE,
    },
    core::PCWSTR,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Play { file: PathBuf, looped: bool },
    Stop,
}

pub fn resolve(ini: &Ini, file: &str) -> Result<PathBuf> {
    ensure!(!file.trim().is_empty(), "missing Play sound file");
    let path = Path::new(file);
    let path = if path.is_absolute() {
        path.to_owned()
    } else {
        Path::new(
            ini.variable("currentpath")
                .context("missing skin directory")?,
        )
        .join(path)
    };
    ensure!(config::local_path(&path), "expected a local file");
    Ok(path)
}

pub fn execute(command: Command) -> Result<()> {
    match command {
        Command::Play { file, looped } => play(&file, looped),
        Command::Stop => {
            // SAFETY: SND_PURGE stops the process-wide PlaySound playback with no buffers.
            unsafe {
                let _ = PlaySoundW(PCWSTR::null(), None, SND_PURGE);
            }
            Ok(())
        }
    }
}

fn play(path: &Path, looped: bool) -> Result<()> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut flags = SND_FILENAME | SND_ASYNC;
    if looped {
        flags |= SND_LOOP | SND_NODEFAULT;
    }
    // SAFETY: `wide` is a NUL-terminated UTF-16 path that stays alive for the call.
    let played = unsafe { PlaySoundW(PCWSTR(wide.as_ptr()), None, flags) };
    ensure!(played.as_bool(), "failed to play {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn resolve_uses_the_skin_directory_for_relative_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("skin.ini");
        fs::write(&path, b"[Rainmeter]\nUpdate=-1\n")?;
        let ini = Ini::load(&path, Some(dir.path()))?;
        assert_eq!(resolve(&ini, "click.wav")?, dir.path().join("click.wav"));
        assert_eq!(
            resolve(&ini, r"C:\Sounds\click.wav")?,
            PathBuf::from(r"C:\Sounds\click.wav")
        );
        assert!(resolve(&ini, "").is_err());
        assert!(resolve(&ini, r"\\server\share\click.wav").is_err());
        Ok(())
    }
}
