use super::*;
use crate::mouse_actions::MouseActionState;

fn mouse_action_skin() -> Result<Skin> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
Group=Widgets
LeftMouseUpAction=[!SetVariable Last skin]
[One]
Meter=String
Group=Buttons
Text=One
LeftMouseUpAction=[!SetVariable Last one]
MouseOverAction=[!SetVariable Last over]
[Two]
Meter=String
Group=Buttons
Text=Two
LeftMouseUpAction=[!SetVariable Last two]
[Other]
Meter=String
Text=Other
LeftMouseUpAction=[!SetVariable Last other]
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    Ok(skin)
}

#[test]
fn mouse_action_bangs_update_meter_groups_all_and_rainmeter() -> Result<()> {
    let mut skin = mouse_action_skin()?;
    let one = layer(&skin, "one");
    let two = layer(&skin, "two");
    let other = layer(&skin, "other");
    assert_eq!(
        one.mouse_actions
            .action(&one.section.options, "leftmouseupaction"),
        Some("[!SetVariable Last one]")
    );
    assert_eq!(
        skin.mouse_actions.action(&skin.config, "leftmouseupaction"),
        Some("[!SetVariable Last skin]")
    );
    assert_eq!(
        two.mouse_actions
            .action(&two.section.options, "leftmouseupaction"),
        Some("[!SetVariable Last two]")
    );
    assert_eq!(
        other
            .mouse_actions
            .action(&other.section.options, "leftmouseupaction"),
        Some("[!SetVariable Last other]")
    );

    let effects = skin.execute(
        r#"!DisableMouseAction One "LeftMouseUpAction|MouseOverAction""#,
        "Other",
        morning(),
    )?;
    assert!(effects.redraw);
    let one = layer(&skin, "one");
    assert_eq!(
        one.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Disabled)
    );
    assert_eq!(
        one.mouse_actions.state("mouseoveraction"),
        Some(MouseActionState::Disabled)
    );
    assert_eq!(
        one.mouse_actions
            .action(&one.section.options, "leftmouseupaction"),
        None
    );
    let two = layer(&skin, "two");
    assert_eq!(
        two.mouse_actions
            .action(&two.section.options, "leftmouseupaction"),
        Some("[!SetVariable Last two]")
    );

    skin.execute(r#"!ToggleMouseActionGroup "*" Buttons"#, "Other", morning())?;
    let one = layer(&skin, "one");
    let two = layer(&skin, "two");
    assert_eq!(
        one.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Enabled)
    );
    assert_eq!(
        two.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Disabled)
    );
    assert_eq!(
        layer(&skin, "other")
            .mouse_actions
            .state("leftmouseupaction"),
        Some(MouseActionState::Enabled)
    );

    skin.execute(
        r#"!EnableMouseAction "Group=Buttons" "LeftMouseUpAction""#,
        "Other",
        morning(),
    )?;
    let one = layer(&skin, "one");
    let two = layer(&skin, "two");
    assert_eq!(
        one.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Enabled)
    );
    assert_eq!(
        two.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Enabled)
    );

    skin.execute(r#"!ClearMouseAction * "*""#, "Other", morning())?;
    for name in ["one", "two", "other"] {
        let meter = layer(&skin, name);
        assert!(
            !meter
                .mouse_actions
                .has_any_action(&meter.section.options, false)
        );
        assert_eq!(
            meter.mouse_actions.state("leftmouseupaction"),
            Some(MouseActionState::Cleared)
        );
    }
    assert_eq!(
        skin.mouse_actions.action(&skin.config, "leftmouseupaction"),
        Some("[!SetVariable Last skin]")
    );

    skin.execute(
        r#"!DisableMouseAction Rainmeter "LeftMouseUpAction""#,
        "Other",
        morning(),
    )?;
    assert_eq!(
        skin.mouse_actions.action(&skin.config, "leftmouseupaction"),
        None
    );
    skin.execute(
        r#"!EnableMouseAction Rainmeter "LeftMouseUpAction""#,
        "Other",
        morning(),
    )?;
    assert_eq!(
        skin.mouse_actions.action(&skin.config, "leftmouseupaction"),
        Some("[!SetVariable Last skin]")
    );

    skin.execute(r#"!ToggleMouseAction * "*""#, "Other", morning())?;
    for name in ["one", "two", "other"] {
        let meter = layer(&skin, name);
        assert_eq!(
            meter.mouse_actions.state("leftmouseupaction"),
            Some(MouseActionState::Enabled)
        );
    }
    Ok(())
}

#[test]
fn mouse_action_state_tracks_options_added_and_removed_dynamically() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Target]
Meter=String
Text=Target
[Control]
Meter=String
Text=Control
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    let effects = skin.execute(
        r#"!DisableMouseAction Target "LeftMouseUpAction""#,
        "Control",
        morning(),
    )?;
    assert!(!effects.redraw);
    assert_eq!(
        layer(&skin, "target")
            .mouse_actions
            .state("leftmouseupaction"),
        None
    );

    skin.execute(
        r#"!SetOption Target LeftMouseUpAction "[!SetVariable Last first]""#,
        "Control",
        morning(),
    )?;
    assert_eq!(
        layer(&skin, "target")
            .mouse_actions
            .state("leftmouseupaction"),
        None
    );
    skin.execute("!UpdateMeter Target", "Control", morning())?;
    let target = layer(&skin, "target");
    assert_eq!(
        target.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Enabled)
    );
    assert_eq!(
        target
            .mouse_actions
            .action(&target.section.options, "leftmouseupaction"),
        Some("[!SetVariable Last first]")
    );

    skin.execute(
        r#"!DisableMouseAction Target "LeftMouseUpAction""#,
        "Control",
        morning(),
    )?;
    skin.execute(
        "!SetOption Target LeftMouseUpAction \"\"",
        "Control",
        morning(),
    )?;
    skin.execute("!UpdateMeter Target", "Control", morning())?;
    let target = layer(&skin, "target");
    assert_eq!(
        target.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Disabled)
    );
    assert_eq!(
        target
            .mouse_actions
            .action(&target.section.options, "leftmouseupaction"),
        None
    );

    skin.execute(
        r#"!SetOption Target LeftMouseUpAction "[!SetVariable Last second]""#,
        "Control",
        morning(),
    )?;
    skin.execute("!UpdateMeter Target", "Control", morning())?;
    let target = layer(&skin, "target");
    assert_eq!(
        target.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Disabled)
    );
    assert_eq!(
        target
            .mouse_actions
            .action(&target.section.options, "leftmouseupaction"),
        None
    );

    skin.execute(
        r#"!SetOption Rainmeter LeftMouseUpAction "[!SetVariable Last skin]""#,
        "Control",
        morning(),
    )?;
    assert_eq!(
        skin.mouse_actions.action(&skin.config, "leftmouseupaction"),
        Some("[!SetVariable Last skin]")
    );
    skin.execute(
        r#"!DisableMouseAction Rainmeter "LeftMouseUpAction""#,
        "Control",
        morning(),
    )?;
    assert_eq!(
        skin.mouse_actions.state("leftmouseupaction"),
        Some(MouseActionState::Disabled)
    );
    Ok(())
}
