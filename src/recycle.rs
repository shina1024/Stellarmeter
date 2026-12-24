use anyhow::Result;
use gpui::App;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::UI::Shell::{
        SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND, SHEmptyRecycleBinW,
    },
    core::PCWSTR,
};

static EMPTYING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecycleCommand {
    Open,
    Empty,
    EmptySilent,
}

impl RecycleCommand {
    pub fn parse(action: &str) -> Option<Self> {
        if action.eq_ignore_ascii_case("openbin") {
            Some(Self::Open)
        } else if action.eq_ignore_ascii_case("emptybin") {
            Some(Self::Empty)
        } else if action.eq_ignore_ascii_case("emptybinsilent") {
            Some(Self::EmptySilent)
        } else {
            None
        }
    }
}

pub fn execute(command: RecycleCommand, skin: &Path, cx: &App) -> Result<()> {
    match command {
        RecycleCommand::Open => crate::launch::open(
            &[
                "explorer.exe".into(),
                "/N,::{645FF040-5081-101B-9F08-00AA002F954E}".into(),
            ],
            skin,
            cx,
        ),
        RecycleCommand::Empty => empty(false),
        RecycleCommand::EmptySilent => empty(true),
    }
}

fn flags(silent: bool) -> u32 {
    if silent {
        SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND
    } else {
        0
    }
}

fn empty(silent: bool) -> Result<()> {
    if EMPTYING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Ok(());
    }
    let flags = flags(silent);
    std::thread::Builder::new()
        .name("stellarmeter-recycle".into())
        .spawn(move || {
            // SAFETY: null handles select all drives and the call has no borrowed inputs.
            if let Err(error) = unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), flags) } {
                eprintln!("RecycleManager: {error}");
            }
            EMPTYING.store(false, Ordering::Release);
        })
        .map(|_| ())
        .map_err(|error| {
            EMPTYING.store(false, Ordering::Release);
            error.into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_recycle_manager_commands_case_insensitively() {
        assert_eq!(RecycleCommand::parse("OpenBin"), Some(RecycleCommand::Open));
        assert_eq!(
            RecycleCommand::parse("emptybin"),
            Some(RecycleCommand::Empty)
        );
        assert_eq!(
            RecycleCommand::parse("EmptyBinSilent"),
            Some(RecycleCommand::EmptySilent)
        );
        assert_eq!(RecycleCommand::parse("Nope"), None);
    }

    #[test]
    fn empty_flags_match_rainmeter() {
        assert_eq!(flags(false), 0);
        assert_eq!(
            flags(true),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND
        );
    }
}
