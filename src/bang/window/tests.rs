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
            "!ShowFadeGroup Desk",
            WindowAction::Visibility {
                show: Switch::On,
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
            "!SetTransparencyGroup (255 / 2) Desk",
            WindowAction::Transparency(127),
        ),
        ("!ZPosGroup -2 Desk", WindowAction::ZPos(-2)),
        (
            "!FadeDurationGroup 0 Desk",
            WindowAction::FadeDuration(Duration::ZERO),
        ),
    ] {
        let Bang::Host(HostAction::Send(Target::Group(group), action)) = parse(command)? else {
            bail!("missing group")
        };
        assert_eq!(group, "Desk");
        assert!(matches!(*action, Bang::Window(action) if action == expected));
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
fn invalid_operands_do_not_set_window_state() {
    for command in [
        "!ShowGroup",
        "!SetTransparency 256",
        "!ClickThrough 2",
        "!FadeDuration -1",
        "!Move 42",
        "!ZPos -3",
        "!KeepOnScreen 0.5",
        "!Move 99999999999 2",
        "!Hide target extra",
    ] {
        assert!(parse(command).is_err(), "{command}");
    }
}
