use super::*;
use crate::{
    bang::{Bang, HostAction},
    ini::Ini,
    measure::Readings,
    section::Target,
};

fn parse(raw: &str) -> Result<Bang> {
    Bang::parse(raw, "panel", &Readings::default(), &Ini::default())
}

#[test]
fn target_first_and_target_last_match_the_same_skin() -> Result<()> {
    for command in [
        r#"!Move (200 + 15) -6 "Suite\Small Clock""#,
        r#"!Skin:Move "Suite\Small Clock" (200 + 15) -6"#,
    ] {
        let Bang::Host(HostAction::Send(Target::Name(name), action)) = parse(command)? else {
            bail!("missing destination")
        };
        assert_eq!(name, r"Suite\Small Clock");
        assert!(matches!(*action, Bang::Window(WindowAction::Move(215, -6))));
    }
    assert!(matches!(
        parse(r#"!Skin:Toggle "Suite\Small Clock""#)?,
        Bang::Host(HostAction::Activate { toggle: true, .. })
    ));
    assert!(matches!(
        parse("!Toggle")?,
        Bang::Window(WindowAction::Visibility {
            show: Switch::Toggle,
            fade: false
        })
    ));
    Ok(())
}

#[test]
fn group_switches_do_not_affect_meter_visibility_commands() -> Result<()> {
    for (command, expected) in [
        (
            "!ShowGroup Desk",
            WindowAction::Visibility {
                show: Switch::On,
                fade: false,
            },
        ),
        (
            "!HideGroup Desk",
            WindowAction::Visibility {
                show: Switch::Off,
                fade: false,
            },
        ),
        (
            "!ToggleGroup Desk",
            WindowAction::Visibility {
                show: Switch::Toggle,
                fade: false,
            },
        ),
        (
            "!ShowFadeGroup Desk",
            WindowAction::Visibility {
                show: Switch::On,
                fade: true,
            },
        ),
        (
            "!HideFadeGroup Desk",
            WindowAction::Visibility {
                show: Switch::Off,
                fade: true,
            },
        ),
        (
            "!ToggleFadeGroup Desk",
            WindowAction::Visibility {
                show: Switch::Toggle,
                fade: true,
            },
        ),
        (
            "!ClickThroughGroup -1 Desk",
            WindowAction::ClickThrough(Switch::Toggle),
        ),
        (
            "!DraggableGroup 0 Desk",
            WindowAction::Draggable(Switch::Off),
        ),
        (
            "!SnapEdgesGroup -1 Desk",
            WindowAction::SnapEdges(Switch::Toggle),
        ),
        (
            "!AutoSelectScreenGroup 1 Desk",
            WindowAction::AutoSelectScreen(Switch::On),
        ),
        (
            "!SetTransparencyGroup (255 / 2) Desk",
            WindowAction::Transparency(127),
        ),
        ("!ZPosGroup -2 Desk", WindowAction::ZPos(-2)),
        (
            "!FadeDurationGroup 0 Desk",
            WindowAction::FadeDuration(Duration::ZERO),
        ),
        (
            "!KeepOnScreenGroup 1 Desk",
            WindowAction::KeepOnScreen(Switch::On),
        ),
    ] {
        let Bang::Host(HostAction::Send(Target::Group(group), action)) = parse(command)? else {
            bail!("missing group")
        };
        assert_eq!(group, "Desk");
        assert!(matches!(*action, Bang::Window(action) if action == expected));
    }
    for command in [
        "!ChangeZPosGroup 1 Desk",
        "!ShowBlurGroup Desk",
        "!HideBlurGroup Desk",
        "!ToggleBlurGroup Desk",
        r#"!AddBlurGroup "1,0,0,200,80" Desk"#,
        r#"!RemoveBlurGroup "3,10,70,80,110" Desk"#,
        "!SetZoomFactorGroup 1.25 Desk",
        "!MoveGroup 10 20 Desk",
        "!SetAnchorGroup 10 20 Desk",
        "!SetWindowPositionGroup 10 20 Desk",
        "!MoveMeterGroup 10 20 Desk",
        "!SendKeyGroup MediaPlayPause Desk",
        "!ResetStatsGroup Desk",
        "!DelayGroup 100 Desk",
        "!Loop:ResetGroup Desk",
    ] {
        assert!(parse(command).is_err(), "{command}");
    }
    assert!(matches!(
        parse("!HideMeterGroup Desk")?,
        Bang::Visibility(Target::Group(_), Switch::On)
    ));
    assert!(matches!(
        parse("!Show *")?,
        Bang::Host(HostAction::Send(Target::All, _))
    ));
    Ok(())
}

#[test]
fn legacy_blur_bangs_accept_regions_and_optional_configs() -> Result<()> {
    for (command, expected) in [
        ("!ShowBlur", WindowAction::Blur(Switch::On)),
        ("!HideBlur", WindowAction::Blur(Switch::Off)),
        ("!ToggleBlur", WindowAction::Blur(Switch::Toggle)),
        (r#"!AddBlur "1,0,0,200,80""#, WindowAction::AddBlur),
        (
            r#"!RemoveBlur "2,10,130,190,170,15""#,
            WindowAction::RemoveBlur,
        ),
        ("!RainmeterShowBlur", WindowAction::Blur(Switch::On)),
    ] {
        assert!(
            matches!(parse(command)?, Bang::Window(action) if action == expected),
            "{command}"
        );
    }
    for command in [
        r#"!AddBlur "1,0,0,200,80" "Suite\Clock""#,
        r#"!Skin:AddBlur "Suite\Clock" "1,0,0,200,80""#,
    ] {
        let Bang::Host(HostAction::Send(Target::Name(name), action)) = parse(command)? else {
            bail!("missing blur target")
        };
        assert_eq!(name, r"Suite\Clock");
        assert!(matches!(*action, Bang::Window(WindowAction::AddBlur)));
    }
    assert!(matches!(
        parse("!ShowBlur target extra")?,
        Bang::Host(HostAction::Send(Target::Name(name), action))
            if name == "target" && matches!(*action, Bang::Window(WindowAction::Blur(Switch::On)))
    ));
    for command in ["!AddBlur", "!RemoveBlur"] {
        assert!(parse(command).is_err(), "{command}");
    }
    Ok(())
}

#[test]
fn zoom_bang_accepts_default_clamps_and_targets() -> Result<()> {
    for (command, expected) in [
        ("!SetZoomFactor 0.1", WindowAction::Zoom(Some(10))),
        ("!SetZoomFactor 1.25", WindowAction::Zoom(Some(125))),
        ("!SetZoomFactor 5", WindowAction::Zoom(Some(500))),
        ("!SetZoomFactor 0", WindowAction::Zoom(Some(10))),
        ("!SetZoomFactor 6", WindowAction::Zoom(Some(500))),
        ("!SetZoomFactor Default", WindowAction::Zoom(None)),
        ("!RainmeterSetZoomFactor 1.5", WindowAction::Zoom(Some(150))),
    ] {
        assert!(
            matches!(parse(command)?, Bang::Window(action) if action == expected),
            "{command}"
        );
    }
    for command in [
        r#"!SetZoomFactor 1.25 "Suite\Clock""#,
        r#"!SetZoomFactor 1.25 "Suite\Clock" ignored"#,
        r#"!Skin:SetZoomFactor "Suite\Clock" 1.25"#,
    ] {
        let Bang::Host(HostAction::Send(Target::Name(name), action)) = parse(command)? else {
            bail!("missing zoom target")
        };
        assert_eq!(name, r"Suite\Clock");
        assert!(matches!(
            *action,
            Bang::Window(WindowAction::Zoom(Some(125)))
        ));
    }
    for command in [
        r#"!SetZoomFactor Default *"#,
        r#"!Skin:SetZoomFactor "Group=Clocks" 1.5"#,
    ] {
        assert!(matches!(
            parse(command)?,
            Bang::Host(HostAction::Send(_, _))
        ));
    }
    assert!(parse("!SetZoomFactor").is_err());
    Ok(())
}

#[test]
fn positions_allow_optional_anchor_and_a_separate_destination() -> Result<()> {
    let destination = Coordinates::position("50%", "50%")?;
    let anchor = Coordinates::anchor("40%R", "20B")?;
    for (command, expected) in [
        (
            r#"!SetWindowPosition 50% 50% "Suite\Clock""#,
            WindowAction::Position(destination, None),
        ),
        (
            r#"!SetWindowPosition 50% 50% 40%R 20B "Suite\Clock""#,
            WindowAction::Position(destination, Some(anchor)),
        ),
        (
            r#"!SetAnchor 40%R 20B "Suite\Clock""#,
            WindowAction::Anchor(anchor),
        ),
    ] {
        let Bang::Host(HostAction::Send(Target::Name(name), action)) = parse(command)? else {
            bail!("missing position target")
        };
        assert_eq!(name, r"Suite\Clock");
        assert!(matches!(*action, Bang::Window(action) if action == expected));
    }
    for command in [
        "!SetAnchor 10 20@1",
        "!SetWindowPosition 0B 10",
        "!SetWindowPosition 20 50@33",
    ] {
        let parsed = parse(command);
        assert!(
            matches!(parsed, Ok(Bang::Window(_))),
            "{command}: {:?}",
            parsed.err()
        );
    }
    assert!(parse("!SetAnchor 10").is_err());
    assert!(parse(r#"!Skin:SetWindowPosition "Suite\Clock" 50% 50% 40%R 20B"#).is_err());
    Ok(())
}

#[test]
fn invalid_operands_do_not_set_window_state() {
    for command in [
        "!ShowGroup",
        "!SetTransparency 256",
        "!ClickThrough 2",
        "!FadeDuration -1",
        "!Move 42",
        "!ZPos -3",
        "!KeepOnScreen 0.5",
        "!SnapEdges 2",
        "!AutoSelectScreen",
        "!Move 99999999999 2",
    ] {
        assert!(parse(command).is_err(), "{command}");
    }
}
