use super::*;
use crate::ini::Ini;

fn draw(options: &str) -> Result<Drawing> {
    let ini = Ini::parse(format!("[Test]\n{options}").as_bytes())?;
    let opts = ini.section("test")?;
    parse(opts, &mut 0., &mut 0., crate::meter::matrix::parse(opts)?)
}

#[test]
fn missing_either_dimension_recalculates_both_from_the_shape_bounds() -> Result<()> {
    for (dimensions, shape, expected) in [
        ("W=99", "Rectangle 10,10,43,32 | StrokeWidth 3", (55., 44.)),
        ("H=98", "Rectangle 10,12,42,42 | StrokeWidth 3", (54., 56.)),
        ("W=99\nH=98", "Rectangle 10,12,42,42", (99., 98.)),
        ("W=\nH=", "Rectangle 10,12,42,42", (53., 55.)),
        (
            "",
            "Ellipse 42,36,30,12 | Rotate 32 | StrokeWidth 5",
            (71., 58.),
        ),
        (
            "",
            "Rectangle 10,10,55,50 | StrokeWidth 8 | Stroke Color 00000000",
            (69., 64.),
        ),
        (
            "",
            "Path Test | StrokeWidth 7\nTest=10,10 | LineTo 88,10 | SetNoStroke 1 | LineTo 55,85 | ClosePath 1",
            (88., 85.),
        ),
    ] {
        let ini = Ini::parse(format!("[Test]\n{dimensions}\nShape={shape}").as_bytes())?;
        let opts = ini.section("test")?;
        let (mut w, mut h) = (99., 98.);
        parse(opts, &mut w, &mut h, crate::meter::matrix::parse(opts)?)?;
        assert_eq!((w, h), expected, "{dimensions} {shape}");
    }
    Ok(())
}

#[test]
fn logical_or_inside_a_shape_formula_preserves_later_modifiers() -> Result<()> {
    let drawing = draw(
        "Shape=Rectangle 0,0,10,5 | Extend Colors | StrokeWidth 0 | Offset 2,1\nColors=Fill Color 10,20,30,((0 || 1) ? 177 : 0)",
    )?;
    assert_eq!(drawing.meshes[0].brush.color().start, 0x0a141eb1);
    assert_eq!((drawing.width, drawing.height), (12., 6.));
    Ok(())
}

#[test]
fn paint_order_shared_modifiers_and_override() -> Result<()> {
    let drawing = draw(
        "Shape=Rectangle 0,0,80,40,9,4 | Extend Base, NoBorder | Fill Color FF0000\nShape2=Ellipse 90,30,15 | Extend Base\nBase=Fill Color 00FF00 | StrokeWidth 4 | Stroke Color 32,64,96,128\nNoBorder=StrokeWidth 0",
    )?;
    assert_eq!(drawing.meshes.len(), 3);
    assert_eq!(drawing.meshes[0].brush.color().start, 0xff0000ff);
    assert_eq!(drawing.meshes[1].brush.color().start, 0x00ff00ff);
    assert_eq!(drawing.meshes[2].brush.color().start, 0x20406080);
    assert!(drawing.width >= 107. && drawing.width <= 108.);
    assert!(drawing.height >= 47. && drawing.height <= 48.);
    Ok(())
}

#[test]
fn shape_drawings_are_always_antialiased() -> Result<()> {
    let plain = draw("Shape=Rectangle 0,0,10,10 | Fill Color FFFFFF")?;
    assert!(plain.anti_alias);
    assert!(plain.texture.is_none());
    let configured = draw("AntiAlias=0\nShape=Rectangle 0,0,10,10 | Fill Color FFFFFF")?;
    assert!(configured.anti_alias);
    assert!(configured.texture.is_none());
    let shape = "Shape=Ellipse 20.5,20.5,10.2 | Fill Color FFFFFF";
    let plain = draw(shape)?.rasterize()?.0;
    assert!(
        plain
            .pixels()
            .any(|pixel| pixel.0[3] > 0 && pixel.0[3] < 255)
    );
    Ok(())
}

#[test]
fn skin_antialias_option_does_not_disable_shape_antialiasing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Skin.ini");
    std::fs::write(
        &path,
        b"[Rainmeter]\n[Off]\nMeter=Shape\nW=10\nH=10\nShape=Ellipse 5,5,4 | Fill Color FFFFFF\n\
          [On]\nMeter=Shape\nAntiAlias=1\nW=10\nH=10\nShape=Ellipse 5,5,4 | Fill Color FFFFFF\n",
    )?;
    let skin = crate::skin::Skin::load(&path)?;
    let flags: Vec<_> = skin
        .layers
        .iter()
        .map(|layer| match &layer.meter.kind {
            crate::meter::Kind::Shape(drawing) => (drawing.anti_alias, drawing.texture.is_some()),
            _ => panic!("expected shape meter"),
        })
        .collect();
    assert_eq!(flags, [(true, false), (true, false)]);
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
    let d = draw("Shape=Rectangle 5,5,20,10 | StrokeWidth 0 | Scale 2,1,0 | Offset 10,10")?;
    assert_eq!((d.width, d.height), (a.width, a.height));
    Ok(())
}

#[test]
fn paths_and_curves_close_and_fill_only_when_requested() -> Result<()> {
    let drawing = draw(
        "Shape=Path Ridge | StrokeWidth 0\nRidge=0,20 | LineTo 15,10 | CurveTo 40,8,20,5 | ArcTo 60,10 | LineTo 60,45 | ClosePath 1\nShape2=Curve 10,10,50,10,15,-2,35,-2 | Stroke Color AABBCC\nShape3=Arc 0,30,60,30,*,*,*,*,*,1 | StrokeWidth 0 | Fill LinearGradient Sun\nSun=90 | AABBCC ; 0 | 223344 ; 1",
    )?;
    assert_eq!(drawing.meshes.len(), 3);
    assert!(matches!(
        drawing.meshes[2].brush,
        crate::vector::Brush::Gradient(_)
    ));
    assert!(drawing.texture.is_some());
    assert!(
        drawing
            .meshes
            .iter()
            .all(|mesh| !mesh.geometry.indices.is_empty())
    );
    Ok(())
}

#[test]
fn recoverable_modifiers_preserve_the_valid_parts_of_each_shape() -> Result<()> {
    let drawing = draw(
        "Shape=Rectangle 0,0,10,6 | Extend A | Offset 3,1 | TransformOrder Offset,Unknown,Offset | Scale 2\nA=Fill Color 0088FF | Extend B | StrokeWidth -1\nB=Fill Color FF0000",
    )?;
    assert_eq!(drawing.meshes.len(), 1);
    assert_eq!(drawing.meshes[0].brush.color().start, 0x0088ffff);
    assert_eq!((drawing.width, drawing.height), (13., 7.));
    let line = draw(
        "Shape=Line 0,4,40,4 | StrokeWidth 2 | StrokeDashes 3,2 | StrokeDashOffset -1 | StrokeDashCap Invalid | StrokeLineJoin Unknown,-2",
    )?;
    let edge = line.meshes[0]
        .geometry
        .vertices
        .iter()
        .map(|p| p.x)
        .fold(0_f32, f32::max);
    assert!((edge - 36.).abs() < 0.01);
    Ok(())
}

#[test]
fn invalid_shapes_are_reported_with_the_option_name() {
    for bad in [
        "Curve 1,2,3,4",
        "Ellipse 0,0,-10",
        "Path Missing",
        "Combine Shape | Union Shape3",
    ] {
        let error = draw(&format!("Shape=Line 1,1,3,3\nShape2={bad}"))
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "shape2");
    }
}

#[test]
fn invalid_shape_numbers_read_as_zero_like_rainmeter() -> Result<()> {
    assert!(draw("Shape=Rectangle abc,0,10,10").is_ok());
    assert!(draw("Shape=Rectangle 1e400,0,10,10").is_ok());
    Ok(())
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
        assert_eq!(drawing.meshes[0].brush.color().start, 0x87ceebff);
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
    assert_eq!(combined.meshes[1].brush.color().start, 0xff0000ff);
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

#[test]
fn blank_gradient_stop_and_short_hex_colors_start_white() -> Result<()> {
    assert_eq!(
        crate::meter::color(
            &Options::from([("fontcolor".into(), "0FF".into())]),
            "fontcolor",
            0
        )?,
        0xffffffff
    );
    let drawing = draw(
        "Shape=Rectangle 0,0,10,10 | Fill LinearGradient G | StrokeWidth 0\nG=0 |  ; 0 |  ; 0.5 | 0 ; 1",
    )?;
    assert_eq!(drawing.rasterize()?.0[(4, 4)].0, [255; 4]);
    Ok(())
}

#[test]
fn gradients_interpolate_all_stops_and_preserve_alpha() -> Result<()> {
    let drawing = draw(
        "Shape=Rectangle 0,0,101,21 | StrokeWidth 0 | Fill LinearGradient G\nG=180 | FF0000 ; 0 | 00FF0080 ; 0.5 | 0000FF ; 1",
    )?;
    let (image, x, y) = drawing.rasterize()?;
    assert_eq!((x, y), (0., 0.));
    assert!(image[(0, 10)][0] > 250);
    assert!(image[(100, 10)][2] > 250);
    let [r, g, b, a] = image[(50, 10)].0;
    assert!(r < 3 && g > 252 && b < 3 && (127..=129).contains(&a));

    let outside = draw("Shape=Rectangle 0,0,101,20 | StrokeWidth 0 | Fill LinearGradient G\nG=180 | FF0000 ; -0.5 | 00FF00 ; 0.5 | 0000FF ; 1.5")?.rasterize()?.0;
    assert!(outside[(0, 10)][0].abs_diff(126) < 3);
    assert!(outside[(100, 10)][2].abs_diff(126) < 3);
    Ok(())
}

#[test]
fn incomplete_gradient_stops_do_not_discard_the_rest_of_the_ramp() -> Result<()> {
    let image = draw("Shape=Rectangle 0,0,101,61 | StrokeWidth 0 | Fill RadialGradient Fade\nFade=0,0 | 0,0 | 50,30 | 102030FF ; 0 | 102030FF ; 0.5 | 10203000 ; 1")?.rasterize()?.0;
    assert_eq!(image[(60, 30)].0, [16, 32, 48, 255]);
    assert!(image[(98, 30)][3] < 30);
    Ok(())
}

#[test]
fn single_shape_gradient_stop_fades_to_the_opposite_end() -> Result<()> {
    for (position, left, right) in [(0, true, false), (1, false, true)] {
        let image = draw(&format!("Shape=Rectangle 0,0,101,15 | StrokeWidth 0 | Fill LinearGradient Fade\nFade=180 | FF0000 ; {position}"))?.rasterize()?.0;
        assert_eq!(image[(0, 7)][3] > 250, left);
        assert_eq!(image[(100, 7)][3] > 250, right);
        assert!(image[(50, 7)][3].abs_diff(128) < 3);
    }
    Ok(())
}

#[test]
fn radial_gradients_use_shape_center_offset_and_elliptical_radii() -> Result<()> {
    let image = draw(
        "Shape=Rectangle 10,10,91,61 | StrokeWidth 0 | Fill RadialGradient G\nG=5,0,*,*,40,20 | FFFFFF ; 0 | 000000 ; 1",
    )?.rasterize()?.0;
    assert!(image[(60, 40)][0] >= 254);
    assert!(image[(80, 40)][0].abs_diff(128) < 3);
    assert!(image[(60, 50)][0].abs_diff(128) < 3);
    assert_eq!(image[(60, 61)][0], 0);
    let shifted = draw(
        "Shape=Ellipse 40.5,40.5,40 | StrokeWidth 0 | Fill RadialGradient1 G\nG=0,0,-10,5 | FFFFFF ; 0 | 000000 ; 1",
    )?.rasterize()?.0;
    assert!(shifted[(30, 45)][0] > 250);
    assert!(shifted[(40, 40)][0] < 240);
    Ok(())
}

#[test]
fn gradient_strokes_rotate_and_gamma_changes_midpoint() -> Result<()> {
    let ramp = |kind: &str| -> Result<image::RgbaImage> {
        Ok(draw(&format!(
            "Shape=Line 10.5,50.5,90.5,50.5 | Rotate 90 | StrokeWidth 5 | Stroke {kind} G\nG=180 | 000000 ; 0 | FFFFFF ; 1",
        ))?.rasterize()?.0)
    };
    let dark = ramp("LinearGradient")?;
    let light = ramp("LinearGradient1")?;
    assert!(dark[(50, 15)][0] < 30 && dark[(50, 85)][0] > 224);
    assert!(dark[(50, 50)][0].abs_diff(128) < 3);
    assert!(light[(50, 50)][0].abs_diff(188) <= 1);
    assert_eq!(light[(45, 50)][3], 0);
    Ok(())
}

#[test]
fn gamma_gradients_match_rainmeter_over_a_colored_background() -> Result<()> {
    for (colors, quarter, middle) in [
        ("000000 ; 0 | FFFFFF ; 1", [137; 3], [188; 3]),
        ("FF000000 ; 0 | 0000FFFF ; 1", [70, 26, 72], [103, 17, 119]),
        ("F95C3680 ; 0 | 1859E480 ; 1", [119, 63, 90], [101, 63, 111]),
    ] {
        let image = draw(&format!(
            "Shape=Rectangle 0,0,256,16 | StrokeWidth 0 | Fill Color 132333\nShape2=Rectangle 0,0,256,16 | StrokeWidth 0 | Fill LinearGradient1 G\nG=180 | {colors}",
        ))?.rasterize()?.0;
        for (x, expected) in [(64, quarter), (128, middle)] {
            let pixel = image[(x, 8)].0;
            assert_eq!(pixel[3], 255);
            assert!(
                (0..3).all(|i| pixel[i].abs_diff(expected[i]) <= 2),
                "{colors} at {x}: {pixel:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn radial_gamma_gradient_preserves_alpha_and_dark_srgb_values() -> Result<()> {
    let image = draw(
        "Shape=Rectangle 0,0,201,21 | StrokeWidth 0 | Fill RadialGradient1 G\nG=0,0,0,0,100,10 | 00000080 ; 0 | FFFFFF80 ; 1",
    )?.rasterize()?.0;
    for (x, expected) in [(101, 25), (150, 188), (200, 255)] {
        let [r, g, b, a] = image[(x, 10)].0;
        assert_eq!(a, 128);
        assert!([r, g, b].iter().all(|v| v.abs_diff(expected) <= 2));
    }
    Ok(())
}

#[test]
fn invalid_gradients_and_oversized_surfaces_are_rejected() {
    for (kind, def) in [
        ("RadialGradient", "0 | 000000 ; 0"),
        ("RadialGradient", "0,0,0,0,-2,1 | 000000 ; 0"),
        ("LinearGradient", "45"),
        ("LinearGradient", "45 | FFFFFF"),
        ("LinearGradient1", "45 | 112233 ; NaN"),
    ] {
        assert!(
            draw(&format!(
                "Shape=Rectangle 0,0,20,20 | Fill {kind} G\nG={def}"
            ))
            .is_err()
        );
    }
    assert!(
        draw("Shape=Rectangle 0,0,20000,10 | Fill LinearGradient G\nG=0 | FF0000 ; 0").is_err()
    );
}

#[test]
fn path_segments_control_the_outline_without_cutting_out_the_fill() -> Result<()> {
    let drawing = draw(
        "Shape=Path P | Fill Color 254060 | StrokeWidth 8 | Stroke Color FF6633\nP=10,10 | LineTo 60,10 | SetNoStroke 1 | LineTo 60,40 | SetNoStroke 0 | LineTo 10,40 | ClosePath 1",
    )?;
    let (pixels, _, _) = drawing.rasterize()?;
    assert_eq!(pixels[(58, 25)].0, [0x25, 0x40, 0x60, 255]);
    assert_eq!(pixels[(59, 8)].0, [255, 102, 51, 255]);
    assert_eq!(pixels[(7, 7)].0, [255, 102, 51, 255]);
    assert_eq!(pixels[(7, 42)].0, [255, 102, 51, 255]);
    let no_close = draw(
        "Shape=Path1 P | Fill Color 254060 | StrokeWidth 8 | Stroke Color FF6633\nP=10,10 | LineTo 60,10 | LineTo 60,40 | LineTo 10,40 | SetNoStroke 1 | ClosePath 1",
    )?.rasterize()?.0;
    assert_eq!(no_close[(11, 25)][0], 0x25);
    assert_eq!(no_close[(62, 25)][0], 0xff);
    Ok(())
}

#[test]
fn set_round_join_applies_to_the_start_of_the_following_segment() -> Result<()> {
    let image = draw(
        "Shape=Path P | Fill Color 00000000 | StrokeWidth 16 | Stroke Color FFFFFF | Offset 4,4\nP=10,10 | LineTo 60,10 | SetRoundJoin 1 | LineTo 60,40 | SetRoundJoin 0 | LineTo 10,40 | ClosePath 1",
    )?.rasterize()?.0;
    assert_eq!(image[(6, 6)][3], 255);
    assert_eq!(image[(71, 6)][3], 0);
    assert_eq!(image[(68, 10)][3], 255);
    assert_eq!(image[(71, 51)][3], 255);
    Ok(())
}

#[test]
fn hidden_arc_segments_preserve_curves_and_all_hidden_paths_do_not_stroke() -> Result<()> {
    let drawing = draw(
        "Shape=Path P | StrokeWidth 2 | StrokeDashes 4,2\nP=10,10 | SetNoStroke 1 | ArcTo 60,10,25,10 | SetNoStroke 0 | CurveTo 90,10,75,20",
    )?;
    assert_eq!(drawing.meshes.len(), 1);
    assert!(
        drawing.meshes[0]
            .geometry
            .vertices
            .iter()
            .all(|p| p.x > 58.)
    );
    let hidden = draw(
        "Shape=Path P | StrokeWidth 3 | StrokeDashes 2,1\nP=10,10 | SetNoStroke 1 | LineTo 30,30",
    )?;
    assert!(hidden.meshes.is_empty());
    Ok(())
}

#[test]
fn segment_gaps_have_flat_ends_and_restart_the_dash_pattern() -> Result<()> {
    let spec = "Shape=Path P | StrokeWidth 6 | StrokeStartCap Round | StrokeEndCap Square\nP=10,10 | LineTo 27,10 | SetNoStroke 1 | LineTo 42,10 | SetNoStroke 0 | LineTo 64,10";
    let flat = draw(spec)?.rasterize()?.0;
    assert_eq!(flat[(8, 10)][3], 255);
    assert_eq!(flat[(28, 10)][3], 0);
    assert_eq!(flat[(40, 10)][3], 0);
    assert_eq!(flat[(65, 10)][3], 255);
    let dashed = draw(&spec.replace("\nP=", " | StrokeDashes 2,2\nP="))?
        .rasterize()?
        .0;
    assert_eq!(dashed[(43, 10)][3], 255);
    assert_eq!(dashed[(55, 10)][3], 0);
    Ok(())
}

#[test]
fn triangle_caps_render_on_open_path_ends() -> Result<()> {
    let (image, origin_x, origin_y) = draw(
        "Shape=Line 20,20,60,20 | StrokeWidth 20 | Stroke Color FFFFFF | StrokeStartCap Triangle | StrokeEndCap Triangle",
    )?
    .rasterize()?;
    let alpha = |x: f32, y: f32| image.get_pixel((x - origin_x) as u32, (y - origin_y) as u32)[3];
    assert_eq!(alpha(15., 20.), 255);
    assert_eq!(alpha(15., 12.), 0);
    assert_eq!(alpha(65., 20.), 255);
    assert_eq!(alpha(65., 12.), 0);
    Ok(())
}

#[test]
fn triangle_dash_cap_turns_a_zero_length_dash_into_a_diamond() -> Result<()> {
    let (image, origin_x, origin_y) = draw(
        "Shape=Line 10,10,50,10 | StrokeWidth 10 | Stroke Color FFFFFF | StrokeDashes 0,2 | StrokeDashCap Triangle",
    )?
    .rasterize()?;
    let alpha = |x: f32, y: f32| image.get_pixel((x - origin_x) as u32, (y - origin_y) as u32)[3];
    assert_eq!(alpha(10., 10.), 255);
    assert!(alpha(10., 6.) > 0);
    assert!(alpha(10., 14.) > 0);
    assert_eq!(alpha(10., 4.), 0);
    assert!(alpha(6., 10.) > 0);
    assert!(alpha(14., 10.) > 0);
    assert_eq!(alpha(4., 10.), 0);
    assert_eq!(alpha(16., 10.), 0);
    Ok(())
}

fn hits(drawing: &Drawing, x: f32, y: f32) -> bool {
    drawing
        .hitboxes
        .iter()
        .flatten()
        .any(|&[left, top, w, h]| (left..left + w).contains(&x) && (top..top + h).contains(&y))
}

#[test]
fn miter_clipping_does_not_extend_round_caps_or_forced_round_joins() -> Result<()> {
    let drawing = draw(
        "Shape=Path P | StrokeWidth 10 | StrokeLineJoin Miter,2 | StrokeStartCap Round | StrokeEndCap Round\nP=10,20 | SetRoundJoin 1 | LineTo 70,30 | LineTo 10,40",
    )?;
    for vertex in &drawing.meshes[0].geometry.vertices {
        assert!((4.99..=75.01).contains(&vertex.x), "{vertex:?}");
    }
    Ok(())
}

#[test]
fn sharp_joins_match_direct2d_widened_bounds_and_hit_tests() -> Result<()> {
    for (join, limit, right, hit) in [
        ("Miter", 1, 75., false),
        ("Miter", 2, 80., true),
        ("Miter", 4, 90., true),
        ("Miter", 10, 100.4138, true),
        ("MiterOrBevel", 2, 70.822, false),
        ("MiterOrBevel", 4, 70.822, false),
        ("MiterOrBevel", 10, 100.4138, true),
        ("Bevel", 10, 70.822, false),
    ] {
        for path in [
            "10,20 | LineTo 70,30 | LineTo 10,40",
            "10,40 | LineTo 70,30 | LineTo 10,20",
        ] {
            let drawing = draw(&format!(
                "LeftMouseUpAction=[!Redraw]\nShape=Path P | StrokeWidth 10 | StrokeLineJoin {join},{limit}\nP={path}"
            ))?;
            let edge = drawing
                .meshes
                .iter()
                .flat_map(|mesh| &mesh.geometry.vertices)
                .map(|point| point.x)
                .fold(0., f32::max);
            assert!((edge - right).abs() < 0.01, "{join} {limit} {path}: {edge}");
            assert_eq!(hits(&drawing, 77., 30.), hit, "{join} {limit}");
        }
    }
    Ok(())
}

#[test]
fn invalid_miter_limit_falls_back_to_ten() -> Result<()> {
    let edge = |limit: &str| -> Result<f32> {
        let drawing = draw(&format!(
            "Shape=Path P | StrokeWidth 10 | StrokeLineJoin Miter,{limit}\nP=10,20 | LineTo 70,30 | LineTo 10,40"
        ))?;
        Ok(drawing
            .meshes
            .iter()
            .flat_map(|mesh| &mesh.geometry.vertices)
            .map(|point| point.x)
            .fold(0., f32::max))
    };
    assert!((edge("invalid")? - edge("10")?).abs() < 0.01);
    Ok(())
}

#[test]
fn extra_shape_arguments_are_ignored() -> Result<()> {
    for shape in [
        "Rectangle 0,0,10,10,2,2,99",
        "Ellipse 5,5,4,3,99",
        "Line 0,0,10,0,99",
        "Arc 0,0,10,0,5,5,0,0,0,0,99",
        "Curve 0,0,10,0,5,5,6,6,1,99",
    ] {
        assert!(draw(&format!("Shape={shape}")).is_ok(), "{shape}");
    }
    Ok(())
}

#[test]
fn shape_flags_use_integer_parsing() -> Result<()> {
    let path = draw(
        "Shape=Path P | Fill Color FFFFFF | StrokeWidth 0\nP=0,0 | SetNoStroke 0.5 | LineTo 10,0 | LineTo 0,10 | ClosePath 0.5",
    )?;
    let crate::vector::Primitive::Path {
        closed, commands, ..
    } = &path.meshes[0].shape.as_ref().unwrap().primitive
    else {
        panic!("expected path primitive");
    };
    assert!(!closed);
    assert!(commands.iter().any(|command| matches!(
        command,
        crate::vector::PathCommand::Flags {
            hidden: false,
            round: false
        }
    )));

    let arc = draw("Shape=Arc 0,0,10,0,5,5,0,0.5,0.5,0.5 | Fill Color FFFFFF | StrokeWidth 0")?;
    let crate::vector::Primitive::Path {
        closed, commands, ..
    } = &arc.meshes[0].shape.as_ref().unwrap().primitive
    else {
        panic!("expected arc primitive");
    };
    assert!(!closed);
    assert!(matches!(
        commands[0],
        crate::vector::PathCommand::Arc {
            clockwise: true,
            large: false,
            ..
        }
    ));
    Ok(())
}

#[test]
fn hit_testing_follows_combined_geometry_instead_of_meter_bounds() -> Result<()> {
    let ring = draw(
        "W=40\nH=40\nLeftMouseUpAction=[!Redraw]\nShape=Ellipse 60,60,55 | StrokeWidth 0\nShape2=Ellipse 60,60,30\nShape3=Combine Shape | Exclude Shape2",
    )?;
    assert!(!hits(&ring, 9., 9.));
    assert!(hits(&ring, 18., 60.));
    assert!(!hits(&ring, 60., 60.));
    assert!(hits(&ring, 105., 60.));
    Ok(())
}

#[test]
fn hit_testing_keeps_transparent_geometry_and_signed_origins() -> Result<()> {
    let rect = draw(
        "MouseOverAction=[!Redraw]\nShape=Rectangle -24,-7,73,30 | Fill Color 00000000 | StrokeWidth 0",
    )?;
    assert!(rect.meshes.is_empty());
    assert!(hits(&rect, -12., -4.));
    assert_eq!(rect.hitboxes.as_deref(), Some(&[[-24., -7., 74., 31.]][..]));
    assert!(hits(&rect, 49., 23.));
    assert!(!hits(&rect, 50., 23.));
    let stroke = draw("MouseScrollDownAction=[!Redraw]\nShape=Line 0,10,30,10 | StrokeWidth 4")?;
    assert!(hits(&stroke, 15., 11.));
    assert!(!hits(&stroke, 15., 13.));
    let passive = draw("Shape=Ellipse 10,10,12")?;
    assert!(passive.hitboxes.is_none());
    Ok(())
}

#[test]
fn shape_hits_apply_the_meter_matrix_before_the_shape_offset() -> Result<()> {
    let drawing = draw(
        "TransformationMatrix=2;0;0;1;5;0\nLeftMouseUpAction=[!Redraw]\nShape=Rectangle 0,0,10,20 | Offset 30,0 | StrokeWidth 0",
    )?;
    assert!(hits(&drawing, 36., 5.));
    assert!(!hits(&drawing, 66., 5.));
    Ok(())
}

#[test]
fn ellipse_hits_use_integer_mouse_coordinates_at_both_edges() -> Result<()> {
    let drawing = draw(
        "MouseOverAction=[!Redraw]\nShape=Ellipse 20,20,10.25 | StrokeWidth 0 | Fill Color 00000000",
    )?;
    assert!(hits(&drawing, 30., 20.));
    assert!(hits(&drawing, 10., 20.));
    assert!(!hits(&drawing, 30., 24.));
    Ok(())
}

#[test]
fn shape_mouse_matrix_uses_local_points_before_adding_the_meter_position() -> Result<()> {
    let drawing = draw(
        "X=100\nY=80\nTransformationMatrix=2;0;0;1;5;0\nLeftMouseUpAction=[!Redraw]\nShape=Rectangle 0,0,40,52,4 | StrokeWidth 0",
    )?;
    assert!(hits(&drawing, 17., 25.));
    assert!(hits(&drawing, 62., 25.));
    assert!(!hits(&drawing, 125., 25.));
    Ok(())
}
