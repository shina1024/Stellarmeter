mod conditions;
mod controls;
mod dragdrop;
mod files;
mod inputtext;
mod lifecycle;
mod mouse;
mod mouse_actions;
mod scripts;
mod strings;
mod svg;
mod textedit;
mod web;
use super::*;
use crate::{measure::Clock, section::Target};
use chrono::{Local, Locale, TimeZone};
use std::path::Path;

fn morning() -> Clock {
    Clock {
        now: Local
            .with_ymd_and_hms(2026, 12, 17, 6, 0, 0)
            .single()
            .unwrap(),
        locale: Locale::en_US,
    }
}

fn example() -> Result<Skin> {
    let mut skin = Skin::load(Path::new("examples/Day.ini"))?;
    skin.tick(morning())?;
    Ok(skin)
}

#[test]
fn udisk_actions_are_queued_for_the_host_permission_check() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Variables]
d1=G
[MeasureUDisk]
Measure=Plugin
Plugin=UDisk
Drive=Removable
Mode=MultiThread
[Remove]
Meter=String
Text=Eject
LeftMouseUpAction=[!CommandMeasure MeasureUDisk "Remove_#d1#:"]
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.measures.validate_plugins()?;
    assert!(skin.tick(morning())?.commands.is_empty());
    let action = skin.layers[0].section.options["leftmouseupaction"].clone();
    assert!(action.contains("Remove_G:"), "{action}");
    let effects = skin.execute(&action, "remove", morning())?;
    assert_eq!(effects.commands.len(), 1);
    assert!(matches!(&effects.commands[0], Effect::UDisk(command) if command.background));
    skin.execute(
        r#"[!CommandMeasure MeasureUDisk "Remove_Bad"][!SetVariable After yes]"#,
        "remove",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    Ok(())
}

#[test]
fn udisk_options_and_child_commands_match_rainmeter() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[MeasureUDisk]
Measure=Plugin
Plugin=UDisk
Drive=All
Mode=MultiThread_Silent
[Child]
Measure=Plugin
Plugin=UDisk
DriveMeasure=MeasureUDisk
Drive=1
[InvalidChild]
Measure=Plugin
Plugin=UDisk
DriveMeasure=Missing
[BadOptions]
Measure=Plugin
Plugin=UDisk
Drive=Bogus
Mode=Bogus
[Meter]
Meter=String
Text=UDisk
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.measures.validate_plugins()?;
    skin.tick(morning())?;
    skin.measures.values.get_mut("measureudisk").unwrap().text = Some("CD".into());
    let effects = skin.execute(
        r#"[!CommandMeasure MeasureUDisk "Unknown_Z:"][!CommandMeasure MeasureUDisk "Open_1:"][!CommandMeasure MeasureUDisk "Remove"][!CommandMeasure MeasureUDisk "Remove_"][!CommandMeasure InvalidChild "Remove_Bad"][!CommandMeasure Child "Remove_Bad"][!CommandMeasure Child "Open"][!CommandMeasure Child "Remove"]"#,
        "meter",
        morning(),
    )?;
    assert_eq!(effects.commands.len(), 2);
    assert!(matches!(&effects.commands[0], Effect::UDisk(command) if !command.background));
    assert!(matches!(&effects.commands[1], Effect::UDisk(command) if command.background));

    let messages = crate::debug::test_log_messages();
    for expected in [
        "QuickBang.dll: Unknown Option for Measure",
        "QuickBang.dll: Unknown Option for Drive",
        "UDisk.dll: Invalid DriveMeasure",
        "UDisk.dll: Unknown Bang",
        "UDisk.dll: Unknown Option for Bang",
        "UDisk.dll: Not available for child measure",
    ] {
        assert!(
            messages.iter().any(|message| message == expected),
            "missing log: {expected}"
        );
    }
    Ok(())
}

#[test]
fn frosted_glass_commands_and_dynamic_options_follow_the_skin() -> Result<()> {
    use crate::measure::Blur;
    let ini = crate::ini::Ini::parse(
        br#"
[Variables]
Mode=Acrylic
[Glass]
Measure=Plugin
Plugin=FrostedGlass.dll
Type=#Mode#
Border=Left | Bottom
DynamicVariables=1
[Panel]
Meter=String
Text=Glass
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.measures.validate_plugins()?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["glass"].value, 0.);
    assert_eq!(skin.measures.window_blur(), Blur::Acrylic(0x120));
    for (command, expected) in [
        ("DisableBlur", Blur::Off),
        ("EnableBlur", Blur::Behind(0)),
        ("ToggleBlur", Blur::Off),
    ] {
        skin.execute(
            &format!("!CommandMeasure Glass {command}"),
            "panel",
            morning(),
        )?;
        assert_eq!(skin.measures.window_blur(), expected);
    }
    skin.execute(
        "[!SetVariable Mode Blur][!UpdateMeasure Glass]",
        "panel",
        morning(),
    )?;
    assert_eq!(skin.measures.window_blur(), Blur::Behind(0x120));
    skin.execute(
        "[!SetOption Glass BlurEnabled 0][!UpdateMeasure Glass]",
        "panel",
        morning(),
    )?;
    assert_eq!(skin.measures.window_blur(), Blur::Off);
    Ok(())
}

#[test]
fn stopwatch_pauses_resumes_and_resets_without_counting_paused_time() -> Result<()> {
    let mut skin = Skin::load(Path::new("examples/Stopwatch.ini"))?;
    let at = |seconds| Clock {
        now: morning().now + chrono::Duration::seconds(seconds),
        ..morning()
    };
    let click = |skin: &mut Skin, name: &str, seconds| -> Result<()> {
        let command = layer(skin, name).section.options["buttoncommand"].clone();
        skin.execute(&command, name, at(seconds))?;
        Ok(())
    };
    skin.tick(at(0))?;
    assert_eq!(skin.measures.values["elapsed"].value, 0.);
    click(&mut skin, "toggle", 3)?;
    skin.tick(at(68))?;
    assert_eq!(skin.measures.values["minutes"].value, 1.);
    assert_eq!(skin.measures.values["seconds"].value, 5.);
    click(&mut skin, "toggle", 70)?;
    skin.tick(at(90))?;
    assert_eq!(skin.measures.values["elapsed"].value, 67.);
    click(&mut skin, "toggle", 95)?;
    skin.tick(at(106))?;
    assert_eq!(skin.measures.values["elapsed"].value, 78.);
    click(&mut skin, "reset", 107)?;
    skin.tick(at(109))?;
    assert_eq!(skin.measures.values["elapsed"].value, 0.);
    Ok(())
}

fn layer<'a>(skin: &'a Skin, name: &str) -> &'a crate::layer::Layer {
    skin.layers.iter().find(|l| l.section.name == name).unwrap()
}

#[test]
fn click_sequence_updates_measure_meter_and_visibility_together() -> Result<()> {
    let mut skin = example()?;
    assert_eq!(layer(&skin, "percent").text, "25.0%");
    for (expected, hidden) in [(0.75, true), (0.25, false)] {
        let action = layer(&skin, "progress").section.options["leftmouseupaction"].clone();
        assert!(skin.execute(&action, "progress", morning())?.redraw);
        assert_eq!(layer(&skin, "progress").fraction, expected);
        assert_eq!(layer(&skin, "caption").hidden, hidden);
        assert_eq!(layer(&skin, "remaining").hidden, !hidden);
    }
    Ok(())
}

#[test]
fn set_variable_formats_formulas_and_preserves_invalid_parenthesized_values() -> Result<()> {
    let mut skin = example()?;
    for (name, value) in [
        ("third", "(1/3)"),
        ("whole", "(2/1)"),
        ("eighth", "(1/8)"),
        ("literal", "(not-a-formula)"),
    ] {
        skin.execute(
            &format!("!SetVariable {name} {value}"),
            "progress",
            morning(),
        )?;
    }
    assert_eq!(skin.ini.variable("third"), Some("0.33333"));
    assert_eq!(skin.ini.variable("whole"), Some("2"));
    assert_eq!(skin.ini.variable("eighth"), Some("0.125"));
    assert_eq!(skin.ini.variable("literal"), Some("(not-a-formula)"));
    Ok(())
}

#[test]
fn measure_update_does_not_bypass_meter_update() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        "[!SetVariable Mode 1][!UpdateMeasure Amount]",
        "progress",
        morning(),
    )?;
    assert_eq!(skin.measures.values["amount"].value, 1080.);
    assert_eq!(layer(&skin, "percent").text, "25.0%");
    skin.execute("!UpdateMeter Percent", "progress", morning())?;
    assert_eq!(layer(&skin, "percent").text, "75.0%");
    assert_eq!(layer(&skin, "progress").fraction, 0.25);
    Ok(())
}

#[test]
fn audio_bang_without_a_measure_does_not_abort_later_bangs() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        "[!Audio:Mute Amount][!SetVariable After yes]",
        "amount",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    skin.execute(
        "[!Audio:ToggleMute][!SetVariable Second yes]",
        "amount",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("second"), Some("yes"));
    Ok(())
}

#[test]
fn malformed_multi_bang_text_does_not_abort_valid_actions() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        "[!SetVariable Before yes] ignored [!SetVariable After yes][!SetVariable Incomplete 1",
        "amount",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("before"), Some("yes"));
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    assert_eq!(skin.ini.variable("incomplete"), None);
    Ok(())
}

#[test]
fn invalid_bangs_log_rainmeter_messages_without_aborting_later_actions() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        "[!BoGuS][!SetVariable MissingArgs][!Skin:Quit Suite\\Clock][!SetVariable After yes]",
        "amount",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    let entries = crate::debug::test_log_entries();
    for message in [
        "Invalid bang: !BoGuS",
        "!SetVariable: Incorrect number of arguments",
        "!Quit: Bang does not apply to a skin",
    ] {
        assert!(
            entries
                .iter()
                .any(|(source, logged)| source == "amount" && logged == message),
            "missing {message}"
        );
    }
    Ok(())
}

#[test]
fn missing_command_measure_logs_not_found_and_continues() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        r#"[!CommandMeasure Missing "Nope"][!SetVariable After yes]"#,
        "amount",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    assert!(
        crate::debug::test_log_messages()
            .iter()
            .any(|message| message == "!CommandMeasure: [missing] not found")
    );
    Ok(())
}

#[test]
fn legacy_command_measure_logs_warning_and_runs() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Timer]
Measure=ActionTimer
ActionList1=Done
Done=[!SetVariable Ran yes]
[Label]
Meter=String
Text=ok
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let effects = skin.execute(r#"[!CommandMeasure "Timer Execute 1"]"#, "label", morning())?;
    assert!(matches!(
        effects.commands.as_slice(),
        [crate::runtime::Effect::Timer(
            crate::timer::Request::Execute { .. }
        )]
    ));
    assert!(
        crate::debug::test_log_messages()
            .iter()
            .any(|message| message == "!CommandMeasure: Two parameters required, only one given")
    );
    Ok(())
}

#[test]
fn changed_option_precedes_style_until_cleared() -> Result<()> {
    let mut skin = example()?;
    skin.execute(
        r#"[!SetOption Caption Text "At [Clock]"][!SetOption Caption X 24][!UpdateMeter Caption]"#,
        "caption",
        morning(),
    )?;
    assert_eq!(layer(&skin, "caption").text, "At 06:00");
    assert_eq!(layer(&skin, "caption").meter.x, 24.);
    skin.execute(
        r#"[!SetOption Caption X ""][!UpdateMeter Caption]"#,
        "caption",
        morning(),
    )?;
    assert_eq!(layer(&skin, "caption").meter.x, 18.);
    assert!(
        layer(&skin, "caption")
            .section
            .matches(&Target::Group("titles".into()))
    );
    Ok(())
}
#[test]
fn forced_measure_update_respects_paused_and_disabled_states() -> Result<()> {
    let mut skin = example()?;
    let clock = morning();
    for (state, expected) in [
        ("Pause", 360.),
        ("Unpause", 42.),
        ("Disable", 0.),
        ("Enable", 42.),
    ] {
        skin.execute(
            &format!(
                "[!{state}Measure Amount][!SetOption Amount Formula 42][!UpdateMeasure Amount]"
            ),
            "progress",
            clock,
        )?;
        assert_eq!(skin.measures.values["amount"].value, expected);
    }
    Ok(())
}

#[test]
fn disabled_measures_zero_numbers_but_keep_the_previous_string_value() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Str]
Measure=String
String=7 Hello
[Num]
Measure=Calc
Formula=7
[Text]
Meter=String
DynamicVariables=1
Text=[Str]|[Str:]|[Num]|[Num:]
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "7 Hello|7|7|7");
    skin.execute("[!DisableMeasure Str][!Update]", "text", morning())?;
    assert_eq!(layer(&skin, "text").text, "7 Hello|0|7|7");
    assert_eq!(skin.measures.values["str"].value, 0.);
    assert_eq!(skin.measures.values["str"].text.as_deref(), Some("7 Hello"));
    Ok(())
}

#[test]
fn loop_measure_resets_on_counter_option_changes_but_not_on_unrelated_updates() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Count]
Measure=Loop
StartValue=-2
EndValue=8
Increment=3
MinValue=0
MaxValue=1
[Text]
Meter=String
MeasureName=Count
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let count = &skin.measures.values["count"];
    assert_eq!((count.value, count.min, count.max), (-2., -2., 8.));
    skin.execute("[!SetOption Count Group Demo][!Update]", "text", morning())?;
    assert_eq!(skin.measures.values["count"].value, 1.);
    for reset in ["!Loop:Reset Count", "!CommandMeasure Count Reset"] {
        skin.execute(&format!("[{reset}][!UpdateMeter Text]"), "text", morning())?;
        assert_eq!(layer(&skin, "text").text, "-2");
        skin.tick(morning())?;
        assert_eq!(skin.measures.values["count"].value, -2.);
        skin.tick(morning())?;
        assert_eq!(skin.measures.values["count"].value, 1.);
    }
    skin.execute(
        r#"[!CommandMeasure Count "Nope"][!SetVariable After yes]"#,
        "text",
        morning(),
    )?;
    assert_eq!(skin.measures.values["count"].value, 1.);
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    skin.execute("[!SetOption Count Increment 4][!Update]", "text", morning())?;
    assert_eq!(skin.measures.values["count"].value, -2.);
    skin.execute(
        "[!SetOption Count InvertMeasure 1][!Update]",
        "text",
        morning(),
    )?;
    assert_eq!(skin.measures.values["count"].value, 8.);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["count"].fraction, 0.6);
    Ok(())
}

#[test]
fn loop_reset_publishes_start_without_advancing_average() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Count]
Measure=Loop
StartValue=0
EndValue=10
Increment=2
AverageSize=2
[Text]
Meter=String
MeasureName=Count
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["count"].value, 1.);
    skin.execute("[!Loop:Reset Count][!UpdateMeter Text]", "text", morning())?;
    assert_eq!(skin.measures.values["count"].value, 0.);
    assert_eq!(layer(&skin, "text").text, "0");
    Ok(())
}

#[test]
fn command_measure_group_commands_matching_measures_and_skips_unsupported_ones() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
Update=-1
[First]
Measure=Loop
StartValue=10
EndValue=20
Increment=1
Group=Timers
[Second]
Measure=Loop
StartValue=30
EndValue=40
Increment=1
Group=Timers|Other
[Outside]
Measure=Loop
StartValue=50
EndValue=60
Increment=1
[Calc]
Measure=Calc
Formula=1
Group=Timers
[Label]
Meter=String
Text=Label
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["first"].value, 11.);
    assert_eq!(skin.measures.values["second"].value, 31.);
    assert_eq!(skin.measures.values["outside"].value, 51.);

    skin.execute("!CommandMeasureGroup Timers Reset", "first", morning())?;
    assert_eq!(skin.measures.values["first"].value, 10.);
    assert_eq!(skin.measures.values["second"].value, 30.);
    assert_eq!(skin.measures.values["outside"].value, 51.);
    Ok(())
}

#[test]
fn unavailable_plugin_does_not_stop_other_measures_or_their_updates() -> Result<()> {
    let ini = crate::ini::Ini::parse(b"[Rainmeter]\n[Missing]\nMeasure=Plugin\nPlugin=StellarmeterAbsentTestPlugin.dll\n[Live]\nMeasure=Calc\nFormula=Counter\n[Label]\nMeter=String\nMeasureName=Live")?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "label").text, "1");
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "label").text, "2");
    Ok(())
}

#[test]
fn process_measure_matches_the_running_application_and_legacy_plugin_name() -> Result<()> {
    let exe = std::env::current_exe()?;
    let name = exe.file_name().unwrap().to_string_lossy().to_uppercase();
    let ini = crate::ini::Ini::parse(
        format!(
            r#"
[Rainmeter]
Update=-1
[Running]
Measure=Process
ProcessName={name}
[Missing]
Measure=Plugin
Plugin=Plugins\Process.dll
ProcessName=Stellarmeter-Nonexistent-Test-Process.exe
Substitute="-1":"absent"
[Text]
Meter=String
MeasureName=Running
MeasureName2=Missing
Text=%1 %2
"#
        )
        .as_bytes(),
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "1 absent");
    Ok(())
}

#[test]
fn window_actions_are_ordered_without_deactivating_or_hiding_meters() -> Result<()> {
    use crate::bang::{Switch, WindowAction::*};
    let mut skin = example()?;
    let effects = skin.execute(
        "[!Hide][!Move (100+17) 72][!SetTransparency 128][!ShowFade][!Draggable -1]",
        "progress",
        morning(),
    )?;
    assert!(!effects.close && !effects.refresh);
    assert!(!layer(&skin, "progress").hidden);
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Window(value) => value,
                _ => panic!("expected Window"),
            })
            .collect::<Vec<_>>(),
        [
            Visibility {
                show: Switch::Off,
                fade: false
            },
            Move(117, 72),
            Transparency(128),
            Visibility {
                show: Switch::On,
                fade: true
            },
            Draggable(Switch::Toggle),
        ]
    );
    Ok(())
}

#[test]
fn legacy_blur_bangs_are_ordered_window_effects() -> Result<()> {
    use crate::bang::{Switch, WindowAction::*};
    let mut skin = example()?;
    let effects = skin.execute(
        r#"[!ShowBlur][!AddBlur "1,0,0,200,80"][!RemoveBlur "3,10,70,80,110"][!ToggleBlur]"#,
        "progress",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Window(value) => value,
                _ => panic!("expected Window"),
            })
            .collect::<Vec<_>>(),
        [Blur(Switch::On), AddBlur, RemoveBlur, Blur(Switch::Toggle),]
    );
    Ok(())
}

#[test]
fn explicit_refresh_and_close_are_distinct_window_effects() -> Result<()> {
    let mut skin = example()?;
    let action = layer(&skin, "progress").section.options["rightmouseupaction"].clone();
    let refresh = skin.execute(&action, "progress", morning())?;
    assert!(refresh.refresh && !refresh.close);
    let close = skin.execute(
        "[!DeactivateConfig][!SetVariable Mode 1]",
        "progress",
        morning(),
    )?;
    assert!(close.close && !close.refresh);
    assert_eq!(skin.ini.section("variables")?["mode"], "0");
    Ok(())
}

#[test]
fn studio_sends_an_ordered_pair_of_actions_to_the_other_skin() -> Result<()> {
    use crate::bang::HostAction;
    let mut panel = Skin::load(Path::new("examples/Studio/Controls/Controls.ini"))?;
    let mut clock = Skin::load(Path::new("examples/Studio/Clock/Compact.ini"))?;
    let first = panel.tick(morning())?;
    assert!(
        matches!(first.commands.as_slice(), [Effect::Host(HostAction::Activate { config, file: Some(file), toggle: false })]
        if config == r"Studio\Clock" && file == "Compact.ini")
    );
    assert!(panel.tick(morning())?.commands.is_empty());
    clock.tick(morning())?;
    let command = layer(&panel, "gold").section.options["leftmouseupaction"].clone();
    let effects = panel.execute(&command, "gold", morning())?;
    assert_eq!(effects.commands.len(), 2);
    for action in effects.commands {
        let Effect::Host(HostAction::Send(Target::Name(target), command)) = action else {
            anyhow::bail!("expected a message for Studio clock");
        };
        assert_eq!(target, r"Studio\Clock");
        clock.receive(*command, morning())?;
    }
    assert_eq!(panel.ini.variable("accent"), Some("75E0C1"));
    assert_eq!(clock.ini.variable("accent"), Some("FFCB78"));
    assert_eq!(
        layer(&clock, "clock").section.options["fontcolor"],
        "FFCB78"
    );
    Ok(())
}

#[test]
fn default_update_divider_applies_to_measures_and_meters_until_overridden() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Rainmeter]
Update=(1=1) ? 32 : 64
DefaultUpdateDivider=(1=0) ? 4 : 2
[Slow]
Measure=Calc
Formula=Counter
[Fast]
Measure=Calc
Formula=Counter
UpdateDivider=(2-1)
[SlowLabel]
Meter=String
MeasureName=Slow
Text=%1
[FastLabel]
Meter=String
MeasureName=Fast
UpdateDivider=1
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    assert_eq!(
        skin.schedule.interval,
        Some(std::time::Duration::from_millis(32))
    );
    for (slow, fast) in [(1., 1.), (1., 2.), (3., 3.)] {
        skin.tick(morning())?;
        assert_eq!(skin.measures.values["slow"].value, slow);
        assert_eq!(skin.measures.values["fast"].value, fast);
        assert_eq!(layer(&skin, "slowlabel").text, slow.to_string());
        assert_eq!(layer(&skin, "fastlabel").text, fast.to_string());
    }
    Ok(())
}

#[test]
fn invisible_updates_skip_then_advance_dividers_and_visibility_actions_see_the_new_state()
-> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Rainmeter]
Update=1000 | Invisible 2000
OnVisibilityChangeAction=[!SetVariable Visibility "[$SkinVisible]"]
DefaultUpdateDivider=2
[Count]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Count
Text=%1
UpdateDivider=1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let start = std::time::Instant::now();
    assert!(skin.tick_scheduled(morning(), start)?.is_some());
    assert_eq!(skin.measures.values["count"].value, 1.);
    assert_eq!(skin.ini.variable("$skinvisible"), Some("1"));

    let change = skin.set_visibility(crate::skin::Visibility::Hidden);
    assert!(!change.action);
    assert!(!change.resume);
    assert_eq!(skin.ini.variable("$skinvisible"), Some("0"));
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(1000))?
            .is_none()
    );
    assert_eq!(skin.measures.values["count"].value, 1.);

    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(2000))?
            .is_some()
    );
    assert_eq!(skin.measures.values["count"].value, 2.);
    assert_eq!(layer(&skin, "label").text, "2");

    let change = skin.set_visibility(crate::skin::Visibility::Visible);
    assert!(change.action);
    assert!(!change.resume);
    skin.window_event(WindowEvent::VisibilityChanged, morning())?;
    assert_eq!(skin.ini.variable("visibility"), Some("1"));

    let change = skin.set_visibility(crate::skin::Visibility::Hidden);
    assert!(change.action);
    skin.window_event(WindowEvent::VisibilityChanged, morning())?;
    assert_eq!(skin.ini.variable("visibility"), Some("0"));
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(2500))?
            .is_none()
    );

    let change = skin.set_visibility(crate::skin::Visibility::Visible);
    assert!(change.action);
    assert!(change.resume);
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(2501))?
            .is_some()
    );
    assert_eq!(skin.measures.values["count"].value, 3.);
    assert_eq!(layer(&skin, "label").text, "3");
    skin.window_event(WindowEvent::VisibilityChanged, morning())?;
    assert_eq!(skin.ini.variable("visibility"), Some("1"));
    Ok(())
}

#[test]
fn skipped_invisible_updates_clamp_measure_divider_counters() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Rainmeter]
Update=1000 | Invisible 2000
DefaultUpdateDivider=3
[Count]
Measure=Loop
StartValue=0
EndValue=100
Increment=1
[Label]
Meter=String
MeasureName=Count
Text=%1
UpdateDivider=1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let start = std::time::Instant::now();
    assert!(skin.tick_scheduled(morning(), start)?.is_some());
    assert_eq!(skin.measures.values["count"].value, 0.);
    skin.set_visibility(crate::skin::Visibility::Hidden);
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(100))?
            .is_none()
    );
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(200))?
            .is_none()
    );
    assert!(
        skin.tick_scheduled(morning(), start + std::time::Duration::from_millis(2000))?
            .is_some()
    );
    assert_eq!(skin.measures.values["count"].value, 1.);
    Ok(())
}

#[test]
fn paused_and_disabled_measures_keep_their_update_divider_phase() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Rainmeter]
Update=-1
[Paused]
Measure=Loop
StartValue=0
EndValue=100
Increment=1
UpdateDivider=3
[Disabled]
Measure=Loop
StartValue=0
EndValue=100
Increment=1
UpdateDivider=3
[Label]
Meter=String
Text=Ready
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 0.);
    assert_eq!(skin.measures.values["disabled"].value, 0.);

    skin.execute(
        "[!PauseMeasure Paused][!DisableMeasure Disabled]",
        "label",
        morning(),
    )?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 0.);
    assert_eq!(skin.measures.values["disabled"].value, 0.);

    skin.execute(
        "[!UnpauseMeasure Paused][!EnableMeasure Disabled]",
        "label",
        morning(),
    )?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 0.);
    assert_eq!(skin.measures.values["disabled"].value, 0.);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 0.);
    assert_eq!(skin.measures.values["disabled"].value, 0.);
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 1.);
    assert_eq!(skin.measures.values["disabled"].value, 1.);

    skin.execute(
        "[!PauseMeasure Paused][!UpdateMeasure Paused]",
        "label",
        morning(),
    )?;
    assert_eq!(skin.measures.values["paused"].value, 1.);
    skin.execute("[!UnpauseMeasure Paused]", "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["paused"].value, 2.);
    Ok(())
}

#[test]
fn set_option_on_rainmeter_only_updates_dynamic_context_entries() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"[Rainmeter]
Update=1000
ContextTitle=Old
ContextAction=[!Refresh]
[Label]
Meter=String
Text=Ready
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.execute(
        "[!SetOption Rainmeter Update -1][!SetOption Rainmeter ContextTitle New]",
        "label",
        morning(),
    )?;
    assert_eq!(
        skin.schedule.interval,
        Some(std::time::Duration::from_millis(1000))
    );
    let entries = skin.context_entries()?;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].title, "New");
    assert_eq!(entries[0].action, "[!Refresh]");
    Ok(())
}

#[test]
fn media_key_measure_and_send_key_bang_emit_key_effects() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
[Media]
Measure=MediaKey
[Legacy]
Measure=Plugin
Plugin=MediaKey.dll
[Display]
Meter=String
Text=Media
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let effects = skin.execute(
        "[!CommandMeasure Media NextTrack][!SendKey VolumeUp]",
        "media",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Key(value) => value,
                _ => panic!("expected Key"),
            })
            .collect::<Vec<_>>(),
        [
            crate::desktop::keys::Key::MediaNextTrack,
            crate::desktop::keys::Key::VolumeUp,
        ]
    );
    let effects = skin.execute("[!CommandMeasure Legacy playpause]", "legacy", morning())?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Key(value) => value,
                _ => panic!("expected Key"),
            })
            .collect::<Vec<_>>(),
        [crate::desktop::keys::Key::MediaPlayPause]
    );
    let effects = skin.execute(
        "[!CommandMeasure Media unknown][!SendKey VolumeUp]",
        "media",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Key(value) => value,
                _ => panic!("expected Key"),
            })
            .collect::<Vec<_>>(),
        [crate::desktop::keys::Key::VolumeUp]
    );
    Ok(())
}

#[test]
fn window_message_commands_emit_send_requests() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
[Target]
Measure=WindowMessage
WindowClass=StellarmeterMissingClass
WindowMessage=1024 0 104
[Legacy]
Measure=Plugin
Plugin=WindowMessagePlugin.dll
WindowClass=StellarmeterMissingClass
[Display]
Meter=String
Text=Window
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let effects = skin.execute(
        r#"[!CommandMeasure Target "SendMessage 1024 5 6"][!WindowMessage:Send Legacy 1024 7 8]"#,
        "target",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::WindowMessage(value) => value,
                _ => panic!("expected WindowMessage"),
            })
            .collect::<Vec<_>>(),
        [
            crate::measure::window::SendRequest {
                class: "StellarmeterMissingClass".into(),
                name: String::new(),
                message: 1024,
                wparam: 5,
                lparam: 6,
            },
            crate::measure::window::SendRequest {
                class: "StellarmeterMissingClass".into(),
                name: String::new(),
                message: 1024,
                wparam: 7,
                lparam: 8,
            },
        ]
    );
    let effects = skin.execute(
        r#"!CommandMeasure Target "SendMessage 1024 5""#,
        "target",
        morning(),
    )?;
    assert!(effects.commands.is_empty());
    let effects = skin.execute(
        r#"!CommandMeasure Target "SendMessage 1024 9 10 trailing""#,
        "target",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::WindowMessage(value) => value,
                _ => panic!("expected WindowMessage"),
            })
            .collect::<Vec<_>>(),
        [crate::measure::window::SendRequest {
            class: "StellarmeterMissingClass".into(),
            name: String::new(),
            message: 1024,
            wparam: 9,
            lparam: 10,
        }]
    );
    let effects = skin.execute(
        r#"[!WindowMessage:Send Target 1024 5][!SetVariable After yes]"#,
        "target",
        morning(),
    )?;
    assert!(effects.commands.is_empty());
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    Ok(())
}

#[test]
fn recycle_manager_commands_emit_recycle_effects_without_touching_the_bin() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
[Bin]
Measure=RecycleManager
[Legacy]
Measure=Plugin
Plugin=RecycleManager.dll
[Display]
Meter=String
Text=Bin
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let effects = skin.execute(
        r#"[!CommandMeasure Bin "EmptyBin"][!RecycleManager:EmptyBinSilent Bin][!RecycleManager:OpenBin Bin]"#,
        "bin",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Recycle(value) => value,
                _ => panic!("expected Recycle"),
            })
            .collect::<Vec<_>>(),
        [
            crate::recycle::RecycleCommand::Empty,
            crate::recycle::RecycleCommand::EmptySilent,
            crate::recycle::RecycleCommand::Open,
        ]
    );
    let effects = skin.execute(
        r#"[!CommandMeasure Legacy "EmptyBinSilent"]"#,
        "legacy",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Recycle(value) => value,
                _ => panic!("expected Recycle"),
            })
            .collect::<Vec<_>>(),
        [crate::recycle::RecycleCommand::EmptySilent]
    );
    let effects = skin.execute(
        r#"[!CommandMeasure Bin "Nope"][!SetVariable After yes]"#,
        "bin",
        morning(),
    )?;
    assert!(effects.commands.is_empty());
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    skin.execute(
        r#"[!CommandMeasure Missing "Nope"][!SetVariable MissingAfter yes]"#,
        "bin",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("missingafter"), Some("yes"));
    Ok(())
}

#[test]
fn play_commands_emit_ordered_sound_effects() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sound.ini");
    std::fs::write(
        &path,
        b"[Rainmeter]\nUpdate=-1\n[Display]\nMeter=String\nText=Sound\n",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.tick(morning())?;
    let effects = skin.execute(
        r#"[Play "click.wav"][PlayLoop "sub\loop.wav"][PlayStop][Play ""][Play "C:\Sounds\abs.wav"]"#,
        "display",
        morning(),
    )?;
    assert_eq!(
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                Effect::Sound(value) => value,
                _ => panic!("expected Sound"),
            })
            .collect::<Vec<_>>(),
        [
            crate::desktop::sound::Command::Play {
                file: dir.path().join("click.wav"),
                looped: false,
            },
            crate::desktop::sound::Command::Play {
                file: dir.path().join(r"sub\loop.wav"),
                looped: true,
            },
            crate::desktop::sound::Command::Stop,
            crate::desktop::sound::Command::Play {
                file: std::path::PathBuf::from(r"C:\Sounds\abs.wav"),
                looped: false,
            },
        ]
    );
    Ok(())
}

#[test]
fn run_command_commands_start_jobs_and_report_values() -> Result<()> {
    let ini = crate::ini::Ini::parse(
        br#"
[Rainmeter]
[Runner]
Measure=RunCommand
Program=cmd.exe /U /C
Parameter=echo hello
[Display]
Meter=String
MeasureName=Runner
Text=[Runner]
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.measures.permissions.allow_launch = true;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["runner"].value, -1.);
    let effects = skin.execute("!RunCommand:Run Runner", "runner", morning())?;
    assert_eq!(skin.measures.values["runner"].value, 0.);
    assert!(effects.redraw);
    assert_eq!(skin.measures.runs().len(), 1);
    skin.execute("!CommandMeasure Runner \"Run\"", "runner", morning())?;
    assert_eq!(skin.measures.values["runner"].value, 101.);
    skin.execute("!CommandMeasure Runner \" Run\"", "runner", morning())?;
    assert_eq!(skin.measures.values["runner"].value, 100.);
    skin.measures.stop_runs();
    assert!(skin.measures.runs().is_empty());
    skin.execute("!CommandMeasure Runner \"Close\"", "runner", morning())?;
    assert_eq!(skin.measures.values["runner"].value, 102.);

    let effects = skin.execute("!RunCommand:Run", "runner", morning())?;
    assert_eq!(skin.measures.values["runner"].value, 0.);
    assert!(effects.redraw);
    skin.measures.stop_runs();
    let messages = crate::debug::test_log_messages();
    assert!(
        messages
            .iter()
            .any(|message| { message == "Error 100: Unknown command:  Run" })
    );
    assert!(
        messages
            .iter()
            .any(|message| message == "Error 101: Program still running: cmd.exe /U /C")
    );
    assert!(
        messages
            .iter()
            .any(|message| message == "Error 102: Program not running: cmd.exe /U /C")
    );
    Ok(())
}
