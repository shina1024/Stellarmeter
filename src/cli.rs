use anyhow::{Context, Result, bail, ensure};
use std::{env, ffi::OsString, path::PathBuf};

pub const USAGE: &str =
    "Stellarmeter [--desktop] [--click-through] [--allow-web] [--allow-launch] [--allow-script] [--allow-write] [--allow-clipboard] [skin.ini ...]
Stellarmeter --manage [folder]\nStellarmeter --check [skin.ini | folder]";

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub desktop: bool,
    pub through: bool,
    pub allow_web: bool,
    pub allow_launch: bool,
    pub allow_script: bool,
    pub allow_write: bool,
    pub allow_clipboard: bool,
}

pub enum Command {
    Help,
    Check(PathBuf),
    Manage(Option<PathBuf>, Flags),
    Show(Vec<PathBuf>, Flags),
}

impl Command {
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self> {
        let mut check = false;
        let mut manage = false;
        let mut flags = Flags::default();
        let mut inputs = Vec::new();
        for arg in args {
            match arg.to_str() {
                Some("--help" | "-h") => return Ok(Self::Help),
                Some("--desktop") => flags.desktop = true,
                Some("--click-through") => flags.through = true,
                Some("--allow-web") => flags.allow_web = true,
                Some("--allow-launch") => flags.allow_launch = true,
                Some("--allow-script") => flags.allow_script = true,
                Some("--allow-write") => flags.allow_write = true,
                Some("--allow-clipboard") => flags.allow_clipboard = true,
                Some("--check") => check = true,
                Some("--manage") => manage = true,
                Some(value) if value.starts_with("--") => bail!("unexpected argument {arg:?}"),
                _ => inputs.push(PathBuf::from(arg)),
            }
        }
        if manage {
            ensure!(!check, "choose either --manage or --check");
            ensure!(inputs.len() <= 1, "--manage accepts at most one folder");
            return Ok(Self::Manage(inputs.pop(), flags));
        }
        if inputs.is_empty() {
            inputs.push(skin_path()?);
        }
        if check {
            ensure!(inputs.len() == 1, "--check expects one file or folder");
            return Ok(Self::Check(inputs.remove(0)));
        }
        let mut unique = std::collections::HashSet::new();
        inputs.retain(|p| unique.insert(p.canonicalize().unwrap_or_else(|_| p.clone())));
        Ok(Self::Show(inputs, flags))
    }
}

fn skin_path() -> Result<PathBuf> {
    [
        ("USERPROFILE", "Documents/Rainmeter/Skins"),
        ("ProgramFiles", "Rainmeter/Defaults/Skins"),
    ]
    .into_iter()
    .filter_map(|(var, dir)| {
        env::var_os(var).map(|base| {
            PathBuf::from(base)
                .join(dir)
                .join("illustro/Clock/Clock.ini")
        })
    })
    .chain([PathBuf::from("examples/Clock.ini")])
    .find(|p| p.is_file())
    .context("Clock.ini not found. Run Stellarmeter.exe <path-to-skin.ini>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_several_widgets_and_ignores_duplicate_paths() -> Result<()> {
        let args = [
            "examples/Clock.ini",
            "--desktop",
            "./examples/Clock.ini",
            "examples/Day.ini",
        ];
        let Command::Show(paths, flags) = Command::parse(args.map(OsString::from))? else {
            bail!("expected widgets")
        };
        assert_eq!(
            paths,
            [
                PathBuf::from("examples/Clock.ini"),
                PathBuf::from("examples/Day.ini")
            ]
        );
        assert!(flags.desktop);
        assert!(!flags.allow_clipboard);
        assert!(
            !flags.allow_web && !flags.allow_launch && !flags.allow_script && !flags.allow_write
        );
        Ok(())
    }

    #[test]
    fn check_does_not_silently_drop_extra_paths() {
        assert!(Command::parse(["--check", "one", "two"].map(OsString::from)).is_err());
    }

    #[test]
    fn manager_accepts_one_optional_root_and_keeps_widget_flags() -> Result<()> {
        assert!(matches!(
            Command::parse(["--manage"].map(OsString::from))?,
            Command::Manage(None, _)
        ));
        let args = [
            "--manage",
            "examples",
            "--desktop",
            "--allow-web",
            "--allow-script",
            "--allow-write",
            "--allow-clipboard",
        ];
        let Command::Manage(Some(root), flags) = Command::parse(args.map(OsString::from))? else {
            bail!("expected manager")
        };
        assert_eq!(root, PathBuf::from("examples"));
        assert!(flags.allow_clipboard);
        assert!(flags.desktop && flags.allow_web && flags.allow_script && flags.allow_write);
        assert!(!flags.through && !flags.allow_launch);
        assert!(Command::parse(["--manage", "--check"].map(OsString::from)).is_err());
        assert!(Command::parse(["--manage", "one", "two"].map(OsString::from)).is_err());
        Ok(())
    }
}
