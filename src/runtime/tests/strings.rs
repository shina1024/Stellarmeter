use super::*;
use crate::ini::Ini;

#[test]
fn world_clock_restyles_the_active_mode_and_the_seconds_after_clicks() -> Result<()> {
    let mut skin = Skin::load(Path::new("examples/WorldClock.ini"))?;
    skin.tick(morning())?;
    for (button, expected, mode, tail) in [
        ("select12", "06:00:00 AM", "12h", ":00 AM"),
        ("select24", "06:00:00", "24h", ":00"),
    ] {
        let command = layer(&skin, button).section.options["leftmouseupaction"].clone();
        assert!(skin.execute(&command, button, morning())?.redraw);
        for (name, text, highlighted) in [
            ("timedisplay", expected, tail),
            ("displaymode", "24h   /   12h", mode),
        ] {
            let layer = layer(&skin, name);
            assert_eq!(layer.text, text);
            let crate::meter::Kind::String(label) = &layer.meter.kind else {
                panic!("expected a string meter");
            };
            let span = label
                .inline
                .spans
                .iter()
                .find(|span| span.style.color == Some(0x80e6caff))
                .unwrap();
            assert_eq!(&text[span.range.clone()], highlighted);
            if name == "timedisplay" {
                assert_eq!(span.style.size, Some(28.));
            } else {
                assert_eq!(span.style.weight, Some(700));
            }
        }
    }
    Ok(())
}

fn init(raw: &str) -> Result<Skin> {
    let mut skin = Skin::from_ini(Ini::parse(raw.as_bytes())?, Path::new("."))?;
    skin.tick(morning())?;
    Ok(skin)
}

#[test]
fn substitute_accepts_ini_stripped_pairs_and_literal_quotes() -> Result<()> {
    let skin = init(
        r##"[Rainmeter]
[Variables]
CommonSubstitute="&#039;":"'","&amp;":"&"
[Location]
Measure=String
String=O&#039;Neil &amp; sons
Substitute=#CommonSubstitute#
[Change]
Measure=String
String=New \"text\"
RegExpSubstitute=1
Substitute="New":"Edit","\x5C\x22":"""
[Label]
Meter=String
MeasureName=Location
MeasureName2=Change
Text=%1 / %2"##,
    )?;
    assert_eq!(layer(&skin, "label").text, r#"O'Neil & sons / Edit "text""#);
    Ok(())
}

#[test]
fn invalid_substitute_falls_back_without_failing_the_skin() -> Result<()> {
    let skin = init(
        r#"[Rainmeter]
[BadSyntax]
Measure=String
String=abc
Substitute="a":"b","broken
[BadRegex]
Measure=String
String=a[b[
RegExpSubstitute=1
Substitute="[":"x"
[BadNumberFormat]
Measure=String
String=1
NumberConversionFormat=Bogus
[Label]
Meter=String
MeasureName=BadSyntax
MeasureName2=BadRegex
Text=%1 / %2"#,
    )?;
    assert_eq!(layer(&skin, "label").text, "abc / axbx");
    let entries = crate::debug::test_log_entries();
    assert!(entries.iter().any(|(source, message)| {
        source == "badsyntax" && message == r#"Measure: Invalid Substitute="a":"b","broken"#
    }));
    assert!(
        entries.iter().any(|(source, message)| {
            source == "badregex" && message.starts_with("Substitute: ")
        })
    );
    assert!(entries.iter().any(|(source, message)| {
        source == "badnumberformat" && message == "Measure: Invalid NumberConversionFormat=Bogus"
    }));
    Ok(())
}

#[test]
fn decimal_places_follow_numeric_formulas_and_shapes_stay_antialiased_after_updates() -> Result<()>
{
    let mut skin = init(
        "[Rainmeter]\n[Variables]\nMode=2\n[Amount]\nMeasure=Calc\nFormula=3\nMaxValue=8\n[Label]\nMeter=String\nMeasureName=Amount\nPercentual=(#Mode# - 0)\nNumOfDecimals=(#Mode# + 1)\nDynamicVariables=-1\n[Dot]\nMeter=Shape\nShape=Ellipse 5,5,4\nAntiAlias=(#Mode# > 0)\nDynamicVariables=(1)",
    )?;
    let smooth = |skin: &Skin| matches!(&layer(skin,"dot").meter.kind, crate::meter::Kind::Shape(d) if d.anti_alias);
    assert_eq!(layer(&skin, "label").text, "37.500");
    assert!(smooth(&skin));
    skin.execute("[!SetVariable Mode 0][!UpdateMeter *]", "label", morning())?;
    assert_eq!(layer(&skin, "label").text, "3.0");
    assert!(smooth(&skin));
    Ok(())
}

#[test]
fn formatted_timestamp_recovers_when_its_source_becomes_available() -> Result<()> {
    let mut skin = init(
        "[Rainmeter]\n[Source]\nMeasure=String\nString=pending\n[Clock]\nMeasure=Time\nTimeStamp=[Source]\nTimeStampFormat=%Y-%m-%d %T\nFormat=%H:%M:%S\nDynamicVariables=1\n[Label]\nMeter=String\nMeasureName=Clock",
    )?;
    assert_eq!(skin.measures.values["clock"].timestamp, Some(0));
    skin.execute(
        r#"[!SetOption Source String "2024-02-29 08:31:45"][!Update]"#,
        "label",
        morning(),
    )?;
    assert_eq!(layer(&skin, "label").text, "08:31:45");
    Ok(())
}

#[test]
fn string_measure_keeps_its_numeric_prefix_before_regex_replacement() -> Result<()> {
    let mut skin = init(
        r#"
[Rainmeter]
Update=-1
[Variables]
Rate=25
[Speed]
Measure=String
String=#Rate# ms
RegExpSubstitute=1
Substitute="(\d+) ms":"latency \1"
InvertMeasure=1
DynamicVariables=1
[Seconds]
Measure=Calc
Formula=Speed / 1000
[Output]
Meter=String
MeasureName=Speed
MeasureName2=Seconds
Text=%1 (%2s)
NumOfDecimals=3
"#,
    )?;
    assert_eq!(layer(&skin, "output").text, "latency 25 (-0.024s)");
    skin.execute("[!SetVariable Rate 330][!Update]", "output", morning())?;
    assert_eq!(layer(&skin, "output").text, "latency 330 (-0.329s)");
    Ok(())
}

#[test]
fn uptime_uses_absolute_seconds_and_rolls_days_into_hours_unless_shown() -> Result<()> {
    let mut skin = init(
        r#"
[Rainmeter]
Update=-1
[Delta]
Measure=Calc
Formula=-90065.875
[Timer]
Measure=Uptime
SecondsValue=[Delta]
DynamicVariables=1
[Value]
Meter=String
MeasureName=Timer
"#,
    )?;
    assert_eq!(layer(&skin, "value").text, "1d 1:01");
    assert_eq!(skin.measures.values["timer"].value, 90065.);
    skin.execute(
        "[!SetOption Timer Format \"%3!02i!:%2!02i!:%1!03i! %%\"][!Update]",
        "value",
        morning(),
    )?;
    assert_eq!(layer(&skin, "value").text, "25:01:005 %");
    skin.execute(
        "[!SetOption Timer AddDaysToHours 0][!Update]",
        "value",
        morning(),
    )?;
    assert_eq!(layer(&skin, "value").text, "01:01:005 %");
    Ok(())
}

#[test]
fn uptime_without_override_reads_the_system_counter_and_locale_is_available() -> Result<()> {
    let skin = init(
        "[Rainmeter]\n[U]\nMeasure=UpTime\n[Input]\nMeasure=String\nString=123 W\nNumberConversionFormat=Locale\n[Label]\nMeter=String\nMeasureName=U",
    )?;
    assert!(skin.measures.values["u"].value > 0.);
    assert_eq!(skin.measures.values["input"].value, 123.);
    assert!(layer(&skin, "label").text.contains("d "));
    Ok(())
}

#[test]
fn uptime_supports_windows_integer_formats_and_literal_escapes() -> Result<()> {
    for (format, expected) in [
        ("%1!+05i!|%1!-5i!|%1! 5i!", "+0015|15   |   15"),
        ("%1!#05X!|%1!#o!|%1!08x!", "0X00F|017|0000000f"),
        ("%1!5.3u!|%1!#6.4o!|%1!+08.4i!", "  015|  0017|   +0015"),
        ("A%2!.0i!B%b%!.%.%%", "AB !..%"),
        ("%1!*i!|%1!li!|%1!hu!", "              0|15|15"),
        ("%2!*.*i!", "00000000000000000000000001"),
        ("%3!i! %%4%0ignored", "2 %4"),
    ] {
        let skin = init(&format!(
            "[Rainmeter]\n[U]\nMeasure=Uptime\nSecondsValue=93615\nFormat={format}\n[Label]\nMeter=String\nMeasureName=U"
        ))?;
        assert_eq!(
            skin.measures.values["u"].text.as_deref(),
            Some(expected),
            "{format}"
        );
    }
    Ok(())
}

#[test]
fn uptime_invalid_formats_load_and_fall_back_like_rainmeter() -> Result<()> {
    for (format, expected) in [
        ("%5", ""),
        ("%6", ""),
        ("%7", ""),
        ("%10!i!", ""),
        ("%1!.+5i!", "+5i"),
        ("%1!10f!", "f"),
        ("%2!i", ""),
        ("%4!*d!", ""),
        ("%3!*.*u!", ""),
        ("%1!s!", ""),
        ("%2!s!", "(null)"),
        ("%1!n!", "n"),
        ("%1", ""),
        ("%2", "(null)"),
        ("A%0B", "A"),
        ("A%", ""),
        ("A%qB", "AqB"),
        ("%1!4096i!", ""),
    ] {
        let skin = init(&format!(
            "[Rainmeter]\n[U]\nMeasure=Uptime\nSecondsValue=93615\nFormat={format}\n[Label]\nMeter=String\nMeasureName=U"
        ))?;
        assert_eq!(
            skin.measures.values["u"].text.as_deref(),
            Some(expected),
            "{format}"
        );
    }
    Ok(())
}

#[test]
fn uptime_large_width_precision_and_char_formats_match_rainmeter() -> Result<()> {
    let wide = init(
        "[Rainmeter]\n[U]\nMeasure=Uptime\nSecondsValue=93615\nFormat=%1!4095i!\n[Label]\nMeter=String\nMeasureName=U",
    )?;
    let text = wide.measures.values["u"].text.as_deref().unwrap();
    assert_eq!(text.len(), 4095);
    assert!(text.ends_with("15"));
    assert_eq!(text.chars().filter(|&c| c == ' ').count(), 4093);

    let precision = init(
        "[Rainmeter]\n[U]\nMeasure=Uptime\nSecondsValue=93615\nFormat=%1!.999x!\n[Label]\nMeter=String\nMeasureName=U",
    )?;
    let text = precision.measures.values["u"].text.as_deref().unwrap();
    assert_eq!(text.len(), 512);
    assert!(text.ends_with('f'));
    assert_eq!(text.chars().filter(|&c| c == '0').count(), 511);

    let char = init(
        "[Rainmeter]\n[U]\nMeasure=Uptime\nSecondsValue=93615\nFormat=%1!10c!\n[Label]\nMeter=String\nMeasureName=U",
    )?;
    let text = char.measures.values["u"].text.as_deref().unwrap();
    assert_eq!(text.chars().count(), 10);
    assert!(text.starts_with("         "));
    assert!(text.ends_with('\u{000F}'));
    Ok(())
}
