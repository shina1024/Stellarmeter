use super::*;
use crate::ini::Ini;

#[test]
fn dragdrop_events_expand_tokens_and_update_the_measure_value() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first.txt");
    let second = temp.path().join("second.log");
    std::fs::write(&first, b"first")?;
    std::fs::write(&second, b"second")?;
    let paths = vec![first, second];
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Drop]
Measure=Plugin
Plugin=Plugins\Drag&Drop.dll
Parent=Ignored
Action=Path
Bounds=10,20,100,50
ProcessAllFiles=1
OnEnterAction=[!SetVariable Stage "enter:$Name$:$FileNr$:$MouseX$:$MouseY$"]
OnOverAction=[!SetVariable Stage "over:$Name$:$FileNr$:$File$"]
OnLeaveAction=[!SetVariable Stage "leave:$Name$:$MouseX$:$MouseY$"]
OnDropAction=[!SetVariable Stage "drop:$Name$:$FileNr$:$Directory$:$Type$"]
OnChangeAction=[!SetVariable Changed "[Drop]"]
[Label]
Meter=String
MeasureName=Drop
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert!(skin.measures.has_dragdrop_measure());

    skin.dragdrop_move(&paths, [50., 30.], [150, 80], true, morning())?;
    assert_eq!(skin.ini.variable("stage"), Some("enter:second:2:150:80"));

    skin.dragdrop_move(&paths, [50., 30.], [150, 80], false, morning())?;
    let over = format!("over:second:2:{}", paths[1].display());
    assert_eq!(skin.ini.variable("stage"), Some(over.as_str()));

    skin.dragdrop_move(&paths, [5., 5.], [105, 55], false, morning())?;
    assert_eq!(
        skin.ini.variable("stage"),
        Some("leave:second:-2147483648:-2147483648")
    );

    skin.dragdrop_move(&paths, [50., 30.], [150, 80], false, morning())?;
    assert_eq!(skin.ini.variable("stage"), Some(over.as_str()));

    skin.dragdrop_leave(&paths, morning())?;
    assert_eq!(
        skin.ini.variable("stage"),
        Some("leave:second:-2147483648:-2147483648")
    );
    skin.dragdrop_leave(&paths, morning())?;
    assert_eq!(
        skin.ini.variable("stage"),
        Some("leave:second:-2147483648:-2147483648")
    );

    let effects = skin.dragdrop_drop(&paths, [50., 30.], [150, 80], morning())?;
    assert!(effects.redraw);
    let expected = format!("drop:second:2:{}:log", temp.path().to_string_lossy());
    assert_eq!(skin.ini.variable("stage"), Some(expected.as_str()));
    assert_eq!(
        skin.measures.values["drop"].text.as_deref(),
        Some(paths[1].to_string_lossy().as_ref())
    );
    assert_eq!(layer(&skin, "label").text, paths[1].to_string_lossy());

    skin.tick(morning())?;
    assert_eq!(
        skin.ini.variable("changed"),
        Some(paths[1].to_string_lossy().as_ref())
    );

    skin.execute("[!SetOption Drop Bounds 0,0,10,10]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(
        skin.measures.values["drop"].text.as_deref(),
        Some(paths[1].to_string_lossy().as_ref())
    );
    Ok(())
}

#[test]
fn dragdrop_leaves_with_real_coordinates_when_another_target_is_covered() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("one.txt");
    std::fs::write(&file, b"x")?;
    let paths = vec![file];
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[First]
Measure=DragDrop
Action=Path
Bounds=10,10,40,40
OnLeaveAction=[!SetVariable Left "leave:$Name$:$MouseX$:$MouseY$"]
[Second]
Measure=DragDrop
Action=Path
Bounds=60,10,40,40
OnOverAction=[!SetVariable Over "over:$Name$:$MouseX$:$MouseY$"]
OnLeaveAction=[!SetVariable SecondLeft "leave2:$Name$:$MouseX$:$MouseY$"]
[Label]
Meter=String
Text=Test
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    skin.dragdrop_move(&paths, [20., 20.], [120, 120], true, morning())?;
    skin.dragdrop_move(&paths, [20., 20.], [120, 120], false, morning())?;
    skin.dragdrop_move(&paths, [70., 20.], [170, 120], false, morning())?;
    assert_eq!(skin.ini.variable("left"), Some("leave:one:170:120"));
    assert_eq!(skin.ini.variable("over"), Some("over:one:170:120"));

    skin.dragdrop_move(&paths, [300., 300.], [400, 400], false, morning())?;
    assert_eq!(skin.ini.variable("left"), Some("leave:one:170:120"));
    assert_eq!(
        skin.ini.variable("secondleft"),
        Some("leave2:one:-2147483648:-2147483648")
    );
    Ok(())
}

#[test]
fn dragdrop_none_action_has_no_effect_and_does_not_drop() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let file = temp.path().join("note.txt");
    std::fs::write(&file, b"x")?;
    let paths = vec![file.clone()];
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Drop]
Measure=DragDrop
Action=None
OnDropAction=[!SetVariable Dropped "$Name$"]
[Label]
Meter=String
MeasureName=Drop
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    skin.dragdrop_move(&paths, [1., 1.], [10, 10], true, morning())?;
    assert_eq!(skin.dragdrop_effect([1., 1.])?, 0);
    skin.dragdrop_drop(&paths, [1., 1.], [10, 10], morning())?;
    assert_eq!(skin.ini.variable("dropped"), None);
    assert_eq!(skin.measures.values["drop"].text.as_deref(), Some(""));
    Ok(())
}

#[test]
fn dragdrop_effect_matches_actions_and_merges_in_rainmeter_priority_order() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Link]
Measure=DragDrop
Action=Path
Bounds=0,0,100,100
[Copy]
Measure=DragDrop
Action=Copy
Path=Destination
Bounds=50,0,100,100
[Move]
Measure=DragDrop
Action=Move
Path=Destination
Bounds=100,0,100,100
[None]
Measure=DragDrop
Action=None
Bounds=200,0,50,50
[Label]
Meter=String
Text=Test
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    assert_eq!(skin.dragdrop_effect([10., 10.])?, 4);
    assert_eq!(skin.dragdrop_effect([60., 10.])?, 1);
    assert_eq!(skin.dragdrop_effect([110., 10.])?, 2);
    assert_eq!(skin.dragdrop_effect([210., 10.])?, 0);
    Ok(())
}

#[test]
fn dragdrop_uses_meter_bounds_and_ignores_disabled_but_not_paused_measures() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = temp.path().join("first.txt");
    let second = temp.path().join("second.txt");
    std::fs::write(&first, b"first")?;
    std::fs::write(&second, b"second")?;
    let paths = vec![first, second];
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Paused]
Measure=DragDrop
Paused=1
Action=Path
Bounds=Target
OnEnterAction=[!SetVariable Entered "$Name$"]
OnDropAction=[!SetVariable PausedDrop "$Name$:$FileNr$"]
[Disabled]
Measure=DragDrop
Disabled=1
Action=Path
OnEnterAction=[!SetVariable DisabledEntered "$Name$"]
OnDropAction=[!SetVariable DisabledDrop "$Name$:$FileNr$"]
[Target]
Meter=String
X=100
Y=100
W=80
H=40
Text=Target
[Label]
Meter=String
MeasureName=Paused
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    skin.dragdrop_move(&paths, [110., 110.], [210, 160], true, morning())?;
    assert_eq!(skin.ini.variable("entered"), Some("first"));
    assert_eq!(skin.ini.variable("disabledentered"), None);

    skin.dragdrop_drop(&paths, [110., 110.], [210, 160], morning())?;
    assert_eq!(skin.ini.variable("pauseddrop"), Some("first:1"));
    assert_eq!(skin.ini.variable("disableddrop"), None);
    assert_eq!(
        skin.measures.values["paused"].text.as_deref(),
        Some(paths[0].to_string_lossy().as_ref())
    );
    assert_eq!(skin.measures.values["disabled"].text, None);

    skin.execute("[!SetVariable PausedDrop reset]", "label", morning())?;
    skin.dragdrop_drop(&paths, [90., 110.], [190, 160], morning())?;
    assert_eq!(skin.ini.variable("pauseddrop"), Some("reset"));
    Ok(())
}

#[test]
fn dragdrop_copy_requires_write_permission_and_resolves_relative_paths() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let skin_dir = temp.path().join("skin");
    std::fs::create_dir(&skin_dir)?;
    let source = temp.path().join("source.txt");
    std::fs::write(&source, b"payload")?;
    let ini_path = skin_dir.join("Test.ini");
    std::fs::write(
        &ini_path,
        br#"
[Rainmeter]
Update=-1
[Drop]
Measure=DragDrop
Action=Copy
Path=Destination
OnDroppedAction=[!SetVariable Dropped "$Name$"]
[Label]
Meter=String
MeasureName=Drop
Text=%1
W=100
H=20
"#,
    )?;
    let mut skin = Skin::load(&ini_path)?;
    skin.tick(morning())?;
    let paths = vec![source.clone()];

    skin.dragdrop_drop(&paths, [1., 1.], [2, 2], morning())?;
    assert!(!skin_dir.join("Destination/source.txt").exists());
    assert_eq!(skin.ini.variable("dropped"), None);
    assert_eq!(skin.measures.values["drop"].text.as_deref(), Some(""));

    skin.measures.permissions.allow_write = true;
    skin.dragdrop_drop(&paths, [1., 1.], [2, 2], morning())?;
    let copied = skin_dir.join("Destination/source.txt");
    assert_eq!(std::fs::read(&copied)?, b"payload");
    assert_eq!(skin.ini.variable("dropped"), Some("source"));
    assert_eq!(
        skin.measures.values["drop"].text.as_deref(),
        Some(source.to_string_lossy().as_ref())
    );

    skin.execute("[!SetOption Drop Path Moved]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(
        skin.measures.values["drop"].text.as_deref(),
        Some(source.to_string_lossy().as_ref())
    );
    skin.dragdrop_drop(&paths, [1., 1.], [2, 2], morning())?;
    assert_eq!(
        std::fs::read(skin_dir.join("Moved/source.txt"))?,
        b"payload"
    );
    Ok(())
}
