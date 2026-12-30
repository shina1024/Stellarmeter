use super::*;
use crate::{bang::HostAction, ini::Ini};

#[test]
fn startup_writes_are_applied_before_the_requested_refresh() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Generated.ini");
    std::fs::write(
        &path,
        "[Rainmeter]\n[Variables]\nReady=0\n[Init]\nMeasure=Calc\nFormula=#Ready#\nIfCondition=Init=0\nIfTrueAction=[!WriteKeyValue Variables Ready 1][!Refresh]\n[Label]\nMeter=String\nText=#Ready#",
    )?;
    let mut skin = Skin::load(&path)?;
    let effects = skin.tick(morning())?;
    assert!(effects.refresh);
    crate::persist::save(
        &skin.ini,
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                crate::runtime::Effect::Write(change) => change,
                _ => panic!("expected write"),
            })
            .collect(),
    );
    let mut reloaded = Skin::load(&path)?;
    assert!(!reloaded.tick(morning())?.refresh);
    assert_eq!(layer(&reloaded, "label").text, "1");
    Ok(())
}

#[test]
fn dismisses_textedit_before_window_unfocus_and_uses_live_state_on_close() -> Result<()> {
    let ini = Ini::parse(
        br#"[Rainmeter]
AccurateText=1
OnFocusAction=[!SetVariable Active 1]
OnUnfocusAction=[!SetVariable Active 0][!SetVariable Last "[#Dismissed]"]
OnCloseAction=[!SetVariable Closed "[#Last]"][!SetVariable Last "From close" Other]
[Entry]
Meter=TextEdit
InitialText=hello
W=100
H=20
OnDismissAction=[!SetVariable Dismissed "[$Input]"]"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert!(skin.ini.variable("closed").is_none());
    skin.window_event(WindowEvent::Focus, morning())?;
    assert_eq!(skin.ini.variable("active"), Some("1"));
    skin.execute("[!TextEdit:Focus Entry]", "rainmeter", morning())?;
    skin.window_event(WindowEvent::Unfocus, morning())?;
    assert_eq!(skin.focused, None);
    assert_eq!(skin.ini.variable("active"), Some("0"));
    assert_eq!(skin.ini.variable("last"), Some("hello"));
    assert!(skin.execute("[!Refresh]", "rainmeter", morning())?.refresh);
    assert!(skin.ini.variable("closed").is_none());
    let effects = skin.window_event(WindowEvent::Close, morning())?;
    assert_eq!(skin.ini.variable("closed"), Some("hello"));
    assert!(
        matches!(effects.commands.as_slice(), [Effect::Host(HostAction::Send(Target::Name(name),_))] if name=="Other")
    );
    Ok(())
}

#[test]
fn startup_defers_audio_and_preserves_interleaved_effects() -> Result<()> {
    let mut skin = Skin::from_ini(Ini::parse(br#"[Rainmeter]
OnRefreshAction=[!SetClip first][!Audio:SetVolume Speaker +0][!Move 4 9][!SetClip last][PlayStop][!CommandMeasure Speaker "ChangeVolume 0"]
[Speaker]
Measure=Audio
[Label]
Meter=String
Text=test"#)?, Path::new("."))?;
    let effects = skin.tick(morning())?;
    use crate::measure::{AudioAction, MediaCommand};
    assert!(matches!(effects.commands.as_slice(), [
        Effect::Clipboard(first),
        Effect::Media(MediaCommand::Audio(_, AudioAction::SetVolume { relative: true, value: 0, .. })),
        Effect::Window(crate::bang::WindowAction::Move(4, 9)),
        Effect::Clipboard(last),
        Effect::Sound(crate::desktop::sound::Command::Stop),
        Effect::Media(MediaCommand::Measure(_, action))
    ] if first == "first" && last == "last" && action == "ChangeVolume 0"));
    Ok(())
}

#[test]
fn quit_targets_application_and_deactivate_targets_only_the_current_skin() -> Result<()> {
    let mut skin = example()?;
    let quit = skin.execute("[!Quit]", "panel", morning())?;
    assert!(matches!(
        quit.commands.as_slice(),
        [Effect::Host(HostAction::Quit)]
    ));
    let deactivate = skin.execute("[!DeactivateConfig]", "panel", morning())?;
    assert!(deactivate.close && deactivate.commands.is_empty());
    Ok(())
}
#[test]
fn system_events_run_even_when_periodic_updates_are_disabled() -> Result<()> {
    let ini = Ini::parse(
        br#"[Rainmeter]
Update=-1
OnWakeAction=[!SetVariable State awake]
OnDisplayMetricsChangeAction=[!SetVariable State "[$DisplayCount]"]
[Title]
Meter=String
Text=Status"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert!(skin.schedule.interval.is_none());
    assert!(skin.ini.variable("state").is_none());
    skin.window_event(WindowEvent::Wake, morning())?;
    assert_eq!(skin.ini.variable("state"), Some("awake"));
    let displays = crate::displays::Displays::load()?;
    skin.ini.update_displays(&displays, Default::default());
    skin.window_event(WindowEvent::DisplayChanged, morning())?;
    assert_eq!(
        skin.ini.variable("state"),
        Some(displays.count().to_string().as_str())
    );
    Ok(())
}
