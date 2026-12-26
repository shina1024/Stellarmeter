use super::{Modifiers, components, gradient::Space, numbers};
use anyhow::{Result, ensure};
use lyon::{
    algorithms::aabb::bounding_box,
    math::{Angle, Transform, vector},
    path::Path,
};

pub(super) fn apply(path: Path, attrs: &Modifiers) -> Result<(Path, Space)> {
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
        let (op, anchor) = match (key.as_str(), args) {
            ("rotate", [angle, rest @ ..]) => (Transform::rotation(Angle::degrees(*angle)), rest),
            ("scale", [x, y, rest @ ..]) => (Transform::scale(*x, *y), rest),
            ("skew", [x, y, rest @ ..]) => (
                Transform::new(1., y.to_radians().tan(), x.to_radians().tan(), 1., 0., 0.),
                rest,
            ),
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
            [x, y, ..] => bounds.min + vector(*x, *y),
            _ => bounds.center(),
        };
        matrix = matrix
            .then_translate(-center.to_vector())
            .then(&op)
            .then_translate(center.to_vector());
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
