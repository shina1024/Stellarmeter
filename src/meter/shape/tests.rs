use super::*;
use crate::ini::Ini;

fn draw(options: &str) -> Result<Drawing> {
    let ini = Ini::parse(format!("[Test]\n{options}").as_bytes())?;
    parse(ini.section("test")?, &mut 0., &mut 0.)
}

#[test]
fn paint_order_shared_modifiers_and_override() -> Result<()> {
    let drawing = draw(
        "Shape=Rectangle 0,0,80,40,9,4 | Extend Base, NoBorder | Fill Color FF0000\nShape2=Ellipse 90,30,15 | Extend Base\nBase=Fill Color 00FF00 | StrokeWidth 4 | Stroke Color 32,64,96,128\nNoBorder=StrokeWidth 0",
    )?;
    assert_eq!(drawing.meshes.len(), 3);
    assert_eq!(drawing.meshes[0].color.start, 0xff0000ff);
    assert_eq!(drawing.meshes[1].color.start, 0x00ff00ff);
    assert_eq!(drawing.meshes[2].color.start, 0x20406080);
    assert!(drawing.width >= 107. && drawing.width <= 108.);
    assert!(drawing.height >= 47. && drawing.height <= 48.);
    Ok(())
}

#[test]
fn transforms_use_center_then_apply_offsets_in_declared_order() -> Result<()> {
    let sample = "Shape=Rectangle 5,5,20,10 | StrokeWidth 0 | Scale 2,1 | Offset 10,10";
    let a = draw(sample)?;
    let b = draw(&format!("{sample} | TransformOrder Offset,Scale"))?;
    assert_eq!((a.width, a.height), (45., 25.));
    assert_eq!((b.width, b.height), (55., 25.));
    let c = draw("Shape=Rectangle 10,20,8,6 | StrokeWidth 0 | Rotate 90,0,0")?;
    assert_eq!((c.width, c.height), (10., 28.));
    Ok(())
}

#[test]
fn paths_and_curves_close_and_fill_only_when_requested() -> Result<()> {
    let drawing = draw(
        "Shape=Path Ridge | StrokeWidth 0\nRidge=0,20 | LineTo 15,10 | CurveTo 40,8,20,5 | ArcTo 60,10 | LineTo 60,45 | ClosePath 1\nShape2=Curve 10,10,50,10,15,-2,35,-2 | Stroke Color AABBCC\nShape3=Arc 0,30,60,30,*,*,*,*,*,1 | StrokeWidth 0 | Fill LinearGradient Sun\nSun=90 | AABBCC ; 0 | 223344 ; 1",
    )?;
    assert_eq!(drawing.meshes.len(), 3);
    let sun = drawing.meshes[2].color;
    assert_eq!(
        (sun.start, sun.end, sun.angle),
        (0xaabbccff, 0x223344ff, 270.)
    );
    assert!(
        drawing
            .meshes
            .iter()
            .all(|mesh| !mesh.geometry.indices.is_empty())
    );
    Ok(())
}

#[test]
fn invalid_shapes_are_reported_with_the_option_name() {
    for bad in [
        "Curve 1,2,3,4",
        "Ellipse 0,0,-10",
        "Path Missing",
        "Line 0,1,2,3 | StrokeWidth -1",
        "Rectangle 0,0,5,6 | Extend A\nA=Extend B",
        "Combine Shape | Union Shape3",
    ] {
        let error = draw(&format!("Shape=Line 1,1,3,3\nShape2={bad}"))
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "shape2");
    }
}

#[test]
fn dash_lengths_scale_with_width_and_invalid_cycles_are_rejected() -> Result<()> {
    let dashes = draw("Shape=Line 0,4,40,4 | StrokeWidth 2 | StrokeDashes 3,2")?;
    let geometry = &dashes.meshes[0].geometry;
    let edge = geometry.vertices.iter().map(|p| p.x).fold(0_f32, f32::max);
    assert!((edge - 36.).abs() < 0.01);
    assert!(draw("Shape=Line 0,4,40,4 | StrokeDashes 0,0").is_err());
    assert!(draw("Shape=Line 0,4,40,4 | StrokeDashes 1,-2").is_err());
    Ok(())
}

fn area(drawing: &Drawing) -> f32 {
    let geometry = &drawing.meshes[0].geometry;
    geometry
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle.map(|i| geometry.vertices[i as usize]);
            (b - a).cross(c - a).abs() / 2.
        })
        .sum()
}

#[test]
fn combine_uses_parent_paint_and_consumes_operands() -> Result<()> {
    for (op, expected) in [
        ("Union", 150.),
        ("Intersect", 50.),
        ("XOR", 100.),
        ("Exclude", 50.),
    ] {
        let drawing = draw(&format!(
            "Shape=Rectangle 0,0,10,10 | Fill Color 87CEEB | StrokeWidth 0\nShape2=Rectangle 5,0,10,10\nShape3=Combine Shape | {op} Shape2 | Fill Color 000000"
        ))?;
        assert_eq!(drawing.meshes.len(), 1);
        assert_eq!(drawing.meshes[0].color.start, 0x87ceebff);
        assert!((area(&drawing) - expected).abs() < 0.001, "{op}");
    }
    Ok(())
}

#[test]
fn combine_supports_forward_references_transform_order_and_holes() -> Result<()> {
    let combined = draw(
        "Shape=Combine Shape3 | Exclude Shape4 | Union Shape5 | Offset 0,7\nShape2=Rectangle 0,0,1,1 | Fill Color FF0000 | StrokeWidth 0\nShape3=Rectangle 0,0,20,20 | Offset 10,0 | StrokeWidth 0\nShape4=Rectangle 5,5,10,10 | Offset 10,0\nShape5=Rectangle 18,8,4,4",
    )?;
    assert_eq!(combined.meshes.len(), 2);
    assert_eq!(combined.meshes[1].color.start, 0xff0000ff);
    assert_eq!((combined.width, combined.height), (30., 27.));
    assert!((area(&combined) - 316.).abs() < 0.001);
    Ok(())
}

#[test]
fn combined_paths_can_be_empty_or_reused() -> Result<()> {
    let base = "Shape=Rectangle 0,0,4,4 | StrokeWidth 0\nShape2=Rectangle 10,0,4,4\nShape3=Combine Shape | Intersect Shape2 | Rotate 45";
    let empty = draw(base)?;
    assert!(empty.meshes.is_empty());
    let combined = draw(&format!("{base}\nShape4=Combine Shape3 | Union Shape2"))?;
    assert!((area(&combined) - 16.).abs() < 0.001);
    let closed = draw(
        "Shape=Path P | StrokeWidth 0\nP=0,0 | LineTo 5,0 | LineTo 5,4\nShape2=Combine Shape",
    )?;
    assert!((area(&closed) - 10.).abs() < 0.001);
    Ok(())
}

#[test]
fn combine_rejects_unresolved_operands_and_unknown_operators() {
    for invalid in [
        "Shape2",
        "Shape0",
        "Shape | Intersect Shape2",
        "Shape | Subtract Shape",
    ] {
        assert!(
            draw(&format!(
                "Shape=Rectangle 1,2,3,4\nShape2=Combine {invalid}"
            ))
            .is_err()
        );
    }
}
