use super::*;
use std::time::Instant;

#[test]
fn mouse_measure_commands_control_drag_events_and_double_click_fallback() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Pointer]
Measure=Mouse
RequireDragging=1
RelativeToSkin=0
Delay=0
MouseMoveAction=[!SetVariable Last move]
LeftMouseDownAction=[!SetVariable Last down]
LeftMouseDoubleClickAction=
LeftMouseDragAction=[!SetVariable Last drag]
LeftMouseUpAction=[!SetVariable Last up][!CommandMeasure Pointer Stop]
[Label]
Meter=String
Text=Mouse
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert!(skin.measures.has_mouse_measure());
    assert!(skin.measures.has_mouse_drag_action());
    assert!(!skin.measures.has_mouse_action(&["leftmouseupaction"]));
    assert!(skin.measures.mouse_events("leftmousedownaction").is_empty());

    skin.execute(r#"!CommandMeasure Pointer "Start""#, "label", morning())?;
    assert!(skin.measures.has_mouse_action(&["leftmouseupaction"]));
    let down = skin.measures.mouse_events("leftmousedownaction");
    assert_eq!(down.len(), 1);
    assert!(!down[0].relative_to_skin);
    skin.execute(&down[0].action, &down[0].name, morning())?;
    assert_eq!(skin.ini.variable("last"), Some("down"));

    let moved = skin.measures.mouse_move_events(&["left"], Instant::now());
    assert_eq!(
        moved
            .iter()
            .map(|event| event.action.as_str())
            .collect::<Vec<_>>(),
        ["[!SetVariable Last move]", "[!SetVariable Last drag]"]
    );

    let double = skin.measures.mouse_events("leftmousedoubleclickaction");
    assert_eq!(double.len(), 1);
    assert_eq!(double[0].action, "[!SetVariable Last down]");

    let up = skin.measures.mouse_events("leftmouseupaction");
    assert_eq!(up.len(), 1);
    skin.execute(&up[0].action, &up[0].name, morning())?;
    assert_eq!(skin.ini.variable("last"), Some("up"));
    assert!(skin.measures.mouse_events("leftmouseupaction").is_empty());
    skin.execute(r#"!CommandMeasure Pointer "unknown""#, "label", morning())?;
    Ok(())
}

#[test]
fn mouse_capture_bangs_emit_commands_and_require_active_measure() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Pointer]
Measure=Plugin
Plugin=Plugins\Mouse.dll
Group=Pointers
RequireDragging=1
RelativeToSkin=0
CaptureOverlayColor=0,0,0,64
CaptureOverlayCursorName=CROSS
LeftMouseUpAction=[!SetVariable Captured "$MouseX$,$MouseY$"]
[Label]
Meter=String
Text=Mouse
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    let effects = skin.execute("!Mouse:StartCapture Pointer", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Start {
            name,
            overlay,
            cursor,
            relative_to_skin,
        })] if name == "pointer" && *overlay == 64 && cursor == "CROSS" && !relative_to_skin
    ));
    let effects = skin.execute(
        r#"!CommandMeasure Pointer "StartCapture""#,
        "label",
        morning(),
    )?;
    assert!(effects.commands.is_empty());
    let event = skin
        .measures
        .mouse_capture_event("pointer", "left")
        .expect("expected capture event");
    assert_eq!(
        event.action,
        r#"[!SetVariable Captured "$MouseX$,$MouseY$"]"#
    );
    let effects = skin.execute("!Mouse:StopCapture Pointer", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Stop { name })] if name == "pointer"
    ));
    let effects = skin.execute("!Mouse:StartCapture Group=Pointers", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Start { name, .. })] if name == "pointer"
    ));
    let effects = skin.execute("!Mouse:StopCapture Group=Pointers", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Stop { name })] if name == "pointer"
    ));

    let effects = skin.execute("!PauseMeasure Pointer", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Stop { name })] if name == "pointer"
    ));
    let effects = skin.execute("!Mouse:StartCapture Pointer", "label", morning())?;
    assert!(effects.commands.is_empty());
    let effects = skin.execute(
        "[!DisableMeasure Pointer][!EnableMeasure Pointer]",
        "label",
        morning(),
    )?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(crate::measure::MouseCaptureCommand::Stop { name })] if name == "pointer"
    ));
    let effects = skin.execute("!Mouse:StopCapture Pointer", "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::MouseCapture(
            crate::measure::MouseCaptureCommand::Stop { .. }
        )]
    ));
    Ok(())
}
