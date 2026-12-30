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
fn date_highlight_waits_for_a_valid_dynamic_meter_index() -> Result<()> {
    let mut skin = skin(
        r#"
[Index]
Measure=Calc
Formula=-6
[Day1]
Meter=Image
X=32
Y=48
W=16
H=16
[Highlight]
Meter=Shape
DynamicVariables=1
X=([Day[&Index]:X]+8)
Y=([Day[&Index]:Y])
Shape=Rectangle ([Day[&Index]:X]),([Day[&Index]:Y]),16,16
Hidden=1
"#,
    )?;
    assert_eq!(&skin.ini.meters["highlight"][..2], &[0, 0]);
    skin.execute(
        "[!SetOption Index Formula 1][!Update]",
        "highlight",
        clock(),
    )?;
    assert_eq!(&skin.ini.meters["highlight"][..2], &[40, 48]);
    Ok(())
}

#[test]
fn nested_and_deferred_variables_size_both_window_and_meters() -> Result<()> {
    let skin = skin(
        r#"
SkinWidth=#PanelWidth#
SkinHeight=#PanelHeight#
OnRefreshAction=[!SetVariable Seen [#Toggle]]
[Variables]
GpuIndex=2
GPU2_Count=3
Toggle=1
PanelWidth=(10 + [#GPU[#GpuIndex]_Count]*30)
PanelHeight=(120 - [#*Toggle*]*12)
[Face]
Meter=Shape
Shape=Rectangle 0,0,#PanelWidth#,#PanelHeight# | StrokeWidth 0
"#,
    )?;
    assert_eq!((skin.width, skin.height), (100., 108.));
    assert_eq!(skin.layers[0].bounds(), [0, 0, 100, 108]);
    assert_eq!(
        skin.config["onrefreshaction"],
        "[!SetVariable Seen [#Toggle]]"
    );
    Ok(())
}

#[test]
fn empty_image_anchors_relative_meters_without_adding_pixels() -> Result<()> {
    let skin = skin("[Anchor]\nMeter=Image\nX=8\nY=5\n[Box]\nMeter=Image\nX=2R\nY=3R\nW=6\nH=4")?;
    assert_eq!(skin.layers[0].bounds(), [8, 5, 0, 0]);
    assert_eq!(skin.layers[1].bounds(), [10, 8, 6, 4]);
    assert_eq!((skin.width, skin.height), (16., 12.));
    Ok(())
}

#[test]
fn shape_reads_its_current_size_on_initial_load_and_resize() -> Result<()> {
    let mut skin = skin(
        "[Panel]\nMeter=Shape\nW=20\nH=14\nDynamicVariables=1\nShape=Rectangle 0,0,[&[#CURRENTSECTION]:W],([Panel:H]-4) | StrokeWidth 0 | Offset 2,3,0,0",
    )?;
    let size = |skin: &Skin| {
        let Kind::Shape(drawing) = &skin.layers[0].meter.kind else {
            panic!("expected Shape")
        };
        (drawing.width, drawing.height)
    };
    assert_eq!(size(&skin), (22., 13.));
    skin.execute(
        "[!SetOption Panel H 30][!UpdateMeter Panel]",
        "panel",
        clock(),
    )?;
    assert_eq!(size(&skin), (22., 29.));
    Ok(())
}

#[test]
fn negative_padding_shifts_content_and_reduces_relative_extent() -> Result<()> {
    let mut skin = skin(
        "[Title]\nMeter=String\nText=hello\nPadding=-2,-3,0,-1\n[After]\nMeter=Image\nX=R\nY=R",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.layers[0].meter.content_size(), (50., 15.));
    assert_eq!(skin.layers[1].bounds(), [48, 11, 0, 0]);
    Ok(())
}

#[test]
fn dynamic_text_can_wait_for_a_later_meter_to_supply_width() -> Result<()> {
    let skin = skin(
        "[Label]\nMeter=String\nW=([Frame:W]-6)\nH=18\nX=[Frame:X]+1\nDynamicVariables=1\n[Frame]\nMeter=Image\nX=10\nW=80\nH=16",
    )?;
    assert_eq!(skin.layers[0].bounds(), [10, 0, 74, 18]);
    Ok(())
}

#[test]
fn a_script_sized_bar_uses_the_matrix_after_the_first_measure_update() -> Result<()> {
    let mut skin = skin(
        "[Matrix]\nMeasure=String\nString=1;0;0;1;12;14\n[Level]\nMeasure=Calc\nFormula=0.25\n[Bar]\nMeter=Bar\nMeasureName=Level\nTransformationMatrix=[Matrix]",
    )?;
    assert_eq!(skin.layers[0].meter.matrix.tx, 12.);
    skin.execute(
        "[!SetOption Bar W 8][!SetOption Bar H 20][!UpdateMeter Bar]",
        "bar",
        clock(),
    )?;
    assert_eq!(skin.layers[0].bounds(), [0, 0, 8, 20]);
    assert_eq!(skin.layers[0].fraction, 0.25);
    Ok(())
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
fn edit_fields_measure_blank_lines_without_changing_the_display_text() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Edit.ini");
    std::fs::write(
        &path,
        "[Rainmeter]\nAccurateText=1\n[Empty]\nMeter=TextEdit\n[Hint]\nMeter=TextEdit\nPlaceholderText=Hello\n[End]\nMeter=TextEdit\nMultiLine=1\nInitialText=Line#CRLF#\n[Clip]\nMeter=TextEdit\nW=80\nMultiLine=1\nClipString=1\nInitialText=Fixed",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.tick(clock())?;
    skin.reflow(|_, text, wrap| {
        assert!(wrap.is_none());
        assert!(
            matches!(text, "." | "Hello" | "Line\n." | "Line\r\n." | "Fixed"),
            "{text:?}"
        );
        Ok((10., 15.))
    })?;
    assert!(skin.layers[0].text.is_empty());
    assert_eq!(skin.layers[1].text, "Hello");
    assert!(skin.layers[2].text.ends_with('\n'));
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
fn meter_numbers_use_rainmeter_defaults_instead_of_failing_the_skin() -> Result<()> {
    let skin = skin("[A]\nMeter=String\nText=AB\nX=(1+\nY= (1+1)\nW=2abc\nH=10\n")?;
    assert_eq!(skin.layers[0].bounds(), [0, 2, 2, 10]);
    Ok(())
}

#[test]
fn drag_margins_inset_or_mirror_the_window_like_rainmeter() -> Result<()> {
    let full = skin("[A]\nMeter=String\nText=AB\nW=50\nH=30")?;
    assert_eq!(full.drag_margins, [0; 4]);
    assert_eq!(full.drag_area(), [0., 0., 50., 30.]);

    let inset =
        skin("DragMargins=5,6,10,4\nSkinWidth=50\nSkinHeight=30\n[A]\nMeter=String\nText=AB")?;
    assert_eq!(inset.drag_margins, [5, 6, 10, 4]);
    assert_eq!(inset.drag_area(), [5., 6., 35., 20.]);

    let mirrored =
        skin("DragMargins=0,0,-10,-8\nSkinWidth=50\nSkinHeight=30\n[A]\nMeter=String\nText=AB")?;
    assert_eq!(mirrored.drag_area(), [0., 0., 10., 8.]);

    let empty =
        skin("DragMargins=30,0,20,0\nSkinWidth=50\nSkinHeight=30\n[A]\nMeter=String\nText=AB")?;
    assert_eq!(empty.drag_area(), [30., 0., 0., 30.]);

    let missing = Ini::parse(b"[Rainmeter]\nDragMargins=1,2,3\n[A]\nMeter=String\n")?;
    let missing = Skin::from_ini(missing, Path::new("."))?;
    assert_eq!(missing.drag_margins, [1, 2, 3, 0]);
    Ok(())
}

#[test]
fn solid_background_bevel_is_parsed_only_for_solid_mode() -> Result<()> {
    let solid = skin(
        "BackgroundMode=2\nSolidColor=102030\nBevelType=2\nBevelColor=112233\nBevelColor2=445566\n\
         [A]\nMeter=String\nText=AB",
    )?;
    let bevel = solid.bevel.expect("solid bevel");
    assert_eq!(bevel.colors(), (0x445566ff, 0x112233ff));

    let image = skin("BevelType=1\n[A]\nMeter=String\nText=AB")?;
    assert_eq!(image.bevel, None);
    Ok(())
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
fn margins_and_padding_match_rainmeter_parse_rect() -> Result<()> {
    let background = skin("BackgroundMode=3\nBackgroundMargins=0,0,0\n[A]\nMeter=String")?;
    assert_eq!(background.margins, Some([0, 0, 0, 0]));

    let negative = skin("[A]\nMeter=String\nPadding=0,-20000,2,3")?;
    assert_eq!(negative.layers[0].meter.padding, [0., -20000., 2., 3.]);

    let extra = skin("[A]\nMeter=Image\nW=30\nH=20\nSolidColor=123456\nPadding=1,2,3,4,5")?;
    assert_eq!(extra.layers[0].meter.padding, [1., 2., 3., 4.]);
    Ok(())
}

#[test]
fn forced_meter_update_publishes_measured_bounds_before_actions_without_redrawing() -> Result<()> {
    let mut skin = skin(
        "[A]\nMeter=String\nX=50\nStringAlign=Center\nText=ABCD\nPadding=2,1,2,1\nOnUpdateAction=[!SetVariable Seen [A:W]]\n[B]\nMeter=String\nText=[A:XW]\nDynamicVariables=1",
    )?;
    skin.reflow(measure)?;
    let effects = skin.execute_measured(
        "[!SetOption A Text ABCDEF][!UpdateMeter A][!SetVariable Edge [A:XW]][!UpdateMeter B]",
        "a",
        clock(),
        Some(&|label, text, wrap, _| measure(label, text, wrap)),
    )?;
    assert!(!effects.redraw);
    assert_eq!(skin.ini.variable("seen"), Some("64"));
    assert_eq!(skin.ini.variable("edge"), Some("82"));
    assert_eq!(skin.layers[1].text, "82");
    assert_eq!(skin.ini.meters["a"], [18, 0, 64, 17]);
    skin.reflow(|_, _, _| unreachable!("label was measured during update"))?;
    Ok(())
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

#[test]
fn containers_keep_relative_placement_and_auto_size_in_their_own_scope() -> Result<()> {
    let mut skin = skin(
        "DynamicWindowSize=1\n[Panel]\nMeter=Image\nX=20\nY=8\nW=120\nH=60\n[First]\nMeter=Image\nContainer=PANEL\nX=6R\nY=2R\nW=30\nH=20\n[Outside]\nMeter=Image\nX=4R\nY=5r\nW=20\nH=10\n[Second]\nMeter=Image\nContainer=Panel\nX=5R\nY=7r\nW=800\nH=500\n[Third]\nMeter=Image\nContainer=Panel\nX=0\nY=18\nW=2\nH=4",
    )?;
    skin.reflow(measure)?;
    assert_eq!((skin.width, skin.height), (164., 68.));
    assert_eq!(skin.layers[0].children, [1, 3, 4]);
    assert_eq!(skin.ini.meters["first"], [26, 10, 30, 20]);
    assert_eq!(skin.ini.meters["outside"], [144, 13, 20, 10]);
    assert_eq!(skin.ini.meters["second"], [61, 17, 800, 500]);
    assert_eq!(skin.ini.meters["third"], [20, 26, 2, 4]);
    skin.execute("[!HideMeter First][!Redraw]", "panel", clock())?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["second"][0], 31);
    Ok(())
}

#[test]
fn forward_containers_can_be_changed_or_detached_at_runtime() -> Result<()> {
    let mut skin = skin(
        "[Child]\nMeter=Image\nContainer=After\nX=3\nY=2\nW=10\nH=8\n[After]\nMeter=Image\nW=40\nH=20\nX=80\nY=35\n[Other]\nMeter=Image\nW=50\nH=30\nX=4\nY=6",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["child"], [83, 37, 10, 8]);
    skin.execute(
        "[!SetOption Child Container Other][!UpdateMeter Child][!Redraw]",
        "after",
        clock(),
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["child"], [7, 8, 10, 8]);
    assert!(skin.layers[1].children.is_empty());
    assert_eq!(skin.layers[2].children, [0]);
    skin.execute(
        "[!SetOption Child Container \"\"][!UpdateMeter Child][!Redraw]",
        "after",
        clock(),
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["child"], [3, 2, 10, 8]);
    assert!(skin.layers[2].children.is_empty());
    Ok(())
}

#[test]
fn invalid_container_references_leave_the_meter_uncontained() -> Result<()> {
    for target in ["Self", "Missing"] {
        let mut skin = skin(&format!(
            "[Self]\nMeter=Image\nX=4\nY=6\nW=8\nH=8\nContainer={target}\n[Child]\nMeter=Image\nX=1\nY=1\nW=8\nH=8\nContainer=Self"
        ))?;
        skin.reflow(measure)?;
        assert!(skin.layers[0].container.is_none(), "{target}");
        assert_eq!(skin.layers[0].children, [1], "{target}");
        assert_eq!(skin.ini.meters["self"], [4, 6, 8, 8], "{target}");
        assert_eq!(skin.ini.meters["child"], [5, 7, 8, 8], "{target}");
    }
    let mut skin = skin(
        "[Panel]\nMeter=Image\nX=20\nY=30\nW=40\nH=40\n[Child]\nMeter=Image\nContainer=Panel\nX=1\nY=1\nW=8\nH=8",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["child"], [21, 31, 8, 8]);
    skin.execute(
        "[!SetOption Child Container Missing][!UpdateMeter Child][!Redraw]",
        "child",
        clock(),
    )?;
    skin.reflow(measure)?;
    assert!(skin.layers[1].container.is_none());
    assert!(skin.layers[0].children.is_empty());
    assert_eq!(skin.ini.meters["child"], [1, 1, 8, 8]);
    Ok(())
}

#[test]
fn container_cycles_are_broken_without_failing_the_skin() -> Result<()> {
    let mut skin = skin(
        "[First]\nMeter=Image\nX=1\nY=2\nW=10\nH=10\nContainer=Second\n[Second]\nMeter=Image\nX=20\nY=30\nW=10\nH=10\nContainer=First",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.layers[0].container, Some(1));
    assert_eq!(skin.layers[1].container, None);
    assert!(skin.layers[0].children.is_empty());
    assert_eq!(skin.layers[1].children, [0]);
    assert_eq!(skin.ini.meters["first"], [21, 32, 10, 10]);
    assert_eq!(skin.ini.meters["second"], [20, 30, 10, 10]);
    assert_eq!((skin.width, skin.height), (30., 40.));
    Ok(())
}

#[test]
fn nested_containers_place_children_relative_to_their_own_container() -> Result<()> {
    let mut skin = skin(
        "[Outer]\nMeter=Image\nX=10\nY=20\nW=100\nH=80\n[Middle]\nMeter=Image\nContainer=Outer\nX=5\nY=6\nW=40\nH=30\n[Inner]\nMeter=Image\nContainer=Middle\nX=2\nY=3\nW=8\nH=9\n[Next]\nMeter=Image\nContainer=Outer\nX=4R\nY=1r\nW=5\nH=5",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.layers[0].children, [1, 3]);
    assert_eq!(skin.layers[1].children, [2]);
    assert_eq!(skin.ini.meters["middle"], [15, 26, 40, 30]);
    assert_eq!(skin.ini.meters["inner"], [17, 29, 8, 9]);
    assert_eq!(skin.ini.meters["next"], [59, 27, 5, 5]);
    assert_eq!((skin.width, skin.height), (110., 100.));
    Ok(())
}

#[test]
fn nested_containers_clip_input_through_every_ancestor() -> Result<()> {
    let mut skin = skin(
        "[Outer]\nMeter=Shape\nX=10\nY=10\nW=60\nH=60\nShape=Rectangle 0,0,60,60 | StrokeWidth 0\n[Middle]\nMeter=Image\nContainer=Outer\nX=10\nY=10\nW=20\nH=20\n[Inner]\nMeter=Image\nContainer=Middle\nX=0\nY=0\nW=50\nH=50\nLeftMouseUpAction=[!Redraw]",
    )?;
    skin.reflow(measure)?;
    assert!(skin.hit_test(2, 25., 25.));
    assert!(!skin.hit_test(2, 45., 45.));
    assert!(!skin.hit_test(2, 5., 5.));
    assert!(skin.shaped_input(2));
    let regions = skin.mouse_regions(2);
    assert_eq!(regions, [[20., 20., 20., 20.]]);
    for y in 0..80 {
        for x in 0..80 {
            let (x, y) = (x as f32, y as f32);
            assert_eq!(
                skin.hit_test(2, x, y),
                regions
                    .iter()
                    .any(|&[l, t, w, h]| { (l..l + w).contains(&x) && (t..t + h).contains(&y) }),
                "{x},{y}"
            );
        }
    }
    Ok(())
}

#[test]
fn passive_shape_containers_clip_child_input_and_follow_shape_changes() -> Result<()> {
    let mut skin = skin(
        "[Mask]\nMeter=Shape\nX=10\nY=20\nW=70\nH=70\nShape=Ellipse 32,30,22 | StrokeWidth 0 | Fill Color 00000000\n[Child]\nMeter=Image\nContainer=Mask\nW=70\nH=70\nLeftMouseUpAction=[!Redraw]\n[Box]\nMeter=Shape\nContainer=Mask\nShape=Rectangle 0,0,32,70 | StrokeWidth 0\nLeftMouseUpAction=[!Redraw]",
    )?;
    skin.reflow(measure)?;
    assert!(!skin.hit_test(1, 14., 50.));
    assert!(skin.hit_test(1, 42., 50.));
    assert!(!skin.hit_test(1, 73., 50.));
    assert!(skin.hit_test(2, 33., 50.));
    assert!(!skin.hit_test(2, 50., 50.));
    for child in [1, 2] {
        let regions = skin.mouse_regions(child);
        for y in 18..95 {
            for x in 8..85 {
                let (x, y) = (x as f32, y as f32);
                assert_eq!(
                    skin.hit_test(child, x, y),
                    regions.iter().any(|&[l, t, w, h]| {
                        (l..l + w).contains(&x) && (t..t + h).contains(&y)
                    }),
                    "{child} at {x},{y}"
                );
            }
        }
    }
    skin.execute(r#"[!SetOption Mask Shape "Rectangle 0,0,10,45 | StrokeWidth 0"][!UpdateMeter Mask][!Redraw]"#, "mask", clock())?;
    skin.reflow(measure)?;
    assert!(skin.hit_test(1, 14., 50.));
    assert!(!skin.hit_test(1, 42., 50.));
    skin.execute("[!HideMeter Mask][!Redraw]", "mask", clock())?;
    assert!(skin.mouse_regions(1).is_empty());
    assert!(!skin.hit_test(2, 14., 50.));
    Ok(())
}

#[test]
fn shape_input_uses_the_meter_origin_even_with_padding() -> Result<()> {
    let skin = skin(
        "[Pad]\nMeter=Shape\nX=100\nY=5\nPadding=20,0,0,0\nW=45\nH=65\nShape=Rectangle 5,5,30,50 | StrokeWidth 0\nLeftMouseUpAction=[!Redraw]",
    )?;
    assert!(skin.hit_test(0, 110., 35.));
    assert!(skin.hit_test(0, 131., 35.));
    assert!(!skin.hit_test(0, 145., 35.));
    Ok(())
}

#[test]
fn container_hit_bounds_are_clipped_without_moving_the_mouse_origin() -> Result<()> {
    let mut skin = skin(
        "[Panel]\nMeter=Image\nX=50\nY=20\nW=70\nH=36\n[Child]\nMeter=Image\nContainer=Panel\nX=-20\nY=10\nW=140\nH=90\n[Offscreen]\nMeter=Image\nContainer=Panel\nX=72\nW=20\nH=5",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.visible_bounds(1), Some([50., 30., 70., 26.]));
    assert_eq!(skin.layers[1].bounds(), [30, 30, 140, 90]);
    assert_eq!(skin.visible_bounds(2), None);
    skin.execute("[!HideMeter Panel][!Redraw]", "child", clock())?;
    skin.reflow(measure)?;
    assert_eq!(skin.visible_bounds(1), None);
    Ok(())
}

#[test]
fn a_zero_size_container_keeps_its_children_available_for_measurement() -> Result<()> {
    let mut skin = skin(
        "[Source]\nMeter=Shape\nShape=Rectangle 0,0,0,0 | StrokeWidth 0\n[Text]\nMeter=String\nContainer=Source\nText=abc",
    )?;
    skin.reflow(measure)?;
    assert_eq!(skin.ini.meters["text"][2], 30);
    assert!(skin.visible_bounds(1).is_none());
    Ok(())
}

#[test]
fn dynamic_bar_image_removal_keeps_loaded_dimensions() -> Result<()> {
    let dir = tempfile::tempdir()?;
    image::RgbaImage::new(10, 3).save(dir.path().join("bar.png"))?;
    let mut skin = skin(&format!(
        "[Level]\nMeasure=Calc\nFormula=0.5\n[Bar]\nMeter=Bar\nMeasureName=Level\nW=5\nH=7\nImagePath={}\nBarImage=bar.png",
        dir.path().display()
    ))?;
    assert_eq!((skin.layers[0].meter.w, skin.layers[0].meter.h), (10., 3.));
    skin.execute(
        r#"[!SetOption Bar BarImage ""][!UpdateMeter Bar]"#,
        "bar",
        clock(),
    )?;
    assert_eq!((skin.layers[0].meter.w, skin.layers[0].meter.h), (10., 3.));
    Ok(())
}

#[test]
fn dynamic_histogram_image_removal_keeps_loaded_dimensions_and_image() -> Result<()> {
    let dir = tempfile::tempdir()?;
    image::RgbaImage::new(4, 8).save(dir.path().join("primary.png"))?;
    image::RgbaImage::new(3, 4).save(dir.path().join("secondary.png"))?;
    let base = dir.path().display();
    let mut skin = skin(&format!(
        "[Level]\nMeasure=Calc\nFormula=1\n[Meter]\nMeter=Histogram\nMeasureName=Level\nW=20\nH=30\nPrimaryImagePath={base}\nPrimaryImage=primary.png\nSecondaryImagePath={base}\nSecondaryImage=secondary.png\nBothImagePath={base}\nBothImage=primary.png"
    ))?;
    assert_eq!((skin.layers[0].meter.w, skin.layers[0].meter.h), (4., 8.));
    skin.execute(
        r#"[!SetOption Meter PrimaryImage ""][!UpdateMeter Meter]"#,
        "meter",
        clock(),
    )?;
    assert_eq!((skin.layers[0].meter.w, skin.layers[0].meter.h), (4., 8.));
    let crate::meter::Kind::Graph(graph) = &skin.layers[0].meter.kind else {
        unreachable!()
    };
    assert_eq!(graph.image_size(), Some((4., 8.)));
    Ok(())
}

#[test]
fn oversized_masks_are_rejected_before_rendering() {
    let large = skin("SkinWidth=100\nSkinHeight=60\n[Mask]\nMeter=Image\nW=8192\nH=8192\n[C]\nMeter=Image\nContainer=Mask\nW=1\nH=1").err().unwrap();
    assert!(format!("{large:#}").contains("invalid image size"));
}
