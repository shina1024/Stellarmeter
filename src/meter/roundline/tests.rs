use super::*;
use crate::{
    measure::{Clock, Reading},
    meter::Kind,
    skin::Skin,
};
use chrono::{Local, Locale, TimeZone};

#[test]
fn roundline_options_use_rainmeter_read_prefixes_and_defaults() -> Result<()> {
    let opts = Options::from([
        ("linewidth".into(), "2abc".into()),
        ("linelength".into(), "abc".into()),
        ("linestart".into(), String::new()),
        ("rotationangle".into(), String::new()),
        ("valueremainder".into(), "-1".into()),
    ]);
    let line = Roundline::parse(&opts, &Readings::new())?;
    assert_eq!(line.width, 2.);
    assert_eq!(line.shifted_length.0, 0.);
    assert_eq!(line.shifted_start.0, -1.);
    assert_eq!(line.rotation.sweep, 62_832. / 10_000.);
    assert_eq!(line.rotation.remainder, u32::MAX);
    Ok(())
}

#[test]
fn dial_uses_windows_seconds_and_wraps_at_noon() -> Result<()> {
    let mut skin = Skin::load(std::path::Path::new("examples/Dial.ini"))?;
    for (time, expected) in [
        (
            (11, 59, 59),
            [59. / 60., 43199. / 43200., 3599. / 3600., 59. / 60.],
        ),
        ((12, 0, 0), [0.; 4]),
        ((15, 30, 0), [0., 3.5 / 12., 0.5, 0.]),
    ] {
        let now = Local
            .with_ymd_and_hms(2026, 12, 19, time.0, time.1, time.2)
            .single()
            .unwrap();
        skin.tick(Clock {
            now,
            locale: Locale::en_US,
        })?;
        let fractions: Vec<_> = skin
            .layers
            .iter()
            .filter_map(|layer| match &layer.meter.kind {
                Kind::Roundline(line) => line.last,
                _ => None,
            })
            .collect();
        assert_eq!(fractions, expected);
    }
    Ok(())
}

#[test]
fn negative_sweep_fills_only_upper_quadrant_and_zero_is_empty() -> Result<()> {
    let mut drawing = Drawing::default();
    let origin = point(50., 50.);
    let ink = Fill::solid(0xEFEFEFFF);
    drawing.fill(&sector(origin, 0., 0., 10., 40.), ink, FillRule::EvenOdd)?;
    assert!(drawing.meshes.is_empty());
    drawing.fill(
        &sector(origin, 0., -FRAC_PI_2, 10., 40.),
        ink,
        FillRule::EvenOdd,
    )?;
    let geometry = &drawing.meshes[0].geometry;
    assert!(
        geometry
            .vertices
            .iter()
            .all(|v| v.x >= 49.99 && v.y <= 50.01)
    );
    let mut area = 0.;
    for &[a, b, c] in geometry.indices.as_chunks::<3>().0 {
        let [a, b, c] = [a, b, c].map(|i| geometry.vertices[i as usize]);
        area += (b - a).cross(c - a).abs() / 2.;
    }
    let expected = std::f32::consts::PI * (40_f32.powi(2) - 10_f32.powi(2)) / 4.;
    assert!((area / expected - 1.).abs() < 0.01);
    Ok(())
}

#[test]
fn optional_binding_and_shift_controls_recompute_only_for_changes() -> Result<()> {
    let mut values = Readings::from([(
        "test".into(),
        Reading {
            fraction: 0.5,
            ..Reading::default()
        },
    )]);
    let mut ring = Roundline::parse(&Options::from([("solid".into(), "1".into())]), &values)?;
    assert!(ring.update(&values, (100., 100.))?);
    assert_eq!(ring.last, Some(1.));
    assert_eq!((ring.drawing.width, ring.drawing.height), (70., 70.));
    assert!(ring.drawing.texture.is_some());
    let opts = Options::from([
        ("measurename".into(), "Test".into()),
        ("rotationangle".into(), "0".into()),
        ("linestart".into(), "4".into()),
        ("controlstart".into(), "1".into()),
        ("startshift".into(), "6".into()),
        ("controllength".into(), "1".into()),
        ("lengthshift".into(), "14".into()),
    ]);
    let mut hand = Roundline::parse(&opts, &values)?;
    assert!(hand.update(&values, (100., 100.))?);
    assert_eq!(hand.drawing.width, 77.);
    assert!(
        hand.drawing.meshes[0]
            .geometry
            .vertices
            .iter()
            .all(|v| v.x >= 57.)
    );
    assert!(!hand.update(&values, (100., 100.))?);
    values.get_mut("test").unwrap().fraction = 1.;
    assert!(hand.update(&values, (100., 100.))?);
    assert_eq!(hand.drawing.width, 84.);
    Ok(())
}

#[test]
fn padding_centers_roundline_using_full_meter_dimensions() -> Result<()> {
    use crate::ini::Ini;
    let ini = Ini::parse(
        b"[Rainmeter]\nUpdate=-1\n[Ring]\nMeter=Roundline\nW=100\nH=100\nPadding=10,0,0,0\n\
          Solid=1\nLineStart=0\nLineLength=10\nRotationAngle=6.283185307179586",
    )?;
    let mut skin = Skin::from_ini(ini, std::path::Path::new("."))?;
    skin.tick(Clock {
        now: Local::now(),
        locale: Locale::en_US,
    })?;
    let line = skin
        .layers
        .iter()
        .find_map(|layer| match &layer.meter.kind {
            Kind::Roundline(line) => Some(line),
            _ => None,
        })
        .unwrap();
    let vertices = &line.drawing.meshes[0].geometry.vertices;
    let (min_x, max_x, min_y, max_y) = vertices.iter().fold(
        (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
        |(min_x, max_x, min_y, max_y), vertex| {
            (
                min_x.min(vertex.x),
                max_x.max(vertex.x),
                min_y.min(vertex.y),
                max_y.max(vertex.y),
            )
        },
    );
    assert!(((min_x + max_x) / 2. - 45.).abs() < 0.1, "{min_x} {max_x}");
    assert!(((min_y + max_y) / 2. - 50.).abs() < 0.1, "{min_y} {max_y}");
    Ok(())
}
