use super::*;
use std::time::{Duration, Instant};

#[test]
fn clipboard_history_is_opt_in_and_survives_dynamic_updates_and_refresh() -> Result<()> {
    let load = || {
        let ini = crate::ini::Ini::parse(
            br#"
[First]
Measure=Plugin
Plugin=PluginClipboard
DynamicVariables=1
[Second]
Measure=Plugin
Plugin=PluginClipboard.dll
DynamicVariables=1
[Label]
Meter=String
MeasureName=First
MeasureName2=Second
Text=%1/%2
"#,
        )?;
        Skin::from_ini(ini, Path::new("."))
    };
    let mut skin = load()?;
    skin.measures
        .sample_clipboard(false, || panic!("clipboard read without permission"));
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "label").text, "/");
    for text in ["old", "one", "two", "two"] {
        skin.measures.sample_clipboard(true, || Some(text.into()));
        skin.tick(morning())?;
    }
    assert_eq!(layer(&skin, "label").text, "two/one");
    let effects = skin.execute("!CommandMeasure Second Set", "label", morning())?;
    assert!(matches!(effects.commands.as_slice(), [Effect::Clipboard(text)] if text == "one"));
    skin.execute("!CommandMeasure First Delete", "label", morning())?;
    let mut refreshed = load()?;
    refreshed.measures.restore_clipboard(&skin.measures);
    refreshed
        .measures
        .sample_clipboard(true, || Some("two".into()));
    refreshed.tick(morning())?;
    assert_eq!(layer(&refreshed, "label").text, "one/");
    Ok(())
}

#[test]
fn set_update_changes_only_the_visible_interval() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=1000 | Invisible 2000
[Count]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Count
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;

    let effects = skin.execute("!SetUpdate 250", "label", morning())?;
    assert!(effects.restart_timer);
    assert_eq!(skin.schedule.interval, Some(Duration::from_millis(250)));
    assert_eq!(
        skin.schedule.invisible_update,
        Some(Duration::from_millis(2000))
    );

    let effects = skin.execute("!SetUpdate 0", "label", morning())?;
    assert!(effects.restart_timer);
    assert_eq!(skin.schedule.interval, Some(Duration::from_millis(16)));
    assert_eq!(
        skin.schedule.invisible_update,
        Some(Duration::from_millis(2000))
    );

    let effects = skin.execute("!SetUpdate -1", "label", morning())?;
    assert!(effects.restart_timer);
    assert_eq!(skin.schedule.interval, None);
    assert_eq!(
        skin.schedule.invisible_update,
        Some(Duration::from_millis(2000))
    );
    Ok(())
}

#[test]
fn force_visible_mode_resumes_updates_and_ignores_later_occlusion() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=1000 | Invisible 0
OnVisibilityChangeAction=[!SetVariable Visibility "[$SkinVisible]"]
[Count]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Count
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let start = Instant::now();
    assert!(skin.tick_scheduled(morning(), start)?.is_some());
    assert_eq!(skin.measures.values["count"].value, 1.);

    let change = skin.set_visibility(crate::skin::Visibility::Visible);
    assert!(!change.action);
    let change = skin.set_visibility(crate::skin::Visibility::Hidden);
    assert!(change.action);
    assert_eq!(skin.ini.variable("$skinvisible"), Some("0"));
    assert!(
        skin.tick_scheduled(morning(), start + Duration::from_millis(1000))?
            .is_none()
    );

    let effects = skin.execute("!ForceEnableVisibleMode", "label", morning())?;
    let [Effect::Visibility(change)] = effects.commands.as_slice() else {
        anyhow::bail!("missing visibility change")
    };
    assert!(change.action && change.resume && change.shown);
    assert!(skin.schedule.force_visible);
    assert_eq!(skin.schedule.visibility, crate::skin::Visibility::Visible);
    assert_eq!(skin.ini.variable("$skinvisible"), Some("1"));
    skin.window_event(WindowEvent::VisibilityChanged, morning())?;
    assert_eq!(skin.ini.variable("visibility"), Some("1"));

    let change = skin.set_visibility(crate::skin::Visibility::Hidden);
    assert!(!change.action && !change.resume && !change.shown);
    assert_eq!(skin.schedule.visibility, crate::skin::Visibility::Visible);
    assert!(
        skin.tick_scheduled(morning(), start + Duration::from_millis(1000))?
            .is_some()
    );
    assert_eq!(skin.measures.values["count"].value, 2.);

    let effects = skin.execute("!ForceEnableVisibleMode", "label", morning())?;
    assert!(effects.commands.is_empty());
    Ok(())
}

#[test]
fn set_clip_emits_expanded_clipboard_text() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br##"
[Variables]
Greeting=hello
[Rainmeter]
Update=-1
[Label]
Meter=String
Text=Label
LeftMouseUpAction=[!SetClip "#Greeting# world"]
"##,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let action = layer(&skin, "label").section.options["leftmouseupaction"].clone();
    let effects = skin.execute(&action, "label", morning())?;
    assert!(
        matches!(effects.commands.as_slice(), [Effect::Clipboard(text)] if text == "hello world")
    );
    Ok(())
}

#[test]
fn set_wallpaper_emits_resolved_wallpaper_request() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Label]
Meter=String
Text=Label
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let effects = skin.execute(
        r#"!SetWallpaper "C:\Images\wall.png" Fill"#,
        "label",
        morning(),
    )?;
    let [Effect::Wallpaper(request)] = effects.commands.as_slice() else {
        anyhow::bail!("missing wallpaper")
    };
    assert_eq!(
        request.file,
        std::path::PathBuf::from(r"C:\Images\wall.png")
    );
    assert_eq!(request.style, Some(crate::desktop::wallpaper::Style::Fill));
    Ok(())
}

#[test]
fn log_bang_is_accepted_with_default_and_explicit_levels() -> Result<()> {
    let mut skin = example()?;
    let _ = skin.execute(r#"!Log "notice""#, "caption", morning())?;
    let _ = skin.execute(r#"!Log "problem" Error"#, "caption", morning())?;
    Ok(())
}

#[test]
fn skin_menu_bangs_emit_full_and_custom_menu_effects() -> Result<()> {
    let mut skin = example()?;
    let effects = skin.execute("!SkinMenu", "caption", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::SkinMenu(crate::desktop::menu::Kind::Skin)]
    ));
    let effects = skin.execute("!SkinCustomMenu", "caption", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [Effect::SkinMenu(crate::desktop::menu::Kind::Custom)]
    ));
    Ok(())
}

#[test]
fn edit_skin_opens_current_and_resolved_config_files() -> Result<()> {
    let mut skin = example()?;
    let effects = skin.execute("!EditSkin", "caption", morning())?;
    assert_eq!(effects.commands.len(), 1);
    assert_eq!(
        std::fs::canonicalize(match &effects.commands[0] {
            Effect::Open(path) => &path[0],
            _ => panic!("expected Open"),
        })?,
        std::fs::canonicalize("examples/Day.ini")?
    );

    let dir = tempfile::tempdir()?;
    let library = dir.path().join("Skins");
    let source = library.join("Source");
    let target = library.join("Target");
    std::fs::create_dir_all(&source)?;
    std::fs::create_dir_all(&target)?;
    std::fs::write(
        source.join("Source.ini"),
        "[Rainmeter]\nUpdate=-1\n[Label]\nMeter=String\nText=Source\n",
    )?;
    std::fs::write(
        target.join("Target.ini"),
        "[Rainmeter]\nUpdate=-1\n[Label]\nMeter=String\nText=Target\n",
    )?;
    let mut skin = Skin::load(&source.join("Source.ini"))?;
    skin.tick(morning())?;
    for action in [
        r#"!EditSkin "Target" "Target.ini""#,
        r#"!Skin:Edit "Target" "target.INI""#,
    ] {
        let effects = skin.execute(action, "label", morning())?;
        assert_eq!(effects.commands.len(), 1);
        assert_eq!(
            std::fs::canonicalize(match &effects.commands[0] {
                Effect::Open(path) => &path[0],
                _ => panic!("expected Open"),
            })?,
            std::fs::canonicalize(target.join("Target.ini"))?
        );
    }
    let effects = skin.execute(
        r#"[!EditSkin "Missing" "Missing.ini"][!SetVariable After yes]"#,
        "label",
        morning(),
    )?;
    assert!(effects.commands.is_empty());
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    Ok(())
}

#[test]
fn reset_stats_bang_is_accepted() -> Result<()> {
    let mut skin = example()?;
    let _ = skin.execute("!ResetStats", "caption", morning())?;
    Ok(())
}
