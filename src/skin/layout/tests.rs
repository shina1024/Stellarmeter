use super::*;
use crate::{ini::Ini, measure::Clock};
use chrono::{Local, Locale};
use std::path::Path;

fn clock() -> Clock {
    Clock {
        now: Local::now(),
        locale: Locale::en_US,
    }
}

fn skin(raw: &str) -> Result<Skin> {
    let ini = Ini::parse(format!("[Rainmeter]\nAccurateText=1\n{raw}").as_bytes())?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(clock())?;
    Ok(skin)
}

fn measure(_: &Label, text: &str, _: Option<f32>) -> Result<(f32, f32)> {
    Ok((text.chars().count() as f32 * 10., 15.))
}

#[test]
fn follows_measured_anchor_and_hidden_extent_without_drift() -> Result<()> {
    let mut skin = skin(
        "DynamicWindowSize=1\n[A]\nMeter=String\nX=48\nY=22\nText=ABCD\nStringAlign=CenterCenter\n[B]\nMeter=String\nX=2R\nY=3r\nText=12",
    )?;
    assert!(skin.reflow(measure)?);
    let a = &skin.layers[0].meter;
    assert_eq!((a.x, a.y, a.w, a.h), (28., 15., 40., 15.));
    let b = &skin.layers[1].meter;
    assert_eq!((b.x, b.y, skin.width, skin.height), (90., 25., 110., 40.));
    assert!(!skin.reflow(|_, _, _| unreachable!())?);
    skin.execute("!HideMeter A", "b", clock())?;
    assert!(skin.reflow(|_, _, _| unreachable!())?);
    assert_eq!((skin.layers[1].meter.x, skin.width), (50., 70.));
    Ok(())
}

#[test]
fn resize_after_update_respects_each_fixed_dimension() -> Result<()> {
    for (opts, expected) in [
        ("", (20., 15.)),
        ("DynamicWindowSize=1", (50., 35.)),
        ("DynamicWindowSize=1\nSkinWidth=30", (30., 35.)),
        ("DynamicWindowSize=1\nSkinHeight=22", (50., 22.)),
    ] {
        let mut skin = skin(&format!("{opts}\n[A]\nMeter=String\nText=AB"))?;
        skin.reflow(measure)?;
        skin.execute(
            "[!SetOption A Text ABCDE][!SetOption A Y 20][!UpdateMeter A][!Redraw]",
            "a",
            clock(),
        )?;
        skin.reflow(measure)?;
        assert_eq!((skin.width, skin.height), expected);
        assert_eq!(skin.layers[0].meter.w, 50.);
    }
    Ok(())
}

#[test]
fn auto_wrap_limits_only_apply_to_omitted_axes() -> Result<()> {
    let mut skin = skin(
        "[A]\nMeter=String\nText=ABCD\nClipString=2\nClipStringW=12\nClipStringH=29\n[B]\nMeter=String\nText=ABC\nClipString=2\nClipStringW=12\nW=30\nY=1R\n[C]\nMeter=String\nX=55\nY=90\nH=12\nText=DEF\nStringAlign=RightBottom",
    )?;
    skin.reflow(|_, text, width| {
        let expected = match text {
            "ABCD" => Some(12.),
            "ABC" => Some(30.),
            "DEF" => None,
            _ => unreachable!(),
        };
        assert_eq!(width, expected);
        Ok((40., 45.))
    })?;
    let a = &skin.layers[0].meter;
    assert_eq!((a.w, a.h), (12., 29.));
    let b = &skin.layers[1].meter;
    assert_eq!((b.w, b.h, b.y), (30., 45., 30.));
    let c = &skin.layers[2].meter;
    assert_eq!((c.x, c.y, c.h), (15., 78., 12.));
    Ok(())
}

#[test]
fn rejects_invalid_explicit_dimensions() {
    for raw in [
        "[A]\nMeter=String\nH=-14",
        "[A]\nMeter=String\nW=0",
        "[A]\nMeter=Bar\nH=10",
        "SkinWidth=50000\n[A]\nMeter=String",
    ] {
        assert!(skin(raw).is_err());
    }
}

#[test]
fn padding_affects_total_bounds_and_keeps_inner_wrap_width() -> Result<()> {
    let mut skin = skin(
        "BackgroundMode=2\nBackgroundMargins=20,0,7,4\nSolidColor=113355\nSolidColor2=56789ABC\nGradientAngle=-45\n[A]\nMeter=String\nText=abc\nPadding=(Max(2,4)),1,6,3\nClipString=2\nW=25\n[B]\nMeter=String\nText=cd\nY=2R\nPadding=2,3,4,5",
    )?;
    skin.reflow(|label, text, width| {
        assert_eq!(width, if text == "abc" { Some(25.) } else { None });
        measure(label, text, width)
    })?;
    let a = &skin.layers[0].meter;
    assert_eq!(a.content_size(), (25., 15.));
    assert_eq!((a.w, a.h), (35., 19.));
    let b = &skin.layers[1].meter;
    assert_eq!((b.w, b.y, b.h), (26., 21., 23.));
    assert_eq!((skin.width, skin.height), (42., 48.));
    assert_eq!(skin.fill.start, 0x113355ff);
    assert_eq!(skin.fill.end, 0x56789abc);
    assert_eq!(skin.fill.angle, 315.);
    Ok(())
}

#[test]
fn malformed_margin_and_padding_options_report_errors() {
    for raw in [
        "BackgroundMode=3\nBackgroundMargins=0,0,0\n[A]\nMeter=String",
        "[A]\nMeter=String\nPadding=0,-1,2,3",
        "[A]\nMeter=Image\nW=30\nH=20\nSolidColor=123456\nPadding=1,2,3,4,5",
    ] {
        assert!(skin(raw).is_err());
    }
}

#[test]
fn measured_sections_resolve_in_formulas_text_and_actions_before_the_next_tick() -> Result<()> {
    let mut skin = skin(
        r#"
DynamicWindowSize=1
[A]
Meter=String
X=50
Y=10
Text=ABCD
StringAlign=Center
Padding=2,1,2,1
[B]
Meter=String
X=([A:XW]+4)
Y=[A:Y]
Text=[A:W] by [A:H]
DynamicVariables=1
[Width]
Measure=Calc
Formula=[A:W]
DynamicVariables=1
"#,
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["a"], [28, 10, 44, 17]);
    assert_eq!(skin.layers[1].meter.x, 76.);
    assert_eq!(skin.layers[1].text, "44 by 17");
    skin.execute("[!SetOption A Text ABCDEF][!Update]", "a", clock())?;
    skin.reflow(measure)?;
    assert_eq!(skin.layers[1].meter.x, 86.);
    assert_eq!(skin.layers[1].text, "64 by 17");
    skin.execute(
        "[!SetVariable Edge [A:XW]][!UpdateMeasure Width]",
        "b",
        clock(),
    )?;
    assert_eq!(skin.ini.section("variables")?["edge"], "82");
    assert_eq!(skin.measures.values["width"].value, 64.);
    skin.execute("[!HideMeter A][!UpdateMeter B][!Redraw]", "b", clock())?;
    assert_eq!(skin.layers[1].text, "0 by 0");
    Ok(())
}

#[test]
fn fixed_size_can_be_referenced_by_initial_meter_options() -> Result<()> {
    let mut skin = skin(
        "SkinWidth=300\nSkinHeight=75\n[A]\nMeter=String\nDynamicVariables=1\nX=(#CURRENTCONFIGWIDTH#/2)\nY=([$SkinH]-10)\nW=[$SkinW]\nStringAlign=CenterBottom\nText=Title",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["a"], [0, 50, 300, 15]);
    Ok(())
}
#[test]
fn legacy_text_truncates_auto_dimensions_after_adding_horizontal_margins() -> Result<()> {
    let ini = Ini::parse(b"[Rainmeter]\n[A]\nMeter=String\nFontSize=12\nText=A\n[B]\nMeter=Image\nX=1R\nY=1R\nW=2\nH=2")?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(clock())?;
    skin.reflow(|_, _, _| Ok((24.5, 18.7)))?;
    assert_eq!(skin.ini.meters["a"], [0, 0, 29, 18]);
    assert_eq!(skin.ini.meters["b"], [30, 19, 2, 2]);
    Ok(())
}
