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
