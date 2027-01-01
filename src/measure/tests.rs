use super::*;
use crate::{ini::Ini, section::Schedule};
use chrono::TimeZone;
use windows::Win32::System::SystemInformation::MEMORYSTATUSEX;

#[test]
fn shared_measure_options_match_rainmeter_float_uint_and_string_inversion() -> Result<()> {
    let ini = Ini::parse(
        br#"
[MinBad]
Measure=Calc
Formula=5
MinValue=abc
[MaxBad]
Measure=Calc
Formula=5
MaxValue=abc
[MaxOverflow]
Measure=Calc
Formula=5
MaxValue=1e400
[AvgBad]
Measure=Calc
Formula=5
AverageSize=abc
[TextInv]
Measure=String
String=0.25
InvertMeasure=1
[LoopAvg]
Measure=Loop
StartValue=0
EndValue=10
Increment=2
AverageSize=2
"#,
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["minbad"].value, 5.);
    assert_eq!(measures.values["minbad"].min, 0.);
    assert_eq!(measures.values["maxbad"].max, 0.);
    assert_eq!(measures.values["maxbad"].fraction, 0.);
    assert_eq!(measures.values["maxoverflow"].max, 1.);
    assert_eq!(measures.values["avgbad"].value, 5.);
    assert_eq!(measures.values["textinv"].value, 0.75);
    assert_eq!(measures.values["textinv"].text.as_deref(), Some("0.25"));
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["loopavg"].value, 1.);
    Ok(())
}

#[test]
fn cpu_invalid_processor_falls_back_and_logs() -> Result<()> {
    for (value, source) in [
        ("-1", "cpu-negative-validation-test"),
        ("2147483647", "cpu-large-validation-test"),
    ] {
        let opts = Options::from([
            ("measure".into(), "CPU".into()),
            ("processor".into(), value.into()),
        ]);
        let measure = Measure::parse_in(&opts, source)?;
        assert!(matches!(measure.source, Source::Cpu(_)));
        let expected = format!("CPU: Processor={value} is not valid");
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(entry_source, message)| { entry_source == source && message == &expected })
        );
    }

    let valid = Measure::parse_in(
        &Options::from([("measure".into(), "CPU".into())]),
        "cpu-default-validation-test",
    )?;
    assert!(matches!(valid.source, Source::Cpu(_)));
    assert!(
        !crate::debug::test_log_entries()
            .iter()
            .any(|(source, _)| source == "cpu-default-validation-test")
    );
    Ok(())
}

#[test]
fn legacy_itunes_measure_parses_command_and_default_artwork() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Track]
Measure=ITunes
Command=GetCurrentTrackArtwork
DefaultArtwork=Images\default.png
"#,
    )?;
    let measures = Measures::parse(&ini)?;
    assert!(measures.values.contains_key("track"));
    Ok(())
}

#[test]
fn measure_numeric_options_match_rainmeter_read_int_uint_and_float_fallbacks() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let data = dir.path().join("Data");
    std::fs::create_dir_all(&data)?;
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(data.join(name), name)?;
    }
    let path = dir.path().join("Numeric.ini");
    std::fs::write(
        &path,
        r#"
[LoopBad]
Measure=Loop
StartValue=abc
EndValue=2147483648
Increment=1.9
LoopCount=(1+
[LoopPartial]
Measure=Loop
StartValue=10
EndValue=1
Increment=-3.9
[UptimeBad]
Measure=Uptime
SecondsValue=abc
[UptimePartial]
Measure=Uptime
SecondsValue=12.9abc
[UptimeOverflow]
Measure=Uptime
SecondsValue=1e400
[ViewCountBad]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileCount
Count=abc
Recursive=abc
[ViewCountPartial]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileCount
Count=2.9
[ViewCountOverflow]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileCount
Count=2147483648
[ViewIndexBad]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileName
Count=3
Index=abc
ShowDotDot=0
[ViewIndexPartial]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileName
Count=3
Index=2.9
ShowDotDot=0
[ViewIndexDefault]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileName
Count=3
ShowDotDot=0
[ViewSortBad]
Measure=FileView
Path=#CURRENTPATH#Data
Type=FileName
Count=3
SortType=Bogus
ShowDotDot=0
[ViewTypeBad]
Measure=FileView
Path=#CURRENTPATH#Data
Type=Bogus
[DivBad]
Measure=Calc
Formula=Counter
UpdateDivider=abc
[DivOverflow]
Measure=Calc
Formula=Counter
UpdateDivider=2147483648
[DivPartial]
Measure=Calc
Formula=Counter
UpdateDivider=2.9
[CalcOverflow]
Measure=Calc
Formula=Random
LowBound=100
HighBound=2147483648
UpdateRandom=0
[SysBad]
Measure=SysInfo
SysInfoType=SCREEN_WIDTH
SysInfoData=abc
[SysDefault]
Measure=SysInfo
SysInfoType=SCREEN_WIDTH
[SysOverflow]
Measure=SysInfo
SysInfoType=SCREEN_WIDTH
SysInfoData=2147483648
"#,
    )?;
    let ini = Ini::load(&path, None)?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    for _ in 0..6 {
        measures.update(&ini, clock, None)?;
    }
    let values = &measures.values;
    assert_eq!(values["loopbad"].value, 5.);
    assert_eq!(values["looppartial"].value, 7.);
    assert_eq!(values["uptimebad"].value, 0.);
    assert_eq!(values["uptimepartial"].value, 12.);
    assert_eq!(values["uptimeoverflow"].value, 0.);
    assert_eq!(values["viewcountbad"].value, 3.);
    assert_eq!(values["viewcountpartial"].value, 3.);
    assert_eq!(values["viewcountoverflow"].value, 3.);
    assert_eq!(values["viewindexbad"].text.as_deref(), Some("b.txt"));
    assert_eq!(values["viewindexpartial"].text.as_deref(), Some("b.txt"));
    assert_eq!(values["viewindexdefault"].text.as_deref(), Some("a.txt"));
    assert_eq!(values["viewsortbad"].text.as_deref(), Some("a.txt"));
    assert_eq!(
        values["viewtypebad"].text.as_deref(),
        Some(format!("{}\\", data.display()).as_str())
    );
    assert_eq!(values["divbad"].value, 6.);
    assert_eq!(values["divoverflow"].value, 6.);
    assert_eq!(values["divpartial"].value, 5.);
    assert_eq!(values["calcoverflow"].value, 100.);
    assert_eq!(values["sysbad"].value, 0.);
    assert_eq!(values["sysoverflow"].value, values["sysdefault"].value);

    let ping = |value: &str| -> Result<f64> {
        let mut ping = ping::Ping::parse(&Options::from([
            ("destaddress".into(), String::new()),
            ("timeoutvalue".into(), value.into()),
            ("updaterate".into(), "abc".into()),
            ("timeout".into(), "abc".into()),
        ]))?;
        ping.tick();
        Ok(ping.job().expect("ping job").run().value)
    };
    assert_eq!(ping("abc")?, 0.);
    assert_eq!(ping("1e400")?, 30000.);
    Ok(())
}

#[test]
fn chameleon_reads_cover_art_from_another_measure_and_shares_the_palette() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Cover.ini");
    std::fs::write(
        &path,
        r#"
[Cover]
Measure=String
String=missing.png
DynamicVariables=1
[Sample]
Measure=Plugin
Plugin=Chameleon
Type=File
Path=[Cover]
FallbackBG1=102030
[Background]
Measure=Plugin
Plugin=Chameleon
Parent=Sample
Color=Background1
Format=Dec
[Mean]
Measure=Plugin
Plugin=Chameleon.dll
Parent=Sample
Color=Average
[Brightness]
Measure=Plugin
Plugin=Chameleon
Parent=Sample
Color=Luminance
[Contrast]
Measure=Plugin
Plugin=Chameleon
Parent=Sample
Color=Foreground1
"#,
    )?;
    let mut ini = Ini::load(&path, None)?;
    let mut measures = Measures::parse(&ini)?;
    measures.validate_plugins()?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(
        measures.values["background"].text.as_deref(),
        Some("16,32,48")
    );
    let mut cover = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]));
    for x in 1..3 {
        for y in 1..3 {
            cover.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    cover.save(dir.path().join("new.png"))?;
    ini.section_mut("cover")
        .insert("string".into(), "new.png".into());
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["background"].text.as_deref(), Some("0,0,0"));
    assert_eq!(measures.values["contrast"].text.as_deref(), Some("FFFFFF"));
    assert_eq!(measures.values["mean"].text.as_deref(), Some("3F3F3F"));
    assert!((measures.values["brightness"].value - 0.25).abs() < 0.0001);
    Ok(())
}

#[test]
fn chameleon_rereads_variable_crop_without_dynamic_variables() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("half.png");
    let mut image = image::RgbaImage::from_pixel(4, 2, image::Rgba([255, 0, 0, 255]));
    for x in 2..4 {
        for y in 0..2 {
            image.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
        }
    }
    image.save(&path)?;
    let ini = format!(
        r#"
[Variables]
CropX=0
[Sample]
Measure=Plugin
Plugin=Chameleon
Type=File
Path={}
CropX=#CropX#
CropW=2
CropH=2
[Background]
Measure=Plugin
Plugin=Chameleon
Parent=Sample
Color=Background1
Format=Dec
"#,
        path.to_string_lossy().replace('\\', "/")
    );
    let mut ini = Ini::parse(ini.as_bytes())?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(
        measures.values["background"].text.as_deref(),
        Some("255,0,0")
    );
    ini.section_mut("variables")
        .insert("cropx".into(), "2".into());
    measures.update(&ini, clock, None)?;
    assert_eq!(
        measures.values["background"].text.as_deref(),
        Some("0,0,255")
    );
    Ok(())
}

#[test]
fn syscolor_handles_raw_dwm_rgb_and_system_color_channels() -> Result<()> {
    let ini = Ini::parse(b"[RGB]\nMeasure=Plugin\nPlugin=SysColor\nColorType=DWM_COLOR\nDisplayType=RGB\n[Color]\nMeasure=Plugin\nPlugin=SysColor.dll\nColorType=Highlight\nHex=1\n[Part]\nMeasure=Plugin\nPlugin=SysColor\nColorType=Highlight\nDisplayType=Green\n[Alpha]\nMeasure=Plugin\nPlugin=SysColor\nColorType=Highlight\nDisplayType=Alpha")?;
    let mut measures = Measures::parse(&ini)?;
    measures.validate_plugins()?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    let color = |key: &str| measures.values[key].text.as_deref().unwrap();
    let rgb = color("rgb")
        .split(',')
        .map(str::parse::<u8>)
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(rgb.len(), 3);
    assert_eq!(color("color").len(), 6);
    assert_eq!(
        u8::from_str_radix(&color("color")[2..4], 16)?,
        color("part").parse::<u8>()?
    );
    assert_eq!(measures.values["color"].value, 1.);
    assert_eq!(measures.values["alpha"].value, -1.);
    assert_eq!(color("alpha"), "");
    Ok(())
}

#[test]
fn active_net_missing_interfaces_report_unknown_and_do_not_select_the_default_route() -> Result<()>
{
    let ini = Ini::parse(b"[Empty]\nMeasure=Plugin\nPlugin=ActiveNet\nType=NetStatus\nName=\n[Missing]\nMeasure=Plugin\nPlugin=ActiveNet\nType=NetStatus\nName=StellarmeterAbsentAdapter\n[Name]\nMeasure=Plugin\nPlugin=ActiveNet\nType=NetInterfaceName\nName=StellarmeterAbsentAdapter")?;
    let mut measures = Measures::parse(&ini)?;
    measures.validate_plugins()?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    for name in ["empty", "missing"] {
        assert_eq!(measures.values[name].value, 4.);
        assert_eq!(measures.values[name].text.as_deref(), Some("Unknown"));
    }
    assert_eq!(measures.values["name"].text.as_deref(), Some(""));
    Ok(())
}

#[test]
fn active_net_battery_measures_work_with_or_without_a_battery() -> Result<()> {
    let ini = Ini::parse(b"[Device]\nMeasure=Plugin\nPlugin=ActiveNet\nType=BatDeviceName\nSubstitute=\"\":\"No battery\"\n\
        [Instance]\nMeasure=Plugin\nPlugin=ActiveNet\nType=BatInstanceName\n\
        [Voltage]\nMeasure=Plugin\nPlugin=ActiveNet\nType=BatVoltage\nName=[Instance]\n\
        [Rate]\nMeasure=Plugin\nPlugin=ActiveNet\nType=BatChargeRate\nName=[Instance]\n\
        [Capacity]\nMeasure=Plugin\nPlugin=ActiveNet\nType=BatRemainingCapacity\nName=[Instance]")?;
    let mut measures = Measures::parse(&ini)?;
    measures.validate_plugins()?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    let values = &measures.values;
    assert!(
        values["device"]
            .text
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    );
    assert!(values["instance"].text.is_some());
    assert!(values["voltage"].value >= 0.);
    assert!(values["rate"].value.is_finite());
    assert!(values["capacity"].value >= 0.);
    Ok(())
}

#[test]
fn active_net_reports_a_usable_threads_per_core_ratio_without_a_dll() -> Result<()> {
    let ini = Ini::parse(b"[Threads]\nMeasure=Plugin\nPlugin=Plugins\\ActiveNet.dll\nType=ThreadsPerCore\n[Physical]\nMeasure=Calc\nFormula=16/Threads")?;
    let mut measures = Measures::parse(&ini)?;
    measures.validate_plugins()?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    let ratio = measures.values["threads"].value;
    assert!(ratio.is_finite() && ratio >= 1., "{ratio}");
    assert_eq!(measures.values["physical"].value, 16. / ratio);
    Ok(())
}

#[test]
fn config_active_queries_loaded_variants_and_inline_functions() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = root.path().join(r"Skins\Suite\Panel");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Blue.ini");
    std::fs::write(
        &path,
        r#"
[Status]
Measure=Plugin
Plugin=Plugins\ConfigActive.dll
ConfigName=suite\PANEL
IfCondition=([&Status:IsActive(Suite\Panel)] = 1)
IfTrueAction=[!SetVariable ActiveSelf yes]
IfCondition2=([&Status:IsActive(Suite\Absent)] = 1)
IfFalseAction2=[!SetVariable OtherMissing yes]
[Absent]
Measure=Plugin
Plugin=ConfigActive
ConfigName=Suite\Other
[Count]
Measure=Plugin
Plugin=ConfigActive
Type=Count
[Config]
Measure=Plugin
Plugin=ConfigActive
Type=Config
Index=1
[OutOfRange]
Measure=Plugin
Plugin=ConfigActive
Type=Skin
Index=2
[Check]
Measure=Calc
Formula=[&Status:IsActive(Suite\Panel)]+[&Status:LoadedCount()]
DynamicVariables=1
[Text]
Meter=String
DynamicVariables=1
Text=[&Status:ConfigVariantName(Suite\Panel)]|[&Status:IsActive(Suite\Other)]|[&Status:ConfigVariantName(Suite\Other)]|[&Status:IsHidden(Suite\Other)]
"#,
    )?;
    let mut skin = crate::skin::Skin::load(&path)?;
    skin.measures.validate_plugins()?;
    skin.tick(Clock {
        now: Local::now(),
        locale: Locale::en_US,
    })?;
    let values = &skin.measures.values;
    assert_eq!(values["status"].value, 1.);
    assert_eq!(values["status"].text.as_deref(), Some("Blue.ini"));
    assert_eq!(values["absent"].value, -1.);
    assert_eq!(values["absent"].text.as_deref(), Some(""));
    assert_eq!(values["count"].value, 1.);
    assert_eq!(values["config"].text.as_deref(), Some(r"Suite\Panel"));
    assert_eq!(values["outofrange"].value, -1.);
    assert_eq!(values["check"].value, 2.);
    assert_eq!(skin.ini.variable("activeself"), Some("yes"));
    assert_eq!(skin.ini.variable("othermissing"), Some("yes"));
    assert_eq!(skin.layers[0].text, "Blue.ini|-1||0");
    Ok(())
}

#[test]
fn config_active_sees_external_rainmeter_windows_and_matches_plugin_options() -> Result<()> {
    let root = tempfile::tempdir()?;
    let skins = root.path().join("Skins");
    let dir = skins.join("Suite").join("Panel");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Blue.ini");
    std::fs::write(
        &path,
        r#"
[Status]
Measure=Plugin
Plugin=Plugins\ConfigActive.dll
ConfigName=suite\PANEL
[External]
Measure=Plugin
Plugin=ConfigActive
ConfigName=Suite\Other
[ExternalConfig]
Measure=Plugin
Plugin=ConfigActive
ConfigName=suite\other
Type=Config
[ExternalCount]
Measure=Plugin
Plugin=ConfigActive
ConfigName=Suite\Other
Type=Count
[MissingCount]
Measure=Plugin
Plugin=ConfigActive
ConfigName=Suite\Missing
Type=Count
[Check]
Measure=Calc
Formula=[&Status:IsActive(Suite\Panel)]+[&Status:LoadedCount()]
DynamicVariables=1
[Text]
Meter=String
DynamicVariables=1
Text=[&Status:ConfigVariantName(Suite\Panel)]|[&External:IsActive(Suite\Other)]|[&Status:IsHidden(Suite\Other)]
"#,
    )?;
    let external_dir = skins.join("Suite").join("Other");
    std::fs::create_dir_all(&external_dir)?;
    let external_path = external_dir.join("Red.ini");
    std::fs::write(&external_path, b"[Rainmeter]\n")?;
    let external = rainmeter_window::RainmeterWindow::create(&external_path.to_string_lossy())?;
    let mut skin = crate::skin::Skin::load(&path)?;
    skin.measures.validate_plugins()?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    skin.tick(clock)?;
    let values = &skin.measures.values;
    assert_eq!(values["status"].value, 1.);
    assert_eq!(values["status"].text.as_deref(), Some("Blue.ini"));
    assert_eq!(values["external"].value, 1.);
    assert_eq!(values["external"].text.as_deref(), Some("Red.ini"));
    assert_eq!(values["externalconfig"].value, 1.);
    assert_eq!(
        values["externalconfig"].text.as_deref(),
        Some(r"suite\other")
    );
    assert_eq!(values["externalcount"].value, 2.);
    assert_eq!(values["missingcount"].value, -1.);
    assert_eq!(values["check"].value, 3.);
    assert_eq!(skin.layers[0].text, "Blue.ini|1|1");

    external.show();
    skin.tick(clock)?;
    assert_eq!(skin.layers[0].text, "Blue.ini|1|-1");

    external.hide();
    skin.tick(clock)?;
    assert_eq!(skin.layers[0].text, "Blue.ini|1|1");
    Ok(())
}

#[test]
fn an_unassigned_disk_slot_reports_removed_without_querying_the_current_drive() -> Result<()> {
    let ini = Ini::parse(b"[Variables]\nDisk=\n[Type]\nMeasure=FreeDiskSpace\nDrive=#Disk#:\nType=1\n[Space]\nMeasure=FreeDiskSpace\nDrive=#Disk#:")?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    assert_eq!(measures.values["type"].text.as_deref(), Some("Removed"));
    assert_eq!(measures.values["type"].value, 1.);
    assert_eq!(measures.values["space"].value, 0.);
    Ok(())
}

#[test]
fn memory_holds_value_between_scheduled_samples() -> Result<()> {
    let opts = Options::from([
        ("measure".into(), "PhysicalMemory".into()),
        ("updatedivider".into(), "2".into()),
    ]);
    let mut measure = Measure::parse(&opts)?;
    let mut schedule = Schedule::new(crate::section::section_divider(&opts, 1));
    let mut reading = Reading::default();
    let mut frame = Frame {
        services: &Default::default(),
        displays: &Default::default(),
        ini: &Ini::default(),
        now: Local::now(),
        locale: Locale::en_US,
        counter: 0,
        sample: Sample::default(),
        permissions: Default::default(),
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
            reading = measure.read(&mut frame, &Readings::new(), None)?;
        }
        assert_eq!(reading.fraction, expected);
    }
    Ok(())
}

#[test]
fn memory_measures_report_used_total_and_combined_values() -> Result<()> {
    let mut frame = Frame {
        services: &Default::default(),
        displays: &Default::default(),
        ini: &Ini::default(),
        now: Local::now(),
        locale: Locale::en_US,
        counter: 0,
        sample: Sample {
            memory: Some(MEMORYSTATUSEX {
                ullTotalPhys: 100,
                ullAvailPhys: 75,
                ullTotalPageFile: 200,
                ullAvailPageFile: 150,
                ..Default::default()
            }),
            ..Default::default()
        },
        permissions: Default::default(),
    };
    for (kind, total, expected) in [
        ("PhysicalMemory", false, (25., 100.)),
        ("PhysicalMemory", true, (100., 100.)),
        ("SwapMemory", false, (50., 200.)),
        ("SwapMemory", true, (200., 200.)),
        ("Memory", false, (75., 300.)),
        ("Memory", true, (300., 300.)),
    ] {
        let mut opts = Options::from([("measure".into(), kind.into())]);
        if total {
            opts.insert("total".into(), "1".into());
        }
        let mut measure = Measure::parse(&opts)?;
        let reading = measure.read(&mut frame, &Readings::new(), None)?;
        assert_eq!(
            (reading.value, reading.max),
            expected,
            "{kind} Total={total}"
        );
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
    old.permissions.allow_web = true;
    let (_, stale) = old.requests().pop().unwrap();
    live.permissions.allow_web = true;
    let (_, current) = live.requests().pop().unwrap();
    let parts = web::Response::Captures(vec!["City:15".into(), "City".into(), "15".into()]);
    assert!(
        live.receive(&ini, "source", &stale, Some(&parts))?
            .is_empty()
    );
    assert_eq!(live.values["source"].text.as_deref(), Some("N/A"));
    live.receive(&ini, "source", &current, Some(&parts))?;
    assert_eq!(live.values["source"].text.as_deref(), Some("City"));
    assert_eq!(live.values["child"].value, 15.);
    Ok(())
}

#[test]
fn child_download_uses_parent_capture_and_runs_finish_action() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let image = directory.path().join("photo.bin");
    let bytes = vec![0, 1, 2, 127, 128, 255];
    std::fs::write(&image, &bytes)?;
    let page = directory.path().join("page.txt");
    std::fs::write(&page, "image=photo.bin")?;
    let target = directory.path().join("DownloadFile").join("saved.bin");
    let page_url = url::Url::from_file_path(&page).map_err(|()| anyhow::anyhow!("file URL"))?;
    let ini = Ini::parse(
        format!(
            r#"
[Parent]
Measure=WebParser
URL={page_url}
RegExp=image=(.*)
FinishAction=[!SetVariable ParentDone 1]
[Image]
Measure=WebParser
URL=[Parent]
StringIndex=1
Download=1
DownloadFile={}
FinishAction=[!SetVariable ChildDone 1]
OnDownloadErrorAction=[!SetVariable ChildFailed 1]
"#,
            target.display()
        )
        .as_bytes(),
    )?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    let mut measures = Measures::parse(&ini)?;
    measures.update(&ini, clock, None)?;
    measures.permissions.allow_web = false;
    let (name, parent_job) = measures.requests().pop().unwrap();
    assert_eq!(name, "parent");
    let response = parent_job.fetch()?;
    let updates = measures.receive(&ini, "parent", &parent_job, Some(&response))?;
    assert!(updates.iter().any(|update| {
        update.name == "parent" && update.actions == ["[!SetVariable ParentDone 1]"]
    }));
    assert_eq!(measures.values["image"].text.as_deref(), Some(""));

    measures.permissions.allow_web = false;
    let (name, child_job) = measures.requests().pop().unwrap();
    assert_eq!(name, "image");
    assert!(child_job.is_download());
    let permissions = stellarmeter_policy::Permissions {
        allow_write: true,
        ..Default::default()
    };
    let response = child_job.prepare(permissions, directory.path())?.publish();
    assert!(matches!(response, web::Response::Downloaded(_)));
    let updates = measures.receive(&ini, "image", &child_job, Some(&response))?;
    assert!(updates.iter().any(|update| {
        update.name == "image" && update.actions == ["[!SetVariable ChildDone 1]"]
    }));
    assert_eq!(std::fs::read(&target)?, bytes);
    assert_eq!(
        measures.values["image"].text.as_deref(),
        Some(target.to_string_lossy().as_ref())
    );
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
fn media_key_accepts_builtin_and_legacy_plugin_forms_and_maps_commands() -> Result<()> {
    let ini = Ini::parse(
        b"
[Modern]
Measure=MediaKey
[Legacy]
Measure=Plugin
Plugin=MediaKey.dll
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
    assert_eq!(measures.values["modern"].value, 0.);
    assert_eq!(measures.values["legacy"].value, 0.);
    for (command, expected) in [
        ("NextTrack", crate::effect::Key::MediaNextTrack),
        ("PrevTrack", crate::effect::Key::MediaPrevTrack),
        ("Stop", crate::effect::Key::MediaStop),
        ("PlayPause", crate::effect::Key::MediaPlayPause),
        ("VolumeMute", crate::effect::Key::VolumeMute),
        ("VolumeDown", crate::effect::Key::VolumeDown),
        ("VolumeUp", crate::effect::Key::VolumeUp),
    ] {
        assert_eq!(
            measures.media_key_command("modern", command)?,
            Some(vec![expected])
        );
        assert_eq!(
            measures.media_key_command("legacy", &command.to_ascii_lowercase())?,
            Some(vec![expected])
        );
    }
    assert_eq!(
        measures.media_key_command("modern", "unknown")?,
        Some(Vec::new())
    );
    assert_eq!(measures.media_key_command("missing", "PlayPause")?, None);
    Ok(())
}

#[test]
fn mouse_measure_dispatches_active_events_fallbacks_and_movement_delay() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Active]
Measure=Mouse
RelativeToSkin=0
Delay=50
MouseMoveAction=[!SetVariable State move]
LeftMouseDownAction=[!SetVariable State down]
LeftMouseDoubleClickAction=
LeftMouseDragAction=[!SetVariable State drag]
[Paused]
Measure=Mouse
Paused=1
MouseMoveAction=[!SetVariable State paused]
[Disabled]
Measure=Mouse
Disabled=1
LeftMouseDownAction=[!SetVariable State disabled]
"#,
    )?;
    let mut measures = Measures::parse(&ini)?;
    let double = measures.mouse_events("leftmousedoubleclickaction");
    assert_eq!(double.len(), 1);
    assert_eq!(double[0].name, "active");
    assert_eq!(double[0].action, "[!SetVariable State down]");
    assert!(!double[0].relative_to_skin);
    assert!(measures.mouse_events("leftmousedownaction").len() == 1);
    assert!(measures.has_mouse_action(&["leftmousedownaction"]));
    assert!(!measures.has_mouse_action(&["rightmouseupaction"]));

    let start = std::time::Instant::now();
    let moved = measures.mouse_move_events(&["left"], start);
    assert_eq!(
        moved
            .iter()
            .map(|event| event.action.as_str())
            .collect::<Vec<_>>(),
        ["[!SetVariable State move]", "[!SetVariable State drag]"]
    );
    assert!(
        measures
            .mouse_move_events(&["left"], start + std::time::Duration::from_millis(49))
            .is_empty()
    );
    assert_eq!(
        measures
            .mouse_move_events(&[], start + std::time::Duration::from_millis(50))
            .len(),
        1
    );
    Ok(())
}

#[test]
fn mouse_move_events_emit_all_pressed_drag_actions_in_upstream_order() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Pointer]
Measure=Mouse
Delay=0
MouseMoveAction=[!SetVariable State move]
LeftMouseDragAction=[!SetVariable State left]
MiddleMouseDragAction=[!SetVariable State middle]
RightMouseDragAction=[!SetVariable State right]
X1MouseDragAction=[!SetVariable State x1]
X2MouseDragAction=[!SetVariable State x2]
"#,
    )?;
    let mut measures = Measures::parse(&ini)?;
    let moved = measures.mouse_move_events(
        &["right", "left", "middle", "x1", "x2"],
        std::time::Instant::now(),
    );
    assert_eq!(
        moved
            .iter()
            .map(|event| event.action.as_str())
            .collect::<Vec<_>>(),
        [
            "[!SetVariable State move]",
            "[!SetVariable State left]",
            "[!SetVariable State middle]",
            "[!SetVariable State right]",
            "[!SetVariable State x1]",
            "[!SetVariable State x2]",
        ]
    );
    let moved = measures.mouse_move_events(&["right", "left", "left"], std::time::Instant::now());
    assert_eq!(
        moved
            .iter()
            .map(|event| event.action.as_str())
            .collect::<Vec<_>>(),
        [
            "[!SetVariable State move]",
            "[!SetVariable State left]",
            "[!SetVariable State right]",
        ]
    );
    Ok(())
}

#[test]
fn mouse_capture_bangs_require_active_measure_and_carry_options() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Active]
Measure=Mouse
RequireDragging=1
RelativeToSkin=0
CaptureOverlayColor=0,0,0,64
CaptureOverlayCursorName=CROSS
LeftMouseUpAction=[!SetVariable State captured]
[Paused]
Measure=Mouse
Paused=1
[Disabled]
Measure=Mouse
Disabled=1
"#,
    )?;
    let mut measures = Measures::parse(&ini)?;
    assert!(measures.mouse_measure_active("active"));
    assert!(!measures.mouse_measure_active("paused"));
    assert!(!measures.mouse_measure_active("disabled"));
    let Some(MouseCommandResult::Capture(MouseCaptureCommand::Start {
        name,
        overlay,
        cursor,
        relative_to_skin,
    })) = measures.mouse_bang_command("active", "StartCapture")?
    else {
        bail!("expected start capture");
    };
    assert_eq!(name, "active");
    assert_eq!(overlay, 64);
    assert_eq!(cursor, "CROSS");
    assert!(!relative_to_skin);

    let Some(event) = measures.mouse_capture_event("active", "left") else {
        bail!("expected capture event");
    };
    assert_eq!(event.name, "active");
    assert_eq!(event.action, "[!SetVariable State captured]");
    assert!(!event.relative_to_skin);
    assert!(measures.mouse_capture_event("active", "right").is_none());
    assert!(matches!(
        measures.mouse_bang_command("paused", "StartCapture")?,
        Some(MouseCommandResult::Handled)
    ));
    assert!(matches!(
        measures.mouse_bang_command("disabled", "StartCapture")?,
        Some(MouseCommandResult::Handled)
    ));
    assert!(matches!(
        measures.mouse_bang_command("paused", "StopCapture")?,
        Some(MouseCommandResult::Capture(MouseCaptureCommand::Stop { name })) if name == "paused"
    ));
    assert!(matches!(
        measures.mouse_command("active", "StartCapture")?,
        Some(MouseCommandResult::Handled)
    ));
    assert!(
        measures
            .mouse_bang_command("missing", "StartCapture")?
            .is_none()
    );
    Ok(())
}

#[test]
fn nowplaying_accepts_builtin_and_legacy_plugin_forms() -> Result<()> {
    let ini = Ini::parse(
        b"
[Modern]
Measure=NowPlaying
PlayerName=Windows
PlayerType=Title
[Legacy]
Measure=Plugin
Plugin=Plugins\\NowPlaying.dll
PlayerName=Spotify
PlayerType=Artist
",
    )?;
    let measures = Measures::parse(&ini)?;
    assert_eq!(measures.values.len(), 2);
    Ok(())
}

#[test]
fn window_message_reads_titles_and_gates_messages() -> Result<()> {
    use windows::{
        Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WM_GETTEXTLENGTH, WS_POPUP,
        },
        core::HSTRING,
    };
    let title = "Stellarmeter WindowMessage Test";
    let class = HSTRING::from("STATIC");
    let window_title = HSTRING::from(title);
    // SAFETY: both strings are NUL-terminated and the created window is destroyed before returning.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            &class,
            &window_title,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?
    };
    let result = (|| -> Result<()> {
        let mut opts = Options::from([
            ("measure".into(), "WindowMessage".into()),
            ("windowclass".into(), "STATIC".into()),
            ("windowname".into(), title.into()),
        ]);
        let window = window::WindowMessage::parse(&opts)?;
        let mut text = None;
        let (value, _) = window.read(false, &mut text)?;
        assert_eq!(value, 0.);
        assert_eq!(text.as_deref(), Some(title));

        opts.insert("windowmessage".into(), format!("{WM_GETTEXTLENGTH} 0 0"));
        let window = window::WindowMessage::parse(&opts)?;
        let mut text = None;
        let (blocked, _) = window.read(false, &mut text)?;
        assert_eq!(blocked, 0.);
        assert!(text.is_none());
        let (sent, _) = window.read(true, &mut text)?;
        assert_eq!(sent, title.encode_utf16().count() as f64);
        assert!(text.is_none());

        window.send_request(0, 0, 0).send()?;
        let missing = window::WindowMessage::parse(&Options::from([
            ("measure".into(), "WindowMessage".into()),
            ("windowclass".into(), "StellarmeterMissingClass".into()),
        ]))?;
        assert!(missing.send_request(0, 0, 0).send().is_err());
        Ok(())
    })();
    // SAFETY: hwnd was created by this test and is no longer used.
    unsafe { DestroyWindow(hwnd)? };
    result
}

#[test]
fn ping_schedules_echoes_by_update_rate_and_rejects_stale_results() -> Result<()> {
    let opts = Options::from([
        ("measure".into(), "Ping".into()),
        ("destaddress".into(), "127.0.0.1".into()),
        ("updaterate".into(), "3".into()),
        ("timeout".into(), "250".into()),
        ("timeoutvalue".into(), "999".into()),
    ]);
    let mut ping = ping::Ping::parse(&opts)?;
    assert_eq!(ping.value, 0.);
    ping.tick();
    let first = ping.job().expect("first tick starts a ping");
    ping.tick();
    ping.tick();
    assert!(ping.owns(&first));
    assert_eq!(
        ping.receive(
            &first,
            PingResult {
                value: 12.,
                finish: true
            }
        ),
        Some(true)
    );
    assert_eq!(ping.value, 12.);
    assert!(ping.job().is_none());
    ping.tick();
    ping.tick();
    assert!(ping.job().is_none());
    ping.tick();
    let second = ping.job().expect("next ping after UpdateRate updates");
    assert!(!std::sync::Arc::ptr_eq(&first, &second));
    assert_eq!(
        ping.receive(
            &first,
            PingResult {
                value: 1.,
                finish: false
            }
        ),
        None
    );
    assert_eq!(ping.value, 12.);
    assert!(ping.owns(&second));
    Ok(())
}

#[test]
fn ping_loopback_reports_round_trip_and_empty_destination_uses_timeout_value() -> Result<()> {
    let opts = Options::from([
        ("measure".into(), "Ping".into()),
        ("destaddress".into(), "127.0.0.1".into()),
        ("timeout".into(), "1000".into()),
        ("timeoutvalue".into(), "999".into()),
    ]);
    let mut ping = ping::Ping::parse(&opts)?;
    ping.tick();
    let result = ping.job().unwrap().run();
    assert!(result.finish);
    assert!(
        result.value < 999.,
        "loopback round trip should be below the timeout value, got {}",
        result.value
    );

    let opts = Options::from([
        ("measure".into(), "Ping".into()),
        ("timeoutvalue".into(), "999".into()),
    ]);
    let mut ping = ping::Ping::parse(&opts)?;
    ping.tick();
    let result = ping.job().unwrap().run();
    assert!(!result.finish);
    assert_eq!(result.value, 999.);
    Ok(())
}

#[test]
fn ping_measure_requires_allow_web_and_runs_finish_action() -> Result<()> {
    let ini = Ini::parse(
        b"
[Probe]
Measure=Ping
DestAddress=127.0.0.1
UpdateRate=5
Timeout=1000
TimeoutValue=777
FinishAction=[!SetVariable Done 1]
[Legacy]
Measure=Plugin
Plugin=PingPlugin.dll
DestAddress=127.0.0.1
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    measures.permissions.allow_web = false;
    assert!(measures.pings().is_empty());
    measures.permissions.allow_web = true;
    let jobs = measures.pings();
    assert_eq!(jobs.len(), 2);
    let (name, job) = jobs.into_iter().find(|(name, _)| name == "probe").unwrap();
    let updates = measures.receive_ping(
        &ini,
        &name,
        &job,
        PingResult {
            value: 8.,
            finish: true,
        },
    )?;
    assert_eq!(updates.len(), 1);
    assert_eq!(measures.values["probe"].value, 8.);
    assert_eq!(updates[0].actions, ["[!SetVariable Done 1]"]);
    assert!(
        measures
            .receive_ping(
                &ini,
                &name,
                &job,
                PingResult {
                    value: 8.,
                    finish: true
                }
            )?
            .is_empty()
    );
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
    std::thread::sleep(std::time::Duration::from_millis(20));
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
    std::thread::sleep(std::time::Duration::from_millis(20));
    measures.update(&ini, clock, None)?;
    assert!(measures.values["counter"].value > 0.);
    Ok(())
}

#[test]
fn runtime_services_share_only_within_the_same_session() {
    use std::rc::Rc;
    let live = RuntimeServices::default();
    let reload = live.clone();
    let check = RuntimeServices::default();
    assert!(Rc::ptr_eq(&live.cpu, &reload.cpu));
    assert!(Rc::ptr_eq(&live.usage, &reload.usage));
    assert!(Rc::ptr_eq(&live.media, &reload.media));
    assert!(!Rc::ptr_eq(&live.cpu, &check.cpu));
    assert!(!Rc::ptr_eq(&live.usage, &check.usage));
    assert!(!Rc::ptr_eq(&live.media, &check.media));
    let owner = Rc::downgrade(&live.media);
    drop((live, reload));
    assert!(owner.upgrade().is_none());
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

#[test]
fn run_command_gates_launch_reports_states_and_captures_output() -> Result<()> {
    let ini = Ini::parse(
        b"
[Runner]
Measure=RunCommand
Parameter=echo hello
FinishAction=[!SetVariable Done 1]
[Legacy]
Measure=Plugin
Plugin=RunCommand.dll
Program=
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    measures.update(&ini, clock, None)?;
    assert_eq!(measures.values["runner"].value, -1.);
    assert_eq!(measures.values["legacy"].value, -1.);

    let updates = measures.run_command(&ini, "runner", "Run")?.unwrap();
    assert_eq!(measures.values["runner"].value, 103.);
    assert_eq!(updates.len(), 1);
    assert!(measures.runs().is_empty());

    measures.permissions.allow_launch = true;
    measures.run_command(&ini, "runner", "Close")?;
    assert_eq!(measures.values["runner"].value, 102.);
    measures.run_command(&ini, "runner", "Kill")?;
    assert_eq!(measures.values["runner"].value, 102.);
    measures.run_command(&ini, "runner", "Bogus")?;
    assert_eq!(measures.values["runner"].value, 100.);

    measures.run_command(&ini, "runner", "Run")?;
    assert_eq!(measures.values["runner"].value, 0.);
    measures.run_command(&ini, "runner", "Run")?;
    assert_eq!(measures.values["runner"].value, 101.);

    let (name, job) = measures.runs().pop().unwrap();
    assert_eq!(name, "runner");
    let result = job.run();
    assert_eq!(result.value, 1.);
    assert!(result.finish);
    assert_eq!(result.output, "hello\n");
    let updates = measures.receive_run(&ini, "runner", &job, result)?;
    assert_eq!(measures.values["runner"].value, 1.);
    assert_eq!(measures.values["runner"].text.as_deref(), Some("hello\n"));
    assert_eq!(updates.len(), 1);
    assert_eq!(updates[0].actions, ["[!SetVariable Done 1]"]);
    assert!(
        measures
            .receive_run(
                &ini,
                "runner",
                &job,
                RunResult {
                    value: 1.,
                    output: String::new(),
                    finish: true,
                }
            )?
            .is_empty()
    );
    Ok(())
}

#[test]
fn run_command_writes_output_file_and_uses_skin_folder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir(dir.path().join("sub"))?;
    let path = dir.path().join("Test.ini");
    std::fs::write(
        &path,
        "
[Runner]
Measure=RunCommand
Parameter=echo hello
OutputFile=out.txt
OutputType=UTF16
[Utf8]
Measure=RunCommand
Program=cmd.exe /C
Parameter=echo hello
OutputFile=out8.txt
OutputType=UTF-8
[Ansi]
Measure=RunCommand
Program=cmd.exe /C
Parameter=echo hello
OutputFile=out.ansi
OutputType=ANSI
[Folder]
Measure=RunCommand
Program=cmd.exe /C
Parameter=cd
OutputFile=dir.txt
OutputType=ANSI
StartInFolder=sub
",
    )?;
    let ini = Ini::load(&path, None)?;
    let mut measures = Measures::parse(&ini)?;
    measures.permissions.allow_launch = true;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    for name in ["runner", "utf8", "ansi", "folder"] {
        measures.run_command(&ini, name, "Run")?;
        let (_, job) = measures
            .runs()
            .into_iter()
            .find(|(n, _)| n == name)
            .unwrap();
        let result = job.run();
        assert_eq!(result.value, 1., "{name}");
        measures.receive_run(&ini, name, &job, result)?;
    }
    let utf16 = std::fs::read(dir.path().join("out.txt"))?;
    assert_eq!(
        utf16,
        [
            &[0xff, 0xfe][..],
            &[
                b'h', 0, b'e', 0, b'l', 0, b'l', 0, b'o', 0, b'\r', 0, b'\n', 0
            ][..]
        ]
        .concat()
    );
    let utf8 = std::fs::read(dir.path().join("out8.txt"))?;
    assert_eq!(utf8, [&[0xef, 0xbb, 0xbf][..], b"hello\r\n"].concat());
    assert_eq!(std::fs::read(dir.path().join("out.ansi"))?, b"hello\r\n");
    let cwd = std::fs::read_to_string(dir.path().join("dir.txt"))?;
    assert!(
        cwd.trim_end().to_ascii_lowercase().ends_with("\\sub"),
        "cwd={cwd:?}"
    );
    Ok(())
}

#[test]
fn run_command_times_out_and_can_be_killed_while_running() -> Result<()> {
    let ini = Ini::parse(
        b"
[Runner]
Measure=RunCommand
Program=cmd.exe /C
Parameter=ping -n 10 127.0.0.1 >nul
OutputType=ANSI
Timeout=250
[Killed]
Measure=RunCommand
Program=cmd.exe /C
Parameter=ping -n 10 127.0.0.1 >nul
OutputType=ANSI
",
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.permissions.allow_launch = true;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;

    measures.run_command(&ini, "runner", "Run")?;
    let (_, job) = measures.runs().pop().unwrap();
    let start = std::time::Instant::now();
    let result = job.run();
    assert_eq!(result.value, 1.);
    assert!(result.finish);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(3),
        "timeout took {:?}",
        start.elapsed()
    );
    measures.receive_run(&ini, "runner", &job, result)?;

    measures.run_command(&ini, "killed", "Run")?;
    let (_, job) = measures
        .runs()
        .into_iter()
        .find(|(name, _)| name == "killed")
        .unwrap();
    let worker = job.clone();
    let handle = std::thread::spawn(move || worker.run());
    let start = std::time::Instant::now();
    while !job.started() && start.elapsed() < std::time::Duration::from_secs(2) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(job.started(), "process did not start");
    measures.run_command(&ini, "killed", "Kill")?;
    let result = handle.join().unwrap();
    assert_eq!(result.value, 1.);
    assert!(start.elapsed() < std::time::Duration::from_secs(3));
    measures.receive_run(&ini, "killed", &job, result)?;
    Ok(())
}

mod rainmeter_window {
    use anyhow::Result;
    use windows::{
        Win32::{
            Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
            System::LibraryLoader::GetModuleHandleW,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SW_HIDE, SW_SHOWNA,
                ShowWindow, UnregisterClassW, WNDCLASSW, WS_POPUP,
            },
        },
        core::PCWSTR,
    };

    pub(super) struct RainmeterWindow {
        hwnd: HWND,
        instance: HINSTANCE,
        class: Vec<u16>,
        registered: bool,
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // SAFETY: unhandled messages are forwarded for a live window created by this test.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    impl RainmeterWindow {
        pub(super) fn create(title: &str) -> Result<Self> {
            let class: Vec<u16> = "RainmeterMeterWindow\0".encode_utf16().collect();
            let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
            // SAFETY: requests the module handle for the current executable.
            let module = unsafe { GetModuleHandleW(PCWSTR::null())? };
            let instance = HINSTANCE::from(module);
            let window_class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            // SAFETY: the class name and window procedure remain valid for the process lifetime.
            let atom = unsafe { RegisterClassW(&window_class) };
            // SAFETY: the class is registered and the window is destroyed in `Drop`.
            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    PCWSTR(class.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    Some(instance),
                    None,
                )?
            };
            Ok(Self {
                hwnd,
                instance,
                class,
                registered: atom != 0,
            })
        }

        pub(super) fn show(&self) {
            // SAFETY: hwnd is a live window created by this test.
            let _ = unsafe { ShowWindow(self.hwnd, SW_SHOWNA) };
        }

        pub(super) fn hide(&self) {
            // SAFETY: hwnd is a live window created by this test.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    impl Drop for RainmeterWindow {
        fn drop(&mut self) {
            // SAFETY: this test owns the window and class created in `create`.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                if self.registered {
                    let _ = UnregisterClassW(PCWSTR(self.class.as_ptr()), Some(self.instance));
                }
            }
        }
    }
}
