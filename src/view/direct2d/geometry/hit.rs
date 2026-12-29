use super::*;

struct HitGeometry {
    geometry: ID2D1Geometry,
    matrix: Matrix3x2,
    stroke: Option<(f32, Option<ID2D1StrokeStyle1>)>,
    bounds: D2D_RECT_F,
}

impl HitGeometry {
    fn contains(&self, point: Vector2) -> Result<bool> {
        let tolerance = D2D1_DEFAULT_FLATTENING_TOLERANCE;
        let matrix = Some(std::ptr::from_ref(&self.matrix));
        unsafe {
            let hit = match &self.stroke {
                Some((width, style)) => self.geometry.StrokeContainsPoint(
                    point,
                    *width,
                    style.as_deref(),
                    matrix,
                    tolerance,
                )?,
                None => self.geometry.FillContainsPoint(point, matrix, tolerance)?,
            };
            Ok(hit.as_bool())
        }
    }
}

pub(crate) fn shape_mask(
    meshes: &[Mesh],
    transform: tiny_skia::Transform,
) -> Result<(tiny_skia::Mask, f32, f32)> {
    let devices = Devices::current();
    let device = devices.get()?;
    let meter = Matrix3x2 {
        m11: transform.sx,
        m12: transform.ky,
        m21: transform.kx,
        m22: transform.sy,
        m31: transform.tx,
        m32: transform.ty,
    };
    let mut builder = Geometry::new(&device.factory);
    let mut shapes = Vec::new();
    let (mut x, mut y) = (f32::INFINITY, f32::INFINITY);
    let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for mesh in meshes.iter().filter(|mesh| !mesh.fallback_only) {
        let shape = mesh.shape.as_ref().context("missing native shape")?;
        let geometry = builder.primitive(&shape.primitive)?;
        let matrix = meter * affine(shape.transform);
        let stroke = shape
            .stroke
            .as_ref()
            .map(|s| s.style(&device.factory).map(|style| (s.width, style)))
            .transpose()?;
        let bounds = unsafe {
            match &stroke {
                Some((width, style)) => geometry.GetWidenedBounds(
                    *width,
                    style.as_deref(),
                    Some(&matrix),
                    D2D1_DEFAULT_FLATTENING_TOLERANCE,
                )?,
                None => geometry.GetBounds(Some(&matrix))?,
            }
        };
        if bounds.right < bounds.left || bounds.bottom < bounds.top {
            continue;
        }
        x = x.min(bounds.left.floor() - 1.);
        y = y.min(bounds.top.floor() - 1.);
        right = right.max(bounds.right.ceil() + 1.);
        bottom = bottom.max(bounds.bottom.ceil() + 1.);
        shapes.push(HitGeometry {
            geometry,
            matrix,
            stroke,
            bounds,
        });
    }
    let size = D2D_SIZE_U {
        width: (right - x + 1.) as u32,
        height: (bottom - y + 1.) as u32,
    };
    raster::check_size(size.width, size.height)?;
    let coverage = device.with_canvas(1., |canvas| {
        canvas.render_to_image(size, |_| unsafe {
            let dc = canvas.dc;
            let brush = dc.CreateSolidColorBrush(&color(0xffffffff), None)?;
            let edge = dc.CreateSolidColorBrush(&color(0x00000080), None)?;
            let solid = fixed_stroke(&device.factory, None)?;
            // Center each pixel on an integer mouse position. Only solid white is a definite hit.
            let offset = Matrix3x2::translation(0.5 - x, 0.5 - y);
            dc.BeginDraw();
            dc.Clear(None);
            for shape in &shapes {
                dc.SetTransform(&(shape.matrix * offset));
                if let Some((width, style)) = &shape.stroke {
                    dc.DrawGeometry(&shape.geometry, &brush, *width, style.as_deref());
                } else {
                    dc.FillGeometry(&shape.geometry, &brush, None);
                }
            }
            // Mark subpixel edges for exact testing without changing dash lengths or cap styles.
            for shape in &shapes {
                if shape.stroke.as_ref().is_none_or(|(width, _)| *width < 1.) {
                    dc.SetTransform(&(shape.matrix * offset));
                    dc.DrawGeometry(&shape.geometry, &edge, 1., &solid);
                }
            }
            dc.EndDraw(None, None)?;
            Ok(())
        })
    })?;
    let mut mask =
        tiny_skia::Mask::new(size.width, size.height).context("invalid shape hit mask")?;
    for ((i, j, pixel), hit) in coverage.enumerate_pixels().zip(mask.data_mut()) {
        match pixel.0 {
            [_, _, _, 0] => continue,
            [255, _, _, 255] => *hit = 255,
            _ => {
                let point = Vector2 {
                    x: x + i as f32,
                    y: y + j as f32,
                };
                for shape in &shapes {
                    let b = shape.bounds;
                    if point.x >= b.left - 1.
                        && point.x <= b.right + 1.
                        && point.y >= b.top - 1.
                        && point.y <= b.bottom + 1.
                        && shape.contains(point)?
                    {
                        *hit = 255;
                        break;
                    }
                }
            }
        }
    }
    Ok((mask, x, y))
}

#[test]
fn cached_mouse_regions_follow_direct2d_at_integer_points() -> Result<()> {
    let devices = Devices::current();
    let factory = &devices.get()?.factory;
    for definition in [
        "Line 4,8,45,32 | StrokeWidth 3 | StrokeDashes 2,1 | StrokeDashCap Round",
        "Curve 4,8,44,36,42,4,8,40 | StrokeWidth 2.5 | Fill Color AAEECC",
        "Ellipse 24,20,14,9 | Rotate 28 | StrokeWidth 3.25",
        "Rectangle 5,5,32,28,7 | StrokeWidth 1 | StrokeDashes 2,2",
        "Line 8,15,40,15 | StrokeWidth 0.1",
        "Line 8,15,40,15 | StrokeWidth 0.1 | StrokeDashes 10,10",
        "Rectangle 10,4,0.05,32 | StrokeWidth 0",
        "Ellipse 25,19,10,10 | Scale 1.8,0.5 | StrokeWidth 5",
        "Line 6,24,39,9 | Scale 1.2,1.5 | StrokeWidth 4 | StrokeEndCap Triangle",
        "Line 5,18,40,18 | StrokeWidth 3 | StrokeDashes 1,2 | StrokeDashCap Triangle",
    ] {
        let ini = crate::ini::Ini::parse(
            format!("[Test]\nMeter=Shape\nLeftMouseUpAction=[!Redraw]\nShape={definition}")
                .as_bytes(),
        )?;
        let meter = crate::meter::Meter::parse(ini.section("test")?, None, &Default::default())?;
        let Kind::Shape(drawing) = meter.kind else {
            unreachable!()
        };
        let boxes = drawing.hitboxes.as_ref().unwrap();
        let mut shapes = Vec::new();
        for shape in drawing.meshes.iter().filter_map(|mesh| mesh.shape.as_ref()) {
            let geometry = Geometry::new(factory).primitive(&shape.primitive)?;
            let matrix = affine(shape.transform);
            let stroke = shape
                .stroke
                .as_ref()
                .map(|s| s.style(factory).map(|style| (s.width, style)))
                .transpose()?;
            shapes.push(HitGeometry {
                geometry,
                matrix,
                stroke,
                bounds: D2D_RECT_F::default(),
            });
        }
        let mut mismatches = Vec::new();
        for j in 0..46 {
            for i in 0..50 {
                let (x, y) = (i as f32, j as f32);
                let cached = boxes
                    .iter()
                    .any(|&[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y));
                let expected = shapes
                    .iter()
                    .any(|shape| shape.contains(Vector2 { x, y }).unwrap());
                if cached != expected {
                    mismatches.push((i, j, expected));
                }
            }
        }
        assert!(
            mismatches.is_empty(),
            "{definition}: {:?}",
            &mismatches[..mismatches.len().min(12)]
        );
    }
    Ok(())
}
