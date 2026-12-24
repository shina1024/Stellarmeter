use super::{Bang, Target};
use anyhow::{Result, ensure};

#[derive(Clone)]
pub enum HostAction {
    Activate {
        config: String,
        file: Option<String>,
        toggle: bool,
    },
    Send(Target, Box<Bang>),
    RefreshApp,
    Restart,
    Quit,
}

fn config(value: &str) -> Target {
    if value == "*" {
        Target::All
    } else if let Some((key, group)) = value.split_once('=')
        && key.eq_ignore_ascii_case("Group")
    {
        Target::Group(group.into())
    } else {
        Target::Name(value.into())
    }
}

fn deliver(target: Target, command: Bang) -> Bang {
    Bang::Host(HostAction::Send(target, Box::new(command)))
}

fn local_arity(name: &str) -> Option<usize> {
    Some(match name.strip_suffix("group").unwrap_or(name) {
        "update" | "redraw" | "refresh" | "deactivateconfig" | "forceenablevisiblemode" => 0,
        "showmeter"
        | "hidemeter"
        | "togglemeter"
        | "enablemeasure"
        | "disablemeasure"
        | "togglemeasure"
        | "pausemeasure"
        | "unpausemeasure"
        | "togglepausemeasure"
        | "updatemeter"
        | "updatemeasure"
        | "sendkey"
        | "loop:reset"
        | "webparser:refetch"
        | "webparser:clearresults"
        | "runcommand:run"
        | "runcommand:close"
        | "runcommand:kill"
        | "recyclemanager:openbin"
        | "recyclemanager:emptybin"
        | "recyclemanager:emptybinsilent"
        | "mouse:startcapture"
        | "mouse:stopcapture"
        | "nowplaying:play"
        | "nowplaying:pause"
        | "nowplaying:toggleplay"
        | "nowplaying:playpause"
        | "nowplaying:stop"
        | "nowplaying:next"
        | "nowplaying:previous"
        | "nowplaying:openplayer"
        | "nowplaying:closeplayer"
        | "nowplaying:toggleplayer" => 1,
        "commandmeasure" | "setvariable" | "disablemouseaction" | "clearmouseaction"
        | "enablemouseaction" | "togglemouseaction" => 2,
        "setupdate" => 1,
        "nowplaying:setposition"
        | "nowplaying:setrating"
        | "nowplaying:setvolume"
        | "nowplaying:setshuffle"
        | "nowplaying:setrepeat" => 2,
        "setoption" | "movemeter" => 3,
        "windowmessage:send" => 4,
        _ => return super::window::arity(name),
    })
}

pub(super) fn parse(command: &str, args: &[&str], current: &str) -> Result<Bang> {
    if let Some(verb) = command.strip_suffix("skingroup")
        && let Some(mode) = crate::mouse_actions::MouseActionMode::from_verb(verb)
    {
        ensure!(args.len() == 2, "invalid arguments for !{command}");
        return Ok(deliver(
            Target::Group(args[1].into()),
            Bang::MouseAction(Target::Name("rainmeter".into()), args[0].into(), mode),
        ));
    }
    if let Some(verb) = command.strip_suffix("group")
        && super::window::arity(verb).is_some()
        && let Some((group, local)) = args.split_last()
    {
        ensure!(!group.is_empty(), "missing skin group");
        return Ok(deliver(
            Target::Group((*group).into()),
            Bang::local(verb, local, current)?,
        ));
    }
    match (command, args) {
        ("restart", _) => return Ok(Bang::Host(HostAction::Restart)),
        ("editskin" | "skin:edit", []) => return Ok(Bang::EditSkin),
        ("editskin" | "skin:edit", [config]) => {
            ensure!(!config.is_empty(), "invalid arguments for !{command}");
            return Ok(deliver(Target::Name((*config).into()), Bang::EditSkin));
        }
        ("editskin" | "skin:edit", [config, file, ..]) => {
            ensure!(
                !config.is_empty() && !file.is_empty(),
                "invalid arguments for !{command}"
            );
            return Ok(Bang::EditSkinFile((*config).into(), (*file).into()));
        }
        ("skinmenu" | "skincustommenu", args) if args.len() <= 1 => {
            let bang = if command == "skinmenu" {
                Bang::SkinMenu
            } else {
                Bang::SkinCustomMenu
            };
            return Ok(match args.first() {
                Some(target) if !target.is_empty() => deliver(config(target), bang),
                _ => bang,
            });
        }
        ("activateconfig" | "toggleconfig" | "skin:load" | "skin:toggle", [name] | [name, _]) => {
            ensure!(!name.is_empty(), "missing config name");
            return Ok(Bang::Host(HostAction::Activate {
                config: (*name).into(),
                file: args.get(1).filter(|f| !f.is_empty()).map(|f| (*f).into()),
                toggle: matches!(command, "toggleconfig" | "skin:toggle"),
            }));
        }
        ("skin:unload", [target]) => return Ok(deliver(config(target), Bang::Close)),
        ("quit", []) => return Ok(Bang::Host(HostAction::Quit)),
        ("refreshapp", []) => return Ok(Bang::Host(HostAction::RefreshApp)),
        (
            "setvariablegroup"
            | "refreshgroup"
            | "updategroup"
            | "redrawgroup"
            | "deactivateconfiggroup",
            [local @ .., group],
        ) => {
            let name = command.trim_end_matches("group");
            return Ok(deliver(
                Target::Group((*group).into()),
                Bang::local(name, local, current)?,
            ));
        }
        _ => {}
    }

    if let Some(name) = command.strip_prefix("skin:")
        && let Some((target, local)) = args.split_first()
        && local_arity(name).is_some()
    {
        return Ok(deliver(config(target), Bang::local(name, local, current)?));
    }

    let arity = if command == "setwindowposition" && args.len() >= 4 {
        Some(4)
    } else {
        local_arity(command)
    };
    if let Some(arity) = arity
        && args.len() == arity + 1
    {
        let bang = Bang::local(command, &args[..arity], current)?;
        if !args[arity].is_empty() {
            return Ok(deliver(config(args[arity]), bang));
        }
        return Ok(bang);
    }
    Bang::local(command, args, current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, measure::Readings};
    use anyhow::bail;

    fn action(command: &str) -> Result<HostAction> {
        let bang = Bang::parse(command, "test", &Readings::default(), &Ini::default())?;
        let Bang::Host(action) = bang else {
            bail!("expected a host action")
        };
        Ok(action)
    }

    #[test]
    fn aliases_preserve_spaces_and_optional_variants() -> Result<()> {
        for name in ["!ActivateConfig", "!RainmeterActivateConfig", "!Skin:Load"] {
            let HostAction::Activate {
                config,
                file,
                toggle,
            } = action(&format!(r#"{name} "Suite\A B" "A 1.ini""#))?
            else {
                bail!("expected activation")
            };
            assert_eq!(config, r"Suite\A B");
            assert_eq!(file.as_deref(), Some("A 1.ini"));
            assert!(!toggle);
        }
        assert!(matches!(
            action("!Skin:Toggle Clock")?,
            HostAction::Activate {
                file: None,
                toggle: true,
                ..
            }
        ));
        assert!(action("!ActivateConfig C A.ini extra").is_err());
        assert!(matches!(action("!Restart")?, HostAction::Restart));
        assert!(matches!(
            action("!RainmeterRestart ignored")?,
            HostAction::Restart
        ));
        Ok(())
    }

    #[test]
    fn targeting_preserves_arguments_and_section_groups() -> Result<()> {
        for command in [
            r#"!SetOptionGroup Labels Text "x ] [!Refresh" Suite\Clock"#,
            r#"!Skin:SetOptionGroup Suite\Clock Labels Text "x ] [!Refresh""#,
        ] {
            let HostAction::Send(Target::Name(config), bang) = action(command)? else {
                bail!("expected send")
            };
            assert_eq!(config, r"Suite\Clock");
            let Bang::Option(Target::Group(group), key, value) = *bang else {
                bail!("expected option")
            };
            assert_eq!(
                (group.as_str(), key.as_str(), value.as_str()),
                ("Labels", "text", "x ] [!Refresh")
            );
        }
        assert!(matches!(
            action("!Refresh *")?,
            HostAction::Send(Target::All, _)
        ));
        assert!(matches!(
            action("!SetVariableGroup X 2 Time")?,
            HostAction::Send(Target::Group(_), _)
        ));
        assert!(matches!(
            action("!Skin:Unload Group=Time")?,
            HostAction::Send(Target::Group(_), _)
        ));
        Ok(())
    }
}
