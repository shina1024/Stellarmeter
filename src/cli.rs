use anyhow::{Context, Result, bail, ensure};
use std::{env, ffi::OsString, path::PathBuf};
use stellarmeter_policy::{ExecutionMode, Permissions};

pub const USAGE: &str =
    "Stellarmeter [--desktop] [--click-through] [--allow-web] [--allow-launch] [--allow-script] [--allow-write] [--allow-clipboard] [--allow-media] [--allow-plugins] [skin.ini ...]
Stellarmeter --manage [folder]\nStellarmeter --check [--allow-plugins] [skin.ini | folder]";

#[derive(Clone, Copy, Default)]
pub struct Flags {
    pub desktop: bool,
    pub through: bool,
    pub permissions: Permissions,
}

pub enum Command {
    Help,
    Check(PathBuf, Permissions),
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
                Some("--allow-web") => flags.permissions.allow_web = true,
                Some("--allow-launch") => flags.permissions.allow_launch = true,
                Some("--allow-script") => flags.permissions.allow_script = true,
                Some("--allow-write") => flags.permissions.allow_write = true,
                Some("--allow-clipboard") => flags.permissions.allow_clipboard = true,
                Some("--allow-media") => flags.permissions.allow_media = true,
                Some("--allow-plugins") => flags.permissions.allow_plugins = true,
                Some("--check") => check = true,
                Some("--manage") => manage = true,
                Some(value) if value.starts_with("--") => bail!("unexpected argument {arg:?}"),
                _ => inputs.push(PathBuf::from(arg)),
            }
        }
        flags.permissions = flags.permissions.for_mode(if check {
            ExecutionMode::Check
        } else {
            ExecutionMode::Live
        });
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
            return Ok(Self::Check(inputs.remove(0), flags.permissions));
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
        assert!(!flags.permissions.allow_clipboard);
        assert!(!flags.permissions.allow_media && !flags.permissions.allow_plugins);
        assert!(
            !flags.permissions.allow_web
                && !flags.permissions.allow_launch
                && !flags.permissions.allow_script
                && !flags.permissions.allow_write
        );
        Ok(())
    }

    #[test]
    fn check_keeps_native_opt_in_but_discards_live_permissions() -> Result<()> {
        let args = [
            "--allow-script",
            "--allow-plugins",
            "--allow-media",
            "--allow-launch",
            "--check",
            "example.ini",
        ];
        let Command::Check(_, permissions) = Command::parse(args.map(OsString::from))? else {
            bail!("expected check");
        };
        assert_eq!(
            permissions,
            Permissions {
                allow_plugins: true,
                ..Permissions::default()
            }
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
        assert!(flags.permissions.allow_clipboard);
        assert!(
            flags.desktop
                && flags.permissions.allow_web
                && flags.permissions.allow_script
                && flags.permissions.allow_write
        );
        assert!(!flags.through && !flags.permissions.allow_launch);
        assert!(Command::parse(["--manage", "--check"].map(OsString::from)).is_err());
        assert!(Command::parse(["--manage", "one", "two"].map(OsString::from)).is_err());
        Ok(())
    }
}
