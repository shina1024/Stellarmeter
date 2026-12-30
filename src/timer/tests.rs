use super::*;
use crate::{
    ini::Ini,
    measure::{Clock, Readings},
    skin::Skin,
};
use anyhow::{Result, bail};
use chrono::{Local, Locale};
use std::path::Path;

fn clock() -> Clock {
    Clock {
        now: Local::now(),
        locale: Locale::en_US,
    }
}

fn section() -> Result<Section> {
    let ini = Ini::parse(
        br#"[Timer]
Measure=Plugin
Plugin=ActionTimer.dll
ActionList1=Start | Wait 100 | Repeat Add, 8, 5 | Finish
Start=[!SetVariable Value 0]
Add=[!SetVariable Value 1]
Finish=[!Update]
IgnoreWarnings=1
"#,
    )?;
    Section::new(&ini, "timer", &Readings::new())
}

#[test]
fn repeats_are_lazy_and_wait_only_between_repetitions() -> Result<()> {
    let timer = section()?;
    let Request::Execute { list, steps, quiet } = command(&timer, "eXecute 1").unwrap() else {
        bail!("expected execute")
    };
    assert!(quiet);
    assert_eq!(list.index, 1);
    assert_eq!(
        steps,
        [
            Step::Run {
                key: "start".into(),
                interval: Duration::ZERO,
                count: 1
            },
            Step::Wait(Duration::from_millis(100)),
            Step::Run {
                key: "add".into(),
                interval: Duration::from_millis(8),
                count: 5
            },
            Step::Run {
                key: "finish".into(),
                interval: Duration::ZERO,
                count: 1
            },
        ]
    );
    assert!(matches!(command(&timer, "Stop 1").unwrap(), Request::Stop(target) if target == list));
    for value in ["Execute 0", "Execute 2", "Stop 2 1", "Play 0", "Execute"] {
        assert!(command(&timer, value).is_none(), "{value}");
    }
    Ok(())
}

#[test]
fn invalid_repeats_and_unknown_actions_match_rainmeter() -> Result<()> {
    let timer = section()?;
    assert_eq!(steps("Repeat Add, 5", &timer), []);
    assert_eq!(
        steps("Wait -1", &timer),
        [Step::Wait(Duration::from_millis(u64::from(u32::MAX)))]
    );
    assert_eq!(
        steps("Wait 4+4", &timer),
        [Step::Wait(Duration::from_millis(4))]
    );
    assert_eq!(steps("Wait abc", &timer), [Step::Wait(Duration::ZERO)]);
    assert_eq!(steps("Wait", &timer), []);
    assert_eq!(steps("Unknown", &timer), []);
    assert_eq!(steps("Repeat Add, 5, x", &timer), []);
    assert_eq!(
        steps("Repeat Add, 5, x | Unknown | Finish", &timer),
        [Step::Run {
            key: "finish".into(),
            interval: Duration::ZERO,
            count: 1,
        }]
    );
    assert_eq!(
        steps("Repeat Missing, 5, 2", &timer),
        [Step::Run {
            key: "missing".into(),
            interval: Duration::from_millis(5),
            count: 2,
        }]
    );
    assert_eq!(
        steps("Wait 4+4 | Unknown | Repeat Add, 5, 2", &timer),
        [
            Step::Wait(Duration::from_millis(4)),
            Step::Run {
                key: "add".into(),
                interval: Duration::from_millis(5),
                count: 2,
            },
        ]
    );
    assert_eq!(parse_ulong("4+4"), 4);
    assert_eq!(parse_ulong("abc"), 0);
    assert_eq!(parse_ulong("-1"), u32::MAX);
    assert_eq!(parse_ulong("+5"), 5);
    assert_eq!(parse_int("2abc"), 2);
    assert_eq!(parse_int("x"), 0);
    assert_eq!(parse_int("-1"), -1);
    Ok(())
}

#[test]
fn action_timer_commands_are_case_insensitive_and_lenient() -> Result<()> {
    let timer = section()?;
    assert!(matches!(
        command(&timer, "Execute1"),
        Some(Request::Execute { list, .. }) if list.index == 1
    ));
    assert!(matches!(
        command(&timer, "Execute 1abc"),
        Some(Request::Execute { list, .. }) if list.index == 1
    ));
    assert!(matches!(
        command(&timer, "Stop1"),
        Some(Request::Stop(list)) if list.index == 1
    ));
    assert!(command(&timer, " Execute 1").is_none());
    assert!(command(&timer, "Execute 1 ").is_some());
    assert!(command(&timer, "Execute 0").is_none());
    assert!(command(&timer, "Execute 2").is_none());
    assert!(command(&timer, "Stop 0").is_none());
    assert!(command(&timer, "Play 1").is_none());
    Ok(())
}

#[test]
fn action_lists_stop_at_the_first_missing_index() -> Result<()> {
    let ini = Ini::parse(
        br#"[Timer]
Measure=ActionTimer
ActionList1=Do
ActionList3=Do
Do=[!Update]
"#,
    )?;
    let timer = Section::new(&ini, "timer", &Readings::new())?;
    assert!(command(&timer, "Execute 1").is_some());
    assert!(command(&timer, "Execute 2").is_none());
    assert!(command(&timer, "Execute 3").is_none());
    Ok(())
}

#[test]
fn invalid_action_timer_commands_do_not_abort_the_action() -> Result<()> {
    let ini = Ini::parse(
        br#"[Timer]
Measure=ActionTimer
ActionList1=Do
Do=[!SetVariable Value 1]
[Label]
Meter=String
Text=ok
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let effects = skin.execute(
        r#"[!CommandMeasure Timer "Execute 0"][!CommandMeasure Timer "Play 1"][!CommandMeasure Timer "Execute 1abc"][!SetVariable After yes]"#,
        "label",
        clock(),
    )?;
    assert!(matches!(
        effects.commands.as_slice(),
        [crate::runtime::Effect::Timer(Request::Execute { list, .. })] if list.index == 1
    ));
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    Ok(())
}

#[test]
fn invalid_action_timer_commands_log_rainmeter_messages() -> Result<()> {
    let ini = Ini::parse(
        br#"[Timer]
Measure=ActionTimer
ActionList1=Do
Do=[!Update]
[Label]
Meter=String
Text=ok
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.execute(
        r#"[!CommandMeasure Timer "Execute 0"][!CommandMeasure Timer "Play 1"]"#,
        "label",
        clock(),
    )?;
    let messages = crate::debug::test_log_messages();
    assert!(
        messages
            .iter()
            .any(|message| message == "Invalid index '0'")
    );
    assert!(
        messages
            .iter()
            .any(|message| message == "Unknown command: Play 1")
    );
    Ok(())
}

#[test]
fn direct_action_timer_bangs_match_rainmeter_targeting() -> Result<()> {
    let ini = Ini::parse(
        br#"[Timer]
Measure=ActionTimer
Group=Timers
ActionList1=Do
Do=[!SetVariable Value 1]
[Label]
Meter=String
Text=ok
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let effects = skin.execute(
        r#"[!ActionTimer:Execute 1][!ActionTimer:Stop 1][!ActionTimer:Execute Group=Timers 1][!ActionTimer:Execute 0][!SetVariable After yes]"#,
        "timer",
        clock(),
    )?;
    assert!(matches!(
        effects.commands.as_slice(),
        [
            crate::runtime::Effect::Timer(Request::Execute { list: first, .. }),
            crate::runtime::Effect::Timer(Request::Stop(second)),
            crate::runtime::Effect::Timer(Request::Execute { list: third, .. }),
        ] if first.index == 1 && second.index == 1 && third.index == 1
    ));
    assert_eq!(skin.ini.variable("after"), Some("yes"));
    Ok(())
}

#[test]
fn delay_suspends_only_the_current_option_and_keeps_the_remaining_order() -> Result<()> {
    let ini = Ini::parse(br#"[Rainmeter]
Update=-1
OnRefreshAction=[!SetVariable Done 1]
[Variables]
Value=0
[Timer]
Measure=ActionTimer
ActionList1=Do
Do=[!Update]
[Label]
Meter=String
Text=hello
OnUpdateAction=[!SetVariable Value 1][!Delay 5][!SetVariable Value 2][!Delay 50][!SetVariable Value 3]
"#)?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let effects = skin.tick(clock())?;
    assert_eq!(skin.ini.variable("value"), Some("1"));
    assert_eq!(skin.ini.variable("done"), Some("1"));
    let [
        crate::runtime::Effect::Timer(Request::After {
            section,
            delay,
            action,
            ..
        }),
    ] = effects.commands.as_slice()
    else {
        bail!("expected delay")
    };
    assert_eq!(section, "label");
    assert_eq!(*delay, Duration::from_millis(16));
    let effects = skin.execute(action, section, clock())?;
    assert_eq!(skin.ini.variable("value"), Some("2"));
    let [
        crate::runtime::Effect::Timer(Request::After {
            section,
            delay,
            action,
            ..
        }),
    ] = effects.commands.as_slice()
    else {
        bail!("expected another delay")
    };
    assert_eq!(*delay, Duration::from_millis(50));
    skin.execute(action, section, clock())?;
    assert_eq!(skin.ini.variable("value"), Some("3"));
    let effects = skin.execute(
        r#"[!CommandMeasure Timer "Stop 1"][!CommandMeasure Timer "Execute 1"]"#,
        "label",
        clock(),
    )?;
    assert!(matches!(
        effects.commands.as_slice(),
        [
            crate::runtime::Effect::Timer(Request::Stop(_)),
            crate::runtime::Effect::Timer(Request::Execute { .. })
        ]
    ));
    Ok(())
}

#[test]
fn a_terminal_delay_cannot_take_its_callers_commands() -> Result<()> {
    let ini = Ini::parse(
        b"[Rainmeter]\nUpdate=-1\nOnUpdateAction=[!Delay 500]\n[Label]\nMeter=String\nText=ok",
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    let result = skin.execute("[!Update][!SetVariable State ready]", "label", clock())?;
    assert!(result.commands.is_empty());
    assert_eq!(skin.ini.variable("state"), Some("ready"));
    Ok(())
}
