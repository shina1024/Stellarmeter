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
