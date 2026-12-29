use super::{Modifiers, components, gradient::Space, numbers, value};
use crate::vector::Primitive;
use anyhow::{Result, ensure};
use lyon::{
    algorithms::aabb::bounding_box,
    math::{Transform, vector},
    path::Path,
};

pub(super) fn apply(
    path: Path,
    attrs: &Modifiers,
    primitive: Option<&Primitive>,
) -> Result<(Path, Space)> {
    let bounds = bounding_box(path.iter());
    let names = ["rotate", "scale", "skew", "offset"];
    if !names.iter().any(|key| attrs.contains_key(*key)) {
        return Ok((
            path,
            Space {
                bounds,
                transform: Transform::identity(),
            },
        ));
    }
    let half = attrs
        .get("strokewidth")
        .map_or(Ok(1.), |raw| value(raw))?
        .max(0.)
        * 0.5;
    let inset = match primitive {
        Some(Primitive::Line { from, to }) if from != to => {
            let dir = (*to - *from).normalize();
            vector(dir.y.abs(), dir.x.abs()) * half
        }
        _ => vector(half, half),
    };
    let mut order = Vec::new();
    if let Some(list) = attrs.get("transformorder") {
        for key in components(list).filter(|key| !key.is_empty()) {
            let key = key.to_ascii_lowercase();
            if !names.contains(&key.as_str()) || order.contains(&key) {
                crate::debug::push_log(
                    "Warning",
                    "Shape",
                    format!("Invalid or duplicate transform: {key}"),
                );
                continue;
            }
            order.push(key);
        }
    }
    for name in names {
        if !order.iter().any(|s| s == name) {
            order.push(name.to_string());
        }
    }
    let mut matrix = Transform::identity();
    for key in order {
        let Some(raw) = attrs.get(&key) else { continue };
        let fields = numbers(raw)?;
        let args = fields.as_slice();
        let anchor = match (key.as_str(), args) {
            ("rotate", [_, rest @ ..]) | ("scale" | "skew", [_, _, rest @ ..]) => rest,
            ("offset", [x, y, ..]) => {
                matrix = matrix.then_translate(vector(*x, *y));
                continue;
            }
            _ => {
                crate::debug::push_log("Warning", "Shape", format!("{key} has too few parameters"));
                continue;
            }
        };
        let center = match anchor {
            [x, y, ..] => bounds.min - inset + vector(*x, *y),
            _ => bounds.center(),
        };
        let pivot = windows_numerics::Vector2 {
            x: center.x,
            y: center.y,
        };
        let mut op = windows_numerics::Matrix3x2::identity();
        use windows::Win32::Graphics::Direct2D::{D2D1MakeRotateMatrix, D2D1MakeSkewMatrix};
        match key.as_str() {
            "rotate" => unsafe { D2D1MakeRotateMatrix(args[0], pivot, &mut op) },
            "skew" => unsafe { D2D1MakeSkewMatrix(args[0], args[1], pivot, &mut op) },
            _ => {
                op.m11 = args[0];
                op.m22 = args[1];
                op.m31 = center.x * (1. - args[0]);
                op.m32 = center.y * (1. - args[1]);
            }
        }
        matrix = matrix.then(&Transform::new(
            op.m11, op.m12, op.m21, op.m22, op.m31, op.m32,
        ));
    }
    let path = path.transformed(&matrix);
    let space = Space {
        bounds,
        transform: matrix,
    };
    let bounds = bounding_box(path.iter());
    ensure!(
        [bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y]
            .iter()
            .all(|c| c.abs() <= 1_000_000.),
        "invalid transformed shape"
    );
    Ok((path, space))
}
