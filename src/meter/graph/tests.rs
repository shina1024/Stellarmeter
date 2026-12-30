use super::*;
use crate::{ini::Ini, measure::Reading};

fn graph(hist: bool, raw: &str) -> Result<(Graph, Readings)> {
    graph_named(hist, raw, "Meter")
}

fn graph_named(hist: bool, raw: &str, source: &str) -> Result<(Graph, Readings)> {
    let values = Readings::from([
        (
            "one".into(),
            Reading {
                value: 6.,
                max: 10.,
                ..Reading::default()
            },
        ),
        (
            "two".into(),
            Reading {
                value: 2.,
                max: 8.,
                ..Reading::default()
            },
        ),
    ]);
    let ini = Ini::parse(format!("[graph]\nMeasureName=One\nMeasureName2=Two\n{raw}").as_bytes())?;
    Ok((
        Graph::parse_named(ini.section("graph")?, &values, hist, None, source)?,
        values,
    ))
}

fn bounds(mesh: &crate::vector::Mesh) -> [f32; 4] {
    mesh.geometry.vertices.iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[l, t, r, b], v| [l.min(v.x), t.min(v.y), r.max(v.x), b.max(v.y)],
    )
}

#[test]
fn reversed_traces_start_on_the_far_edge_and_end_on_the_newest_sample() -> Result<()> {
    for (options, horizontal) in [
        ("GraphStart=Left", false),
        ("GraphOrientation=Horizontal\nFlip=1", true),
    ] {
        let (mut lines, mut values) = graph(false, options)?;
        for sample in [2., 5., 9.] {
            values.get_mut("one").unwrap().value = sample;
            lines.update(&values, (3., 3.))?;
        }
        lines.line_paths(3., 3., |_, start, points| {
            let position = |p: lyon::math::Point| if horizontal { p.y } else { p.x };
            let level = |p: lyon::math::Point| if horizontal { p.x } else { p.y };
            assert_eq!(position(start), 3.);
            assert_eq!(level(start), level(points[0]));
            assert_eq!(
                points.iter().copied().map(position).collect::<Vec<_>>(),
                [2., 1., 0.]
            );
            assert!((level(points[2]) - 0.65).abs() < 0.0001);
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn histogram_truncates_after_scaling_in_double_precision() -> Result<()> {
    let (mut hist, mut values) = graph(true, "")?;
    values.get_mut("one").unwrap().value = 5.99999999;
    hist.update(&values, (4., 20.))?;
    assert_eq!(
        hist.bars(4., 20.).collect::<Vec<_>>(),
        [(2, [3., 15., 4., 20.]), (0, [3., 9., 4., 15.]),]
    );
    Ok(())
}

#[test]
fn graph_peaks_use_clipped_miters_unless_bevel_is_requested() -> Result<()> {
    for (join, expected) in [
        ("Miter", -1.55),
        ("MiterOrBevel", 0.45),
        ("Diagonal", -1.55),
    ] {
        let (mut lines, mut values) = graph(
            false,
            &format!("LineJoin={join}\nMiterLimit=2\nLineWidth=2"),
        )?;
        for sample in [0., 10., 0.] {
            values.get_mut("one").unwrap().value = sample;
            lines.update(&values, (3., 41.))?;
        }
        let top = bounds(&lines.drawing.meshes[0])[1];
        assert!((top - expected).abs() < 0.03, "{join}: {top}");
    }
    Ok(())
}

#[test]
fn histogram_paints_nested_values_once_and_rolls_older_columns_left() -> Result<()> {
    let (mut graph, mut values) = graph(true, "")?;
    graph.update(&values, (4., 20.))?;
    let meshes = &graph.drawing.meshes;
    assert_eq!(meshes.len(), 2);
    assert_eq!(meshes[0].brush.color().start, 0x008000ff);
    assert_eq!(bounds(&meshes[0]), [3., 8., 4., 15.]);
    assert_eq!(meshes[1].brush.color().start, 0xffff00ff);
    assert_eq!(bounds(&meshes[1]), [3., 15., 4., 20.]);
    values.get_mut("one").unwrap().value = 0.;
    graph.update(&values, (4., 20.))?;
    assert_eq!(bounds(&graph.drawing.meshes[0]), [2., 8., 3., 15.]);
    assert_eq!(bounds(&graph.drawing.meshes[1]), [3., 15., 4., 20.]);
    Ok(())
}

#[test]
fn horizontal_flip_starts_at_top_and_grows_from_the_left() -> Result<()> {
    let (mut graph, values) = graph(true, "GraphOrientation=Horizontal\nGraphStart=Left\nFlip=1")?;
    graph.update(&values, (20., 8.))?;
    assert_eq!(bounds(&graph.drawing.meshes[0]), [5., 0., 12., 1.]);
    assert_eq!(bounds(&graph.drawing.meshes[1]), [0., 0., 5., 1.]);
    Ok(())
}

#[test]
fn scaled_line_peaks_leave_window_and_styles_preserve_recent_samples() -> Result<()> {
    let (mut lines, mut values) = graph(false, "LineCount=2\nAutoScale=1\nScale=2")?;
    lines.update(&values, (3., 40.))?;
    assert!(lines.series.iter().all(|s| s.max == 16.));
    let (mut styled, _) = graph(false, "LineCount=2\nAutoScale=1\nScale=2\nLineColor=123456")?;
    styled.inherit(&mut lines);
    values.get_mut("one").unwrap().value = 1.;
    for high in [16., 16., 2.] {
        styled.update(&values, (3., 40.))?;
        assert!(styled.series.iter().all(|s| s.max == high));
    }
    assert_eq!(styled.series[0].history.len(), 3);
    assert_eq!(styled.drawing.meshes[0].brush.color().start, 0x123456ff);
    assert!(styled.drawing.texture.is_some());
    Ok(())
}

#[test]
fn rejects_unknown_measures() {
    assert!(graph(false, "LineCount=3").is_err());
}

#[test]
fn invalid_enums_fall_back_to_rainmeter_defaults() -> Result<()> {
    for raw in [
        "GraphStart=Middle\nGraphOrientation=Diagonal\nTransformStroke=Diagonal\nLineJoin=Diagonal",
        "GraphStart=\nGraphOrientation=\nTransformStroke=\nLineJoin=",
    ] {
        let (lines, _) = graph(false, raw)?;
        assert!(!lines.left);
        assert!(!lines.horizontal);
        assert!(!lines.fixed_stroke());
    }
    Ok(())
}

#[test]
fn invalid_enums_log_with_section_name() -> Result<()> {
    let (lines, _) = graph_named(
        false,
        "GraphStart=Middle\nGraphOrientation=Diagonal\nTransformStroke=Diagonal\nLineJoin=Diagonal\nMiterLimit=0",
        "graph-enum-fallback-test",
    )?;
    assert!(!lines.left);
    assert!(!lines.horizontal);
    assert!(!lines.fixed_stroke());

    let _ = graph_named(
        false,
        "GraphStart=\nGraphOrientation=\nTransformStroke=\nLineJoin=",
        "graph-empty-enum-test",
    )?;

    let entries = crate::debug::test_log_entries();
    for message in [
        "GraphStart=Middle is not valid",
        "GraphOrientation=Diagonal is not valid",
        "TransformStroke=Diagonal is not valid",
        "LineJoin=Diagonal is not valid",
        "MiterLimit must be positive",
    ] {
        assert!(
            entries.iter().any(|(source, logged)| {
                source == "graph-enum-fallback-test" && logged == message
            })
        );
    }
    let empty = entries
        .iter()
        .filter(|(source, _)| source == "graph-empty-enum-test")
        .collect::<Vec<_>>();
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].1, "LineJoin= is not valid");
    Ok(())
}

#[test]
fn invalid_histogram_image_flips_log_prefixed_options() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let first = dir.path().join("first.png");
    let second = dir.path().join("second.png");
    image::RgbaImage::new(4, 8).save(&first)?;
    image::RgbaImage::new(4, 8).save(&second)?;
    let raw = format!(
        "PrimaryImage={}\nSecondaryImage={}\nBothImage={}\nPrimaryImageFlip=Bogus\nSecondaryImageFlip=Bogus\nBothImageFlip=Bogus",
        first.display(),
        second.display(),
        first.display()
    );
    let _ = graph_named(true, &raw, "graph-imageflip-fallback-test")?;
    let entries = crate::debug::test_log_entries();
    for message in [
        "PrimaryImageFlip=Bogus is not valid",
        "SecondaryImageFlip=Bogus is not valid",
        "BothImageFlip=Bogus is not valid",
    ] {
        assert!(entries.iter().any(|(source, logged)| {
            source == "graph-imageflip-fallback-test" && logged == message
        }));
    }
    Ok(())
}

#[test]
fn invalid_graph_numbers_use_rainmeter_read_prefixes_and_defaults() -> Result<()> {
    let (lines, _) = graph(false, "LineCount=abc")?;
    assert!(lines.series.is_empty());
    let (lines, _) = graph(false, "LineCount=1abc\nLineWidth=2abc\nMiterLimit=0")?;
    assert_eq!(lines.series.len(), 1);
    Ok(())
}

#[test]
fn line_count_zero_draws_horizontal_lines_from_bound_measures() -> Result<()> {
    let (_, mut values) = graph(false, "LineCount=0\nHorizontalLines=1")?;
    values.get_mut("one").unwrap().max = 8.;
    values.get_mut("two").unwrap().max = 8.;

    let (mut lines, _) = graph(false, "LineCount=0\nHorizontalLines=1\nAutoScale=0")?;
    lines.update(&values, (16., 16.))?;
    assert!(lines.series.is_empty());
    let single = bounds(&lines.drawing.meshes[0]);
    assert!((single[1] - 7.).abs() < 0.01);
    assert!((single[3] - 8.).abs() < 0.01);

    let (mut autoscaled, _) = graph(false, "LineCount=0\nHorizontalLines=1\nAutoScale=1")?;
    autoscaled.update(&values, (16., 16.))?;
    assert!(autoscaled.series.is_empty());
    let autoscaled = bounds(&autoscaled.drawing.meshes[0]);
    assert!((autoscaled[1] - 3.).abs() < 0.01);
    assert!((autoscaled[3] - 12.).abs() < 0.01);
    Ok(())
}

#[test]
fn line_bounds_include_measures_beyond_line_count() -> Result<()> {
    let (mut lines, mut values) = graph(false, "LineCount=1")?;
    values.get_mut("one").unwrap().max = 5.;
    values.get_mut("two").unwrap().max = 20.;
    lines.update(&values, (10., 20.))?;
    assert_eq!(lines.series[0].max, 20.);
    Ok(())
}

#[test]
fn negative_horizontal_line_max_uses_rainmeter_signed_remainder() -> Result<()> {
    let (mut lines, mut values) = graph(false, "LineCount=0\nHorizontalLines=1")?;
    values.get_mut("one").unwrap().max = -1.;
    values.get_mut("two").unwrap().max = -1.;
    lines.update(&values, (16., 16.))?;
    assert!(lines.drawing.meshes.is_empty());
    Ok(())
}

#[test]
fn legacy_graph_aliases_fall_back_and_new_options_override() -> Result<()> {
    let (line, _) = graph(false, "HorizontalLines=1\nHorizontalColor=112233")?;
    let GraphKind::Lines {
        markers: Some(markers),
        ..
    } = line.kind
    else {
        panic!("expected horizontal line color")
    };
    assert_eq!(markers.start, 0x112233ff);

    let (line, _) = graph(
        false,
        "HorizontalLines=1\nHorizontalColor=112233\nHorizontalLineColor=445566",
    )?;
    let GraphKind::Lines {
        markers: Some(markers),
        ..
    } = line.kind
    else {
        panic!("expected horizontal line color")
    };
    assert_eq!(markers.start, 0x445566ff);

    let values = Readings::from([
        ("one".into(), Reading::default()),
        ("two".into(), Reading::default()),
    ]);
    let ini = Ini::parse(b"[graph]\nMeasureName=One\nMeasureName2=\nSecondaryMeasureName=Two\n")?;
    let histogram = Graph::parse(ini.section("graph")?, &values, true, None)?;
    assert_eq!(histogram.series.len(), 2);
    assert_eq!(histogram.series[1].name, "two");
    Ok(())
}

#[test]
fn fixed_transform_stroke_keeps_the_stroke_width_while_scaling_positions() -> Result<()> {
    let values = Readings::from([
        (
            "one".into(),
            Reading {
                value: 0.,
                max: 10.,
                ..Reading::default()
            },
        ),
        ("two".into(), Reading::default()),
    ]);
    let transform = tiny_skia::Transform::from_scale(2., 2.);
    let (mut normal, _) = graph(false, "LineWidth=2\nTransformStroke=Normal")?;
    assert!(!normal.fixed_stroke());
    normal.update_with(&values, (10., 10.), transform, (0., 0.))?;
    let normal = bounds(&normal.drawing.meshes[0]);
    let (mut fixed, _) = graph(false, "LineWidth=2\nTransformStroke=Fixed")?;
    assert!(fixed.fixed_stroke());
    fixed.update_with(&values, (10., 10.), transform, (0., 0.))?;
    let fixed = bounds(&fixed.drawing.meshes[0]);
    assert!((fixed[2] - fixed[0] - 2. * (normal[2] - normal[0])).abs() < 0.01);
    assert!((fixed[3] - fixed[1] - 2.).abs() < 0.01);
    assert!((normal[3] - normal[1] - 2.).abs() < 0.01);
    Ok(())
}

#[test]
fn relayout_after_measuring_a_string_does_not_duplicate_a_graph_sample() -> Result<()> {
    use crate::{measure::Clock, meter::Kind, skin::Skin};
    use chrono::{Local, Locale};
    let ini = Ini::parse(b"[Rainmeter]\nAccurateText=1\n[Data]\nMeasure=Calc\nFormula=Counter\n[Text]\nMeter=String\nMeasureName=Data\n[History]\nMeter=Line\nMeasureName=Data\nX=[Text:XW]\nW=100\nH=30\nDynamicVariables=1")?;
    let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
    for i in 1..4 {
        skin.tick(Clock {
            now: Local::now(),
            locale: Locale::en_US,
        })?;
        skin.reflow(|_, _, _| Ok((i as f32 * 10., 25.)))?;
        let layer = &skin.layers[1];
        assert_eq!(layer.meter.x, i as f32 * 10.);
        let Kind::Graph(graph) = &layer.meter.kind else {
            unreachable!()
        };
        assert_eq!(graph.series[0].history.len(), i);
        assert_eq!(graph.series[0].history[0], i as f64);
    }
    Ok(())
}

fn texture(dir: &std::path::Path, name: &str, id: u8, w: u32, h: u32) -> Result<()> {
    let pixels = image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([id, x as u8, y as u8, 255]));
    pixels.save(dir.join(name))?;
    Ok(())
}

#[test]
fn histogram_reveals_fixed_texture_coordinates_as_history_moves() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (name, id) in [("low.png", 25), ("high.png", 80), ("mixed.png", 150)] {
        texture(dir.path(), name, id, 4, 8)?;
    }
    let base = dir.path().display();
    let (mut hist, mut values) = graph(
        true,
        &format!(
            "PrimaryImagePath={base}\nPrimaryImage=low\nSecondaryImagePath={base}\nSecondaryImage=high.png\nBothImagePath={base}\nBothImage=mixed.png"
        ),
    )?;
    assert_eq!(hist.image_size(), Some((4., 8.)));
    hist.update(&values, (4., 8.))?;
    assert!(hist.drawing.texture.is_some());
    let first = hist.drawing.rasterize()?.0;
    assert_eq!(first[(3, 3)][3], 0);
    assert_eq!(first[(3, 4)].0, [25, 3, 4, 255]);
    assert_eq!(first[(3, 6)].0, [150, 3, 6, 255]);
    values.get_mut("one").unwrap().value = 1.;
    values.get_mut("two").unwrap().value = 7.;
    hist.update(&values, (4., 8.))?;
    let next = hist.drawing.rasterize()?.0;
    assert_eq!(next[(2, 4)].0, [25, 2, 4, 255]);
    assert_eq!(next[(2, 7)].0, [150, 2, 7, 255]);
    assert_eq!(next[(3, 1)].0, [80, 3, 1, 255]);
    assert_eq!(next[(1, 7)][3], 0);
    Ok(())
}

#[test]
fn histogram_uses_cropped_image_dimensions_and_prefixed_filters() -> Result<()> {
    use crate::{measure::Clock, meter::Kind, skin::Skin};
    use chrono::{Local, Locale};
    let dir = tempfile::tempdir()?;
    let assets = dir.path().join("icons");
    std::fs::create_dir(&assets)?;
    texture(&assets, "band.png", 85, 6, 5)?;
    let path = dir.path().join("histogram.ini");
    std::fs::write(
        &path,
        "[Rainmeter]\nUpdate=-1\n[Data]\nMeasure=Calc\nFormula=100\nMaxValue=100\n[Meter]\nMeter=Histogram\nMeasureName=Data\nW=99\nH=55\nPadding=1,2,3,4\nPrimaryImage=band\nPrimaryImagePath=icons\nPrimaryImageCrop=1,2,4,3\nPrimaryImageFlip=Horizontal\nPrimaryImageTint=FF00FF\nGraphStart=Left",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.tick(Clock {
        now: Local::now(),
        locale: Locale::en_US,
    })?;
    let meter = &skin.layers[0].meter;
    assert_eq!((meter.w, meter.h), (8., 9.));
    let Kind::Graph(hist) = &meter.kind else {
        unreachable!()
    };
    let image = hist.drawing.rasterize()?.0;
    assert_eq!(image[(0, 0)].0, [85, 0, 2, 255]);
    assert_eq!(image[(0, 2)].0, [85, 0, 4, 255]);
    Ok(())
}

#[test]
fn missing_or_incomplete_histogram_images_disable_drawing_without_failing() -> Result<()> {
    use crate::{measure::Clock, meter::Kind, skin::Skin};
    use chrono::{Local, Locale};
    let dir = tempfile::tempdir()?;
    texture(dir.path(), "first.png", 45, 4, 4)?;
    texture(dir.path(), "other.png", 84, 3, 4)?;
    let base = dir.path().display();

    let (mut incomplete, values) = graph(
        true,
        &format!("PrimaryImage={base}/first.png\nSecondaryImage={base}/first.png"),
    )?;
    assert_eq!(incomplete.image_size(), None);
    incomplete.update(&values, (4., 4.))?;
    assert!(incomplete.drawing.meshes.is_empty());

    let (mut missing, values) = graph(true, &format!("PrimaryImage={base}/missing.png"))?;
    assert_eq!(missing.image_size(), None);
    missing.update(&values, (10., 10.))?;
    assert!(missing.drawing.meshes.is_empty());

    let (mut mismatched, values) = graph(
        true,
        &format!(
            "PrimaryImage={base}/first.png\nSecondaryImage={base}/other.png\nBothImage={base}/first.png"
        ),
    )?;
    assert_eq!(mismatched.image_size(), Some((4., 4.)));
    mismatched.update(&values, (4., 4.))?;
    assert!(!mismatched.drawing.meshes.is_empty());

    let path = dir.path().join("histogram.ini");
    std::fs::write(
        &path,
        b"[Rainmeter]\nUpdate=-1\n[Data]\nMeasure=Calc\nFormula=100\n[Meter]\nMeter=Histogram\nMeasureName=Data\nPrimaryImage=missing.png",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.tick(Clock {
        now: Local::now(),
        locale: Locale::en_US,
    })?;
    let meter = &skin.layers[0].meter;
    assert_eq!((meter.w, meter.h), (0., 0.));
    let Kind::Graph(histogram) = &meter.kind else {
        unreachable!()
    };
    assert!(histogram.drawing.meshes.is_empty());
    Ok(())
}

#[test]
fn histogram_image_names_preserve_non_ascii_whitespace() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let name = "\u{a0}band.png";
    texture(dir.path(), name, 45, 4, 4)?;
    let base = dir.path().display();
    let (hist, _) = graph(
        true,
        &format!(
            "PrimaryImagePath={base}\nPrimaryImage={name}\nSecondaryImagePath={base}\nSecondaryImage={name}\nBothImagePath={base}\nBothImage={name}"
        ),
    )?;
    assert_eq!(hist.image_size(), Some((4., 4.)));
    Ok(())
}

fn histogram_meter(
    raw: &str,
    values: &Readings,
    prev: Option<&crate::meter::Meter>,
) -> Result<crate::meter::Meter> {
    let ini = Ini::parse(
        format!("[Meter]\nMeter=Histogram\nMeasureName=One\nMeasureName2=Two\n{raw}").as_bytes(),
    )?;
    match prev {
        Some(prev) => crate::meter::Meter::parse_refresh(ini.section("meter")?, None, prev, values),
        None => crate::meter::Meter::parse(ini.section("meter")?, None, values),
    }
}

#[test]
fn dynamic_histogram_image_removal_keeps_rainmeter_size_and_image_state() -> Result<()> {
    use crate::{measure::Clock, meter::Kind};
    use chrono::{Local, Locale};

    let dir = tempfile::tempdir()?;
    texture(dir.path(), "first.png", 45, 4, 8)?;
    texture(dir.path(), "second.png", 84, 3, 4)?;
    let base = dir.path().display();
    let (_, values) = graph(true, "")?;
    let images = format!(
        "PrimaryImagePath={base}\nPrimaryImage=first.png\nSecondaryImagePath={base}\nSecondaryImage=second.png\nBothImagePath={base}\nBothImage=first.png"
    );
    let loaded = histogram_meter(&format!("{images}\nW=20\nH=30"), &values, None)?;
    assert_eq!((loaded.w, loaded.h), (4., 8.));

    let removed = histogram_meter("W=20\nH=30", &values, Some(&loaded))?;
    assert_eq!((removed.w, removed.h), (4., 8.));
    let Kind::Graph(removed_graph) = &removed.kind else {
        unreachable!()
    };
    assert_eq!(removed_graph.image_size(), Some((4., 8.)));

    let rotated = histogram_meter(
        "GraphOrientation=Horizontal\nW=20\nH=30",
        &values,
        Some(&loaded),
    )?;
    assert_eq!((rotated.w, rotated.h), (4., 8.));
    let Kind::Graph(rotated_graph) = &rotated.kind else {
        unreachable!()
    };
    assert_eq!(rotated_graph.image_size(), None);

    let missing = histogram_meter(
        &format!("PrimaryImagePath={base}\nPrimaryImage=missing.png\nW=20\nH=30"),
        &values,
        Some(&loaded),
    )?;
    assert_eq!((missing.w, missing.h), (4., 8.));
    let Kind::Graph(missing_graph) = &missing.kind else {
        unreachable!()
    };
    assert_eq!(missing_graph.image_size(), None);

    let solid = histogram_meter("W=20\nH=30", &values, None)?;
    assert_eq!((solid.w, solid.h), (20., 30.));
    let solid_to_missing = histogram_meter(
        &format!("PrimaryImagePath={base}\nPrimaryImage=missing.png\nW=50\nH=60"),
        &values,
        Some(&solid),
    )?;
    assert_eq!((solid_to_missing.w, solid_to_missing.h), (20., 30.));

    let broken = histogram_meter(
        &format!(
            "PrimaryImagePath={base}\nPrimaryImage=first.png\nSecondaryImagePath={base}\nSecondaryImage=missing.png\nBothImagePath={base}\nBothImage=first.png\nW=20\nH=30"
        ),
        &values,
        None,
    )?;
    assert_eq!((broken.w, broken.h), (4., 8.));

    let path = dir.path().join("histogram.ini");
    std::fs::write(
        &path,
        format!(
            "[Rainmeter]\nUpdate=-1\n[One]\nMeasure=Calc\nFormula=100\n[Meter]\nMeter=Histogram\nMeasureName=One\nW=20\nH=30\n{images}"
        ),
    )?;
    let mut skin = crate::skin::Skin::load(&path)?;
    skin.tick(Clock {
        now: Local::now(),
        locale: Locale::en_US,
    })?;
    let meter = &skin.layers[0].meter;
    assert_eq!((meter.w, meter.h), (4., 8.));
    Ok(())
}
