use super::*;
use crate::{ini::Ini, section::Schedule};
use chrono::TimeZone;
use windows::Win32::System::SystemInformation::MEMORYSTATUSEX;

#[test]
fn memory_holds_value_between_scheduled_samples() -> Result<()> {
    let opts = Options::from([
        ("measure".into(), "PhysicalMemory".into()),
        ("updatedivider".into(), "2".into()),
    ]);
    let mut measure = Measure::parse(&opts)?;
    let mut schedule = Schedule::parse(&opts)?;
    let mut reading = Reading::default();
    let mut frame = Frame {
        displays: &Default::default(),
        now: Local::now(),
        locale: Locale::en_US,
        counter: 0,
        sample: Sample::default(),
    };
    for (free, expected) in [(75, 0.25), (50, 0.25), (25, 0.75)] {
        frame.sample = Sample {
            memory: Some(MEMORYSTATUSEX {
                ullTotalPhys: 100,
                ullAvailPhys: free,
                ..Default::default()
            }),
            ..Default::default()
        };
        if schedule.due() {
            reading = measure.read(&mut frame, &Readings::new())?;
        }
        assert_eq!(reading.fraction, expected);
    }
    Ok(())
}

#[test]
fn measures_use_declaration_order_previous_values_and_dividers() -> Result<()> {
    let ini = Ini::parse(
        b"
[Previous]
Measure=Calc
Formula=Current
[Current]
Measure=Calc
Formula=Current+2
MaxValue=8
[Double]
Measure=Calc
Formula=cURRent * 2
UpdateDivider=2
[Once]
Measure=Calc
Formula=Counter
UpdateDivider=-1
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    for (index, twice) in [4., 4., 12.].into_iter().enumerate() {
        measures.update(
            &ini,
            Clock {
                now: Local::now(),
                locale: Locale::en_US,
            },
            None,
        )?;
        let values = &measures.values;
        assert_eq!(values["previous"].value, index as f64 * 2.);
        assert_eq!(values["current"].fraction, (index + 1) as f64 / 4.);
        assert_eq!(values["double"].value, twice);
        assert_eq!(values["once"].value, 1.);
    }
    Ok(())
}

#[test]
fn numeric_time_format_can_drive_a_calc_measure() -> Result<()> {
    let ini =
        Ini::parse(b"[Hours]\nMeasure=Time\nFormat=%H\n[Half]\nMeasure=Calc\nFormula=Hours/2")?;
    let mut measures = Measures::parse(&ini)?;
    let now = Local
        .with_ymd_and_hms(2026, 12, 17, 15, 30, 45)
        .single()
        .unwrap();
    measures.update(
        &ini,
        Clock {
            now,
            locale: Locale::en_US,
        },
        None,
    )?;
    assert_eq!(measures.values["half"].value, 7.5);
    Ok(())
}
#[test]
fn reloaded_web_parser_rejects_stale_results_and_updates_child_captures() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Source]
Measure=WebParser
URL=https://example.invalid/
RegExp=(.*):(.*)
StringIndex=1
Substitute="":"N/A"
[Child]
Measure=WebParser
URL=[Source]
StringIndex=2
"#,
    )?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    let mut old = Measures::parse(&ini)?;
    let mut live = Measures::parse(&ini)?;
    old.update(&ini, clock, None)?;
    live.update(&ini, clock, None)?;
    let (_, stale) = old.requests(true).pop().unwrap();
    let (_, current) = live.requests(true).pop().unwrap();
    let parts = web::Response::Captures(vec!["City:15".into(), "City".into(), "15".into()]);
    assert!(live.receive("source", &stale, Some(&parts))?.is_empty());
    assert_eq!(live.values["source"].text.as_deref(), Some("N/A"));
    live.receive("source", &current, Some(&parts))?;
    assert_eq!(live.values["source"].text.as_deref(), Some("City"));
    assert_eq!(live.values["child"].value, 15.);
    Ok(())
}

#[test]
fn moving_average_survives_dynamic_formula_changes_and_skipped_updates() -> Result<()> {
    let mut ini = Ini::parse(b"[Variables]\nN=2\n[Avg]\nMeasure=Calc\nFormula=#N#\nMaxValue=10\nDynamicVariables=1\nUpdateDivider=2\nAverageSize=3")?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    for (n, expected) in [
        (2, 2.),
        (10, 2.),
        (5, 3.),
        (1, 3.),
        (8, 5.),
        (7, 5.),
        (2, 5.),
    ] {
        ini.section_mut("variables")
            .insert("n".into(), n.to_string());
        measures.update(&ini, clock, None)?;
        assert_eq!(measures.values["avg"].value, expected);
        assert_eq!(measures.values["avg"].fraction, expected / 10.);
    }
    Ok(())
}

#[test]
fn perfmon_measure_reads_counters_and_legacy_plugin() -> Result<()> {
    let ini = Ini::parse(
        b"
[Processes]
Measure=PerfMon
PerfMonObject=System
PerfMonCounter=Processes
PerfMonDifference=0
[Legacy]
Measure=Plugin
Plugin=PerfMon.dll
PerfMonObject=System
PerfMonCounter=Context Switches/sec
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert!(measures.values["processes"].value > 0.);
    assert_eq!(measures.values["legacy"].value, 0.);
    measures.update(&ini, clock, None)?;
    assert!(measures.values["legacy"].value > 0.);
    Ok(())
}

#[test]
fn perfmon_measure_keeps_its_sample_when_another_dynamic_option_changes() -> Result<()> {
    let mut ini = Ini::parse(
        b"
[Variables]
Floor=0
[Counter]
Measure=PerfMon
PerfMonObject=System
PerfMonCounter=Context Switches/sec
MinValue=#Floor#
DynamicVariables=1
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["counter"].value, 0.);
    ini.section_mut("variables")
        .insert("floor".into(), "1".into());
    measures.update(&ini, clock, None)?;
    assert!(measures.values["counter"].value > 0.);
    Ok(())
}

#[test]
fn advanced_cpu_measure_reads_processes_and_legacy_plugin() -> Result<()> {
    let ini = Ini::parse(
        b"
[Sum]
Measure=AdvancedCPU
CPUExclude=Idle
[Legacy]
Measure=Plugin
Plugin=AdvancedCPU.dll
TopProcess=2
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["sum"].value, 0.);
    std::thread::sleep(std::time::Duration::from_millis(550));
    measures.update(&ini, clock, None)?;
    assert!(measures.values["sum"].value > 0.);
    assert!(measures.values["legacy"].value > 0.);
    assert!(
        measures.values["legacy"]
            .text
            .as_deref()
            .is_some_and(|name| !name.is_empty())
    );
    Ok(())
}

#[test]
fn resmon_measure_reads_windows_and_current_process_handles() -> Result<()> {
    let process = std::env::current_exe()?
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let ini = Ini::parse(
        format!(
            "
[Windows]
Measure=ResMon
ResCountType=WINDOW
[Handles]
Measure=Plugin
Plugin=ResMon.dll
ResCountType=HANDLE
ProcessName={process}
"
        )
        .as_bytes(),
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    assert!(measures.values["windows"].value > 0.);
    assert!(measures.values["handles"].value > 0.);
    Ok(())
}

#[test]
fn usage_monitor_measure_reads_system_counter_and_legacy_plugin() -> Result<()> {
    let ini = Ini::parse(
        b"
[Modern]
Measure=UsageMonitor
Category=System
Counter=Processes
Index=0
[Legacy]
Measure=Plugin
Plugin=UsageMonitor.dll
Category=System
Counter=Processes
Index=Count
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    assert!(measures.values["modern"].value > 0.);
    assert_eq!(measures.values["modern"].text.as_deref(), Some("Total"));
    assert_eq!(measures.values["legacy"].text.as_deref(), Some("Count"));
    Ok(())
}

#[test]
fn wifi_status_measure_accepts_modern_and_legacy_plugin() -> Result<()> {
    let ini = Ini::parse(
        b"
[Ssid]
Measure=WifiStatus
WiFiInfoType=SSID
[Quality]
Measure=WifiStatus
WiFiInfoType=QUALITY
[Networks]
Measure=Plugin
Plugin=WifiStatus.dll
WiFiInfoType=LIST
WiFiListStyle=7
WiFiListLimit=3
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    for name in ["ssid", "quality", "networks"] {
        assert!(measures.values[name].value >= 0., "{name}");
        assert!(measures.values[name].value.is_finite(), "{name}");
    }
    assert_eq!(measures.values["quality"].max, 100.);
    Ok(())
}

#[test]
fn core_temp_and_speed_fan_measures_accept_modern_and_legacy_plugins() -> Result<()> {
    let ini = Ini::parse(
        b"
[Core]
Measure=CoreTemp
CoreTempType=MaxTemperature
[LegacyCore]
Measure=Plugin
Plugin=CoreTemp.dll
CoreTempType=Vid
[Fan]
Measure=SpeedFan
SpeedFanType=FAN
SpeedFanNumber=1
[LegacyFan]
Measure=Plugin
Plugin=SpeedFanPlugin.dll
SpeedFanType=TEMPERATURE
SpeedFanScale=F
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    for name in ["core", "legacycore", "fan", "legacyfan"] {
        assert!(measures.values[name].value.is_finite(), "{name}");
    }
    assert!(measures.values["legacycore"].text.is_some());
    Ok(())
}
#[test]
fn audio_measure_accepts_modern_and_legacy_plugins() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Modern]
Measure=Audio
[Legacy]
Measure=Plugin
Plugin=Win7AudioPlugin.dll
[LegacyShort]
Measure=Plugin
Plugin=Plugins\Win7Audio.dll
"#,
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    for name in ["modern", "legacy", "legacyshort"] {
        let reading = &measures.values[name];
        assert!(
            reading.value >= -1. && reading.value <= 100.,
            "{name}: {}",
            reading.value
        );
        assert_eq!(reading.max, 100., "{name}");
        assert!(reading.text.is_some(), "{name}");
    }
    Ok(())
}
