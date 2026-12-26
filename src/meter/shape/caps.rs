use super::dashes::Dashed;
use crate::vector::{Brush, Drawing};
use anyhow::Result;
use lyon::{
    math::{Point, Vector},
    path::{Path, PathEvent, path::Builder},
    tessellation::{FillRule, LineCap},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Cap {
    Flat,
    Round,
    Square,
    Triangle,
}

impl Cap {
    pub(super) fn line(self) -> LineCap {
        match self {
            Self::Flat => LineCap::Butt,
            Self::Round => LineCap::Round,
            Self::Square => LineCap::Square,
            Self::Triangle => LineCap::Butt,
        }
    }
}

pub(super) fn parse(raw: &str) -> Cap {
    match raw.to_ascii_lowercase().as_str() {
        "flat" => Cap::Flat,
        "round" => Cap::Round,
        "square" => Cap::Square,
        "triangle" => Cap::Triangle,
        _ => {
            crate::debug::push_log("Error", "Shape", format!("Invalid cap style: {raw}"));
            Cap::Flat
        }
    }
}

fn nonzero(vector: Vector) -> Option<Vector> {
    (vector.x * vector.x + vector.y * vector.y > 1e-12).then_some(vector)
}

fn normalize(vector: Vector) -> Option<Vector> {
    let length = (vector.x * vector.x + vector.y * vector.y).sqrt();
    (length > 1e-6).then(|| vector / length)
}

fn initial_tangent(event: &PathEvent) -> Vector {
    match *event {
        PathEvent::Line { from, to } => to - from,
        PathEvent::Quadratic { from, ctrl, to } => {
            let tangent = ctrl - from;
            if nonzero(tangent).is_some() {
                tangent
            } else {
                to - from
            }
        }
        PathEvent::Cubic {
            from,
            ctrl1,
            ctrl2,
            to,
        } => {
            let first = ctrl1 - from;
            if nonzero(first).is_some() {
                first
            } else {
                let second = ctrl2 - from;
                if nonzero(second).is_some() {
                    second
                } else {
                    to - from
                }
            }
        }
        _ => Vector::zero(),
    }
}

fn final_tangent(event: &PathEvent) -> Vector {
    match *event {
        PathEvent::Line { from, to } => to - from,
        PathEvent::Quadratic { from, ctrl, to } => {
            let tangent = to - ctrl;
            if nonzero(tangent).is_some() {
                tangent
            } else {
                to - from
            }
        }
        PathEvent::Cubic {
            from,
            ctrl1,
            ctrl2,
            to,
        } => {
            let last = to - ctrl2;
            if nonzero(last).is_some() {
                last
            } else {
                let first = to - ctrl1;
                if nonzero(first).is_some() {
                    first
                } else {
                    to - from
                }
            }
        }
        _ => Vector::zero(),
    }
}

struct Subpath {
    start: Point,
    start_tangent: Option<Vector>,
    end: Point,
    end_tangent: Option<Vector>,
    closed: bool,
}

fn subpaths(path: &Path) -> Vec<Subpath> {
    let mut result = Vec::new();
    let mut current: Option<Subpath> = None;
    for event in path.iter() {
        match event {
            PathEvent::Begin { at } => {
                current = Some(Subpath {
                    start: at,
                    start_tangent: None,
                    end: at,
                    end_tangent: None,
                    closed: false,
                });
            }
            PathEvent::End { last, close, .. } => {
                if let Some(mut subpath) = current.take() {
                    subpath.end = last;
                    subpath.closed = close;
                    result.push(subpath);
                }
            }
            _ => {
                if let Some(subpath) = current.as_mut() {
                    if subpath.start_tangent.is_none() {
                        subpath.start_tangent = nonzero(initial_tangent(&event));
                    }
                    if let Some(tangent) = nonzero(final_tangent(&event)) {
                        subpath.end_tangent = Some(tangent);
                    }
                    subpath.end = event.to();
                }
            }
        }
    }
    result
}

fn add_triangle(builder: &mut Builder, point: Point, direction: Vector, width: f32) {
    let half = width / 2.;
    let normal = Vector::new(-direction.y, direction.x) * half;
    let apex = point + direction * half;
    builder.begin(point + normal);
    builder.line_to(point - normal);
    builder.line_to(apex);
    builder.end(true);
}

pub(super) fn path_caps(
    drawing: &mut Drawing,
    path: &Path,
    start: Cap,
    end: Cap,
    width: f32,
    brush: Brush,
) -> Result<()> {
    if start != Cap::Triangle && end != Cap::Triangle {
        return Ok(());
    }
    let subpaths = subpaths(path);
    let Some(first) = subpaths.first() else {
        return Ok(());
    };
    let Some(last) = subpaths.last() else {
        return Ok(());
    };
    let mut builder = Path::builder();
    let mut any = false;
    if start == Cap::Triangle
        && !first.closed
        && let Some(tangent) = first.start_tangent.and_then(normalize)
    {
        add_triangle(&mut builder, first.start, -tangent, width);
        any = true;
    }
    if end == Cap::Triangle
        && !last.closed
        && let Some(tangent) = last.end_tangent.and_then(normalize)
    {
        add_triangle(&mut builder, last.end, tangent, width);
        any = true;
    }
    if any {
        drawing.fill(&builder.build(), brush, FillRule::NonZero)?;
    }
    Ok(())
}

pub(super) fn dashed_caps(
    drawing: &mut Drawing,
    dashed: &Dashed,
    width: f32,
    brush: Brush,
) -> Result<()> {
    let mut builder = Path::builder();
    let mut any = false;
    for (index, subpath) in subpaths(&dashed.path).iter().enumerate() {
        let fallback = dashed.zero_tangents.get(index).copied().flatten();
        if let Some(tangent) = subpath.start_tangent.or(fallback).and_then(normalize) {
            add_triangle(&mut builder, subpath.start, -tangent, width);
            any = true;
        }
        if let Some(tangent) = subpath.end_tangent.or(fallback).and_then(normalize) {
            add_triangle(&mut builder, subpath.end, tangent, width);
            any = true;
        }
    }
    if any {
        drawing.fill(&builder.build(), brush, FillRule::NonZero)?;
    }
    Ok(())
}
