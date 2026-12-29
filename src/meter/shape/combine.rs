use super::{Shape, modifiers, split, transform};
use crate::ini::Options;
use crate::vector::{Operand, Primitive};
use anyhow::{Context, Result, ensure};
use i_overlay::{
    core::{fill_rule::FillRule, overlay_rule::OverlayRule},
    float::{simplify::SimplifyShape, single::SingleFloatOverlay},
};
use lyon::{
    math::point,
    path::{Path, PathEvent, iterator::PathIterator},
    tessellation::FillRule as LyonRule,
};

type Contours = Vec<Vec<[f32; 2]>>;

fn source<'a, 's>(shapes: &'s mut [Option<Shape<'a>>], name: &str) -> Result<&'s Shape<'a>> {
    let normalized = name.to_ascii_lowercase();
    let suffix = normalized
        .strip_prefix("shape")
        .context("expected Shape reference")?
        .trim();
    let number = if suffix.is_empty() {
        1
    } else {
        suffix.parse::<usize>()?
    };
    let shape = number
        .checked_sub(1)
        .and_then(|i| shapes.get_mut(i))
        .and_then(Option::as_mut)
        .with_context(|| format!("missing or unresolved shape {name}"))?;
    shape.consumed = true;
    Ok(shape)
}

fn contours(shape: &Shape<'_>) -> Result<Contours> {
    let mut paths = Vec::new();
    let mut current = Vec::new();
    let mut points = 0;
    for event in shape.path.iter().flattened(0.05) {
        match event {
            PathEvent::Begin { at } | PathEvent::Line { to: at, .. } => {
                points += 1;
                ensure!(points <= 65_536, "shape is too complex to combine");
                current.push([at.x, at.y]);
            }
            PathEvent::End { .. } => {
                if current.len() >= 3 {
                    paths.push(std::mem::take(&mut current));
                }
                current.clear();
            }
            _ => unreachable!("flattened paths contain only line segments"),
        }
    }
    if paths.is_empty() {
        return Ok(paths);
    }
    let rule = match shape.rule {
        LyonRule::EvenOdd => FillRule::EvenOdd,
        LyonRule::NonZero => FillRule::NonZero,
    };
    Ok(paths.simplify_shape(rule).into_iter().flatten().collect())
}

fn path(contours: Contours) -> Path {
    let mut builder = Path::builder();
    for contour in contours {
        if let Some((&[x, y], rest)) = contour.split_first() {
            builder.begin(point(x, y));
            for &[x, y] in rest {
                builder.line_to(point(x, y));
            }
            builder.end(true);
        }
    }
    builder.build()
}

pub(super) fn build<'a>(
    opts: &'a Options,
    raw: &'a str,
    shapes: &mut [Option<Shape<'a>>],
) -> Result<Shape<'a>> {
    let mut parts = super::parts(raw);
    let (_, name) = split(parts.next().context("empty Combine")?)?;
    let parent = source(shapes, name)?;
    let attrs = parent.attrs.clone();
    let mut operands = parent.primitive.clone().map(|primitive| {
        vec![Operand {
            primitive,
            transform: parent.space.transform,
            operation: OverlayRule::Union,
        }]
    });
    let mut result = contours(parent)?;
    let mut transforms = Vec::new();
    for part in parts.filter(|s| !s.trim().is_empty()) {
        let (kind, args) = split(part)?;
        let operation = match kind.as_str() {
            "union" => OverlayRule::Union,
            "intersect" => OverlayRule::Intersect,
            "exclude" => OverlayRule::Difference,
            "xor" => OverlayRule::Xor,
            _ => {
                transforms.push(part);
                continue;
            }
        };
        let shape = source(shapes, args)?;
        if let (Some(list), Some(primitive)) = (&mut operands, &shape.primitive) {
            list.push(Operand {
                primitive: primitive.clone(),
                transform: shape.space.transform,
                operation,
            });
        } else {
            operands = None;
        }
        let child = contours(shape)?;
        result = result
            .overlay(&child, operation, FillRule::EvenOdd)
            .into_iter()
            .flatten()
            .collect();
    }
    let mut transform = modifiers(opts, transforms.into_iter())?;
    for key in transform.keys() {
        ensure!(
            matches!(
                key.as_str(),
                "rotate" | "scale" | "skew" | "offset" | "transformorder" | "fill"
            ) || key.starts_with("stroke"),
            "unknown Combine modifier {key}"
        );
    }
    if let Some(&width) = attrs.get("strokewidth") {
        transform.insert("strokewidth".into(), width);
    }
    let primitive = operands.map(|ops| Primitive::Combined(ops.into()));
    let (path, space) = transform::apply(path(result), &transform, primitive.as_ref())?;
    Ok(Shape {
        primitive,
        path,
        space,
        controls: Vec::new(),
        attrs,
        closed: true,
        rule: LyonRule::EvenOdd,
        consumed: false,
    })
}
