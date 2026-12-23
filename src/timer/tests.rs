use super::*;
use crate::{
    ini::Ini,
    measure::{Clock, Readings},
    skin::Skin,
};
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
    let Request::Execute { list, steps, quiet } = command(&timer, "eXecute 1")? else {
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
    assert!(matches!(command(&timer, "Stop 1")?, Request::Stop(target) if target == list));
    for value in ["Execute 0", "Execute 2", "Stop 2 1", "Play 0", "Execute"] {
        assert!(command(&timer, value).is_err(), "{value}");
    }
    Ok(())
}

#[test]
fn invalid_repeats_and_unknown_actions_are_reported() -> Result<()> {
    let timer = section()?;
    for raw in [
        "Repeat Add, 5",
        "Wait -1",
        "Wait 4+4",
        "Unknown",
        "Repeat Add, 5, x",
    ] {
        assert!(step(raw, &timer).is_err(), "{raw}");
    }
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
        Request::After {
            section,
            delay,
            action,
            ..
        },
    ] = effects.timers.as_slice()
    else {
        bail!("expected delay")
    };
    assert_eq!(section, "label");
    assert_eq!(*delay, Duration::from_millis(16));
    let effects = skin.execute(action, section, clock())?;
    assert_eq!(skin.ini.variable("value"), Some("2"));
    let [
        Request::After {
            section,
            delay,
            action,
            ..
        },
    ] = effects.timers.as_slice()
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
        effects.timers.as_slice(),
        [Request::Stop(_), Request::Execute { .. }]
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
    assert!(result.timers.is_empty());
    assert_eq!(skin.ini.variable("state"), Some("ready"));
    Ok(())
}
