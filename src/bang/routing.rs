use super::{Bang, Target};
use anyhow::Result;

#[derive(Clone)]
pub enum HostAction {
    Activate {
        config: String,
        file: Option<String>,
        toggle: bool,
    },
    Send(Target, Box<Bang>),
    LoadLayout(String),
    Manage {
        tab: Option<String>,
        config: Option<String>,
        file: Option<String>,
    },
    About(Option<String>),
    Debug {
        tab: Option<String>,
        config: Option<String>,
    },
    TrayMenu,
    Noop,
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

fn section_bang(name: &str) -> bool {
    matches!(
        name,
        "loop:reset" | "webparser:refetch" | "webparser:clearresults"
    ) || [
        "audio:",
        "nowplaying:",
        "mouse:",
        "textedit:",
        "recyclemanager:",
        "actiontimer:",
        "runcommand:",
        "windowmessage:",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

fn skin_targetable(name: &str) -> bool {
    !matches!(
        name,
        "activateconfig"
            | "deactivateconfig"
            | "toggleconfig"
            | "deactivateconfiggroup"
            | "writekeyvalue"
            | "loadlayout"
            | "setclip"
            | "sendkey"
            | "setwallpaper"
            | "about"
            | "debug"
            | "manage"
            | "skinmenu"
            | "traymenu"
            | "resetstats"
            | "log"
            | "refreshapp"
            | "quit"
            | "restart"
            | "editskin"
            | "lsboxhook"
            | "setwindowposition"
            | "skin:load"
            | "skin:unload"
            | "skin:toggle"
            | "skin:edit"
            | "refreshgroup"
            | "updategroup"
            | "redrawgroup"
            | "setvariablegroup"
            | "showgroup"
            | "hidegroup"
            | "togglegroup"
            | "showfadegroup"
            | "hidefadegroup"
            | "togglefadegroup"
            | "zposgroup"
            | "clickthroughgroup"
            | "draggablegroup"
            | "snapedgesgroup"
            | "fadedurationgroup"
            | "keeponscreengroup"
            | "autoselectscreengroup"
            | "settransparencygroup"
            | "disablemouseactionskingroup"
            | "clearmouseactionskingroup"
            | "enablemouseactionskingroup"
            | "togglemouseactionskingroup"
    )
}

fn local_arity(name: &str) -> Option<usize> {
    Some(match name.strip_suffix("group").unwrap_or(name) {
        "update" | "redraw" | "refresh" | "deactivateconfig" | "forceenablevisiblemode" => 0,
        "showmeter" | "hidemeter" | "togglemeter" | "enablemeasure" | "disablemeasure"
        | "togglemeasure" | "pausemeasure" | "unpausemeasure" | "togglepausemeasure"
        | "updatemeter" | "updatemeasure" | "sendkey" | "pluginbang" => 1,
        "commandmeasure" | "setvariable" | "disablemouseaction" | "clearmouseaction"
        | "enablemouseaction" | "togglemouseaction" => 2,
        "setupdate" => 1,
        "setoption" | "movemeter" => 3,
        _ => return super::window::arity(name),
    })
}

fn window_group_verb(verb: &str) -> bool {
    matches!(
        verb,
        "show"
            | "hide"
            | "toggle"
            | "showfade"
            | "hidefade"
            | "togglefade"
            | "zpos"
            | "clickthrough"
            | "draggable"
            | "snapedges"
            | "fadeduration"
            | "keeponscreen"
            | "autoselectscreen"
            | "settransparency"
    )
}

pub(super) fn parse(command: &str, original: &str, args: &[&str], current: &str) -> Result<Bang> {
    if let Some(verb) = command.strip_suffix("skingroup")
        && let Some(mode) = crate::mouse_actions::MouseActionMode::from_verb(verb)
    {
        if args.len() < 2 {
            return Err(super::incorrect_arguments(command));
        }
        return Ok(deliver(
            Target::Group(args[1].into()),
            Bang::MouseAction(Target::Name("rainmeter".into()), args[0].into(), mode),
        ));
    }
    if let Some(verb) = command.strip_suffix("group")
        && window_group_verb(verb)
    {
        let arity = super::window::arity(verb).unwrap_or(0);
        if args.len() <= arity {
            return Err(super::incorrect_arguments(command));
        }
        return Ok(deliver(
            Target::Group(args[arity].into()),
            Bang::local(verb, original, &args[..arity], current)?,
        ));
    }
    match (command, args) {
        ("restart", _) => return Ok(Bang::Host(HostAction::Restart)),
        ("manage", args) => {
            if args.len() > 3 {
                return Err(anyhow::anyhow!("!Manage: Invalid parameters"));
            }
            let value = |index: usize| {
                args.get(index)
                    .filter(|value| !value.is_empty())
                    .map(|value| (*value).into())
            };
            return Ok(Bang::Host(HostAction::Manage {
                tab: value(0),
                config: value(1),
                file: value(2),
            }));
        }
        ("about", args) => {
            return Ok(Bang::Host(HostAction::About(
                args.first()
                    .filter(|value| !value.is_empty())
                    .map(|value| (*value).into()),
            )));
        }
        ("debug", args) => {
            return match args {
                [] => Ok(Bang::Host(HostAction::Debug {
                    tab: None,
                    config: None,
                })),
                [tab] => Ok(Bang::Host(HostAction::Debug {
                    tab: (!tab.is_empty()).then(|| (*tab).into()),
                    config: None,
                })),
                [tab, config] if tab.eq_ignore_ascii_case("skin") => {
                    if config.is_empty() {
                        return Err(anyhow::anyhow!("!Debug: Invalid parameters"));
                    }
                    Ok(Bang::Host(HostAction::Debug {
                        tab: Some("Skin".into()),
                        config: Some((*config).into()),
                    }))
                }
                _ => Err(anyhow::anyhow!("!Debug: Invalid parameters")),
            };
        }
        ("traymenu", _) => return Ok(Bang::Host(HostAction::TrayMenu)),
        ("lsboxhook", _) => return Ok(Bang::Host(HostAction::Noop)),
        ("editskin" | "skin:edit", []) => return Ok(Bang::EditSkin),
        ("editskin" | "skin:edit", [config]) => {
            if config.is_empty() {
                let name = super::canonical_bang_name(command).unwrap_or(command);
                return Err(anyhow::anyhow!("!{name}: Invalid parameters"));
            }
            return Ok(deliver(Target::Name((*config).into()), Bang::EditSkin));
        }
        ("editskin" | "skin:edit", [config, file, ..]) => {
            if config.is_empty() || file.is_empty() {
                let name = super::canonical_bang_name(command).unwrap_or(command);
                return Err(anyhow::anyhow!("!{name}: Invalid parameters"));
            }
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
            if name.is_empty() {
                let name = super::canonical_bang_name(command).unwrap_or(command);
                return Err(anyhow::anyhow!("!{name}: Invalid parameters"));
            }
            return Ok(Bang::Host(HostAction::Activate {
                config: (*name).into(),
                file: args.get(1).filter(|f| !f.is_empty()).map(|f| (*f).into()),
                toggle: matches!(command, "toggleconfig" | "skin:toggle"),
            }));
        }
        ("loadlayout", [name]) => {
            if name.is_empty() {
                return Err(anyhow::anyhow!("!LoadLayout: Invalid parameters"));
            }
            return Ok(Bang::Host(HostAction::LoadLayout((*name).into())));
        }
        ("skin:unload", []) => return Ok(Bang::Close),
        ("skin:unload", [target, ..]) => return Ok(deliver(config(target), Bang::Close)),
        ("quit", []) => return Ok(Bang::Host(HostAction::Quit)),
        ("refreshapp", []) => return Ok(Bang::Host(HostAction::RefreshApp)),
        ("deactivateconfiggroup", []) => {
            return Err(anyhow::anyhow!(
                "!DeactivateConfigGroup: Invalid parameters"
            ));
        }
        ("deactivateconfiggroup", [group, ..]) => {
            return Ok(deliver(Target::Group((*group).into()), Bang::Close));
        }
        ("refreshgroup" | "updategroup" | "redrawgroup", []) => {
            return Err(super::incorrect_arguments(command));
        }
        ("refreshgroup" | "updategroup" | "redrawgroup", [group, ..]) => {
            let name = command.trim_end_matches("group");
            return Ok(deliver(
                Target::Group((*group).into()),
                Bang::local(name, original, &[], current)?,
            ));
        }
        ("setvariablegroup", [key, value, group, ..]) => {
            return Ok(deliver(
                Target::Group((*group).into()),
                Bang::Variable((*key).to_ascii_lowercase(), (*value).into()),
            ));
        }
        ("setvariablegroup", _) => return Err(super::incorrect_arguments(command)),
        _ => {}
    }

    if let Some(name) = command.strip_prefix("skin:") {
        let Some((target, local)) = args.split_first() else {
            return Err(super::incorrect_arguments_named(original));
        };
        let inner_original = original.get(5..).unwrap_or(original);
        if super::canonical_bang_name(name).is_none() {
            return Err(super::invalid_bang(inner_original));
        }
        if !skin_targetable(name) {
            return Err(super::bang_not_applicable(name));
        }
        return Ok(deliver(
            config(target),
            Bang::local(name, inner_original, local, current)?,
        ));
    }

    if section_bang(command) {
        return Bang::local(command, original, args, current);
    }

    let arity = if command == "sendkey" {
        None
    } else if command == "setwindowposition" && args.len() >= 4 {
        Some(4)
    } else {
        local_arity(command)
    };
    if let Some(arity) = arity
        && args.len() > arity
    {
        let standard = !command.contains(':')
            && !matches!(
                command,
                "setwindowposition" | "deactivateconfig" | "sendkey"
            );
        if !standard && args.len() != arity + 1 {
            return Bang::local(command, original, args, current);
        }
        let bang = Bang::local(command, original, &args[..arity], current)?;
        if !args[arity].is_empty() {
            return Ok(deliver(config(args[arity]), bang));
        }
        if standard {
            return Ok(deliver(Target::All, bang));
        }
        return Ok(bang);
    }
    Bang::local(command, original, args, current)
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
        let HostAction::LoadLayout(name) = action(r#"!LoadLayout "Dark Mode""#)? else {
            bail!("expected layout")
        };
        assert_eq!(name, "Dark Mode");
        let HostAction::LoadLayout(name) = action("!RainmeterLoadLayout Default")? else {
            bail!("expected layout")
        };
        assert_eq!(name, "Default");
        assert!(action("!LoadLayout").is_err());
        Ok(())
    }

    #[test]
    fn application_bangs_match_rainmeter_arguments_and_aliases() -> Result<()> {
        assert!(matches!(
            action("!Manage")?,
            HostAction::Manage {
                tab: None,
                config: None,
                file: None
            }
        ));
        assert!(matches!(
            action("!Manage Layouts")?,
            HostAction::Manage {
                tab: Some(tab),
                config: None,
                file: None
            } if tab == "Layouts"
        ));
        let HostAction::Manage { tab, config, file } =
            action(r#"!Manage Skins "illustro\Clock" "Clock.ini""#)?
        else {
            bail!("expected manage")
        };
        assert_eq!(tab.as_deref(), Some("Skins"));
        assert_eq!(config.as_deref(), Some(r"illustro\Clock"));
        assert_eq!(file.as_deref(), Some("Clock.ini"));
        assert!(action("!Manage Skins A B C").is_err());

        assert!(matches!(action("!About")?, HostAction::About(None)));
        assert!(matches!(
            action("!About Version")?,
            HostAction::About(Some(version)) if version == "Version"
        ));
        assert!(matches!(
            action("!About Measures")?,
            HostAction::About(Some(tab)) if tab == "Measures"
        ));
        assert!(matches!(
            action("!About Version ignored")?,
            HostAction::About(Some(version)) if version == "Version"
        ));

        assert!(matches!(
            action("!Debug")?,
            HostAction::Debug {
                tab: None,
                config: None
            }
        ));
        assert!(matches!(
            action("!Debug Display")?,
            HostAction::Debug {
                tab: Some(tab),
                config: None
            } if tab == "Display"
        ));
        assert!(matches!(
            action(r#"!Debug Skin "illustro\Clock""#)?,
            HostAction::Debug {
                tab: Some(tab),
                config: Some(config)
            } if tab == "Skin" && config == r"illustro\Clock"
        ));
        assert!(action("!Debug Display Clock").is_err());
        assert!(action("!Debug Skin").is_ok());

        assert!(matches!(action("!TrayMenu")?, HostAction::TrayMenu));
        assert!(matches!(action("!LsBoxHook")?, HostAction::Noop));
        assert!(matches!(
            action("!RainmeterManage Settings")?,
            HostAction::Manage {
                tab: Some(tab),
                ..
            } if tab == "Settings"
        ));
        assert!(matches!(
            action("!RainmeterTrayMenu")?,
            HostAction::TrayMenu
        ));
        assert!(matches!(action("!RainmeterLsBoxHook")?, HostAction::Noop));
        Ok(())
    }

    #[test]
    fn standard_bangs_take_the_first_extra_argument_as_the_skin() -> Result<()> {
        for raw in [
            r#"!Refresh "Suite\Clock" "Blue.ini""#,
            r#"!Hide "Suite\Clock" extra"#,
        ] {
            let HostAction::Send(Target::Name(name), _) = action(raw)? else {
                bail!("expected a targeted command");
            };
            assert_eq!(name, r"Suite\Clock");
        }
        let HostAction::Send(Target::Name(name), bang) =
            action(r#"!SetVariable Key Value "Suite\Other" ignored"#)?
        else {
            bail!("expected a targeted assignment");
        };
        assert_eq!(name, r"Suite\Other");
        assert!(
            matches!(*bang, Bang::Variable(ref key, ref value) if key.eq_ignore_ascii_case("key") && value == "Value")
        );
        assert!(matches!(
            action(r#"!Refresh """#)?,
            HostAction::Send(Target::All, _)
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
