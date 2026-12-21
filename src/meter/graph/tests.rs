use super::*;
use crate::{ini::Ini, measure::Reading};

fn graph(hist: bool, raw: &str) -> Result<(Graph, Readings)> {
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
    Ok((Graph::parse(ini.section("graph")?, &values, hist)?, values))
}

fn bounds(mesh: &crate::vector::Mesh) -> [f32; 4] {
    mesh.geometry.vertices.iter().fold(
        [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
        |[l, t, r, b], v| [l.min(v.x), t.min(v.y), r.max(v.x), b.max(v.y)],
    )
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
    Ok(())
}

#[test]
fn rejects_unknown_sources_and_unsupported_orientation() {
    assert!(graph(false, "LineCount=3").is_err());
    assert!(graph(true, "GraphStart=Middle").is_err());
    assert!(graph(false, "GraphOrientation=Diagonal").is_err());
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
