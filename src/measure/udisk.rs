use crate::ini::Options;
use anyhow::{Context, Result, bail, ensure};
use windows::{
    Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
    core::HSTRING,
};

pub(super) struct Removable {
    exclude: String,
    background: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Command {
    pub background: bool,
    letter: char,
    eject: bool,
}

impl Removable {
    pub fn parse(opts: &Options) -> Option<Self> {
        if !opts.get("drive")?.eq_ignore_ascii_case("Removable")
            || opts.contains_key("drivemeasure")
        {
            return None;
        }
        let background = match opts
            .get("mode")
            .map_or("Normal", String::as_str)
            .to_ascii_lowercase()
            .as_str()
        {
            "normal" | "normal_silent" => false,
            "multithread" | "multithread_silent" => true,
            _ => return None,
        };
        Some(Self {
            exclude: opts
                .get("exclude")
                .cloned()
                .unwrap_or_default()
                .to_ascii_uppercase(),
            background,
        })
    }

    pub fn read(&self, text: &mut Option<String>) -> (f64, f64) {
        // SAFETY: GetLogicalDrives returns a bitmask without accessing caller memory.
        let mask = unsafe { GetLogicalDrives() };
        let roots = self.select(mask, removable);
        *text = Some(roots.join("|"));
        (roots.len() as f64, 26.)
    }

    fn select(&self, mask: u32, matches: impl Fn(char) -> bool) -> Vec<String> {
        ('A'..='Z')
            .enumerate()
            .filter(|(index, letter)| {
                mask & (1 << index) != 0 && !self.exclude.contains(*letter) && matches(*letter)
            })
            .map(|(_, letter)| format!("{letter}:"))
            .collect()
    }

    pub fn command(&self, action: &str) -> Result<Command> {
        let (verb, target) = action
            .trim()
            .split_once('_')
            .context("expected a UDisk drive command")?;
        let eject = match verb.to_ascii_lowercase().as_str() {
            "open" => false,
            "remove" => true,
            _ => bail!("unsupported UDisk command {verb}"),
        };
        let [letter, b':'] = target.as_bytes() else {
            bail!("expected a drive letter")
        };
        let letter = char::from(letter.to_ascii_uppercase());
        ensure!(
            letter.is_ascii_uppercase() && !self.exclude.contains(letter),
            "invalid or excluded drive"
        );
        Ok(Command {
            letter,
            eject,
            background: self.background,
        })
    }
}

fn removable(letter: char) -> bool {
    let root = HSTRING::from(format!("{letter}:\\"));
    // SAFETY: root is a live NUL-terminated drive root for the synchronous call.
    unsafe { GetDriveTypeW(&root) == 2 }
}

impl Command {
    pub fn execute(&self) -> Result<()> {
        self.dispatch(removable, crate::launch::drive_verb)
    }

    fn dispatch(
        &self,
        check: impl Fn(char) -> bool,
        run: impl Fn(char, bool) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            check(self.letter),
            "{}: is not a removable drive",
            self.letter
        );
        run(self.letter, self.eject)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removable_selection_and_explicit_drive_actions() -> Result<()> {
        let disks = Removable::parse(&Options::from([
            ("drive".into(), "Removable".into()),
            ("exclude".into(), "D:".into()),
            ("mode".into(), "MultiThread".into()),
        ]))
        .unwrap();
        assert_eq!(disks.select(0b111100, |c| c != 'C'), ["E:", "F:"]);
        for invalid in [
            "Remove_D:",
            "Remove_1:",
            "Remove_E:\\file",
            "Remove_",
            "RemoveAll",
        ] {
            assert!(disks.command(invalid).is_err());
        }
        let command = disks.command("Remove_e:")?;
        assert!(command.background);
        assert!(
            command
                .dispatch(|_| false, |_, _| panic!("fixed disk"))
                .is_err()
        );
        command.dispatch(
            |_| true,
            |letter, eject| {
                assert_eq!((letter, eject), ('E', true));
                Ok(())
            },
        )?;
        assert!(!disks.command("Open_F:")?.eject);
        Ok(())
    }
}
