mod caps;
mod combine;
mod dashes;
mod geometry;
mod gradient;
mod segments;
mod transform;

use super::fill::{Fill, color_value, components};
use crate::{
    ini::Options,
    measure::string::{parse_float, read_int},
    vector::Drawing,
};
use anyhow::{Context, Result, ensure};
use lyon::path::Path;
use lyon::tessellation::{FillRule, LineJoin, StrokeOptions};
use std::collections::HashMap;

type Modifiers<'a> = HashMap<String, &'a str>;

fn parts(raw: &str) -> impl Iterator<Item = &str> {
    super::fill::split_outside_formulas(raw, '|')
}

fn split(raw: &str) -> Result<(String, &str)> {
    let (name, args) = raw
        .trim()
        .split_once(char::is_whitespace)
        .with_context(|| format!("missing arguments for {raw}"))?;
    Ok((name.to_ascii_lowercase(), args.trim()))
}

fn value(raw: &str) -> Result<f32> {
    value_or(raw, 0.)
}

fn value_or(raw: &str, default: f32) -> Result<f32> {
    if super::pending_geometry(raw) {
        return Ok(0.);
    }
    let n = parse_float(raw, f64::from(default)) as f32;
    ensure!(n.abs() <= 1_000_000., "shape argument out of range");
    Ok(n)
}

fn integer(raw: &str) -> i32 {
    if super::pending_geometry(raw) {
        0
    } else {
        read_int(raw, 0)
    }
}

fn flag(raw: &str) -> bool {
    integer(raw) != 0
}

fn numbers(raw: &str) -> Result<Vec<f32>> {
    components(raw).map(value).collect()
}

fn named<'a>(opts: &'a Options, name: &str) -> Result<&'a str> {
    opts.get(&name.to_ascii_lowercase())
        .map(String::as_str)
        .with_context(|| format!("missing shape option {name}"))
}

fn modifiers<'a>(opts: &'a Options, parts: impl Iterator<Item = &'a str>) -> Result<Modifiers<'a>> {
    let mut result = Modifiers::new();
    for part in parts.filter(|s| !s.trim().is_empty()) {
        let (key, args) = split(part)?;
        if key == "extend" {
            for name in components(args) {
                let Some(raw) = opts.get(&name.to_ascii_lowercase()) else {
                    continue;
                };
                for item in self::parts(raw).filter(|s| !s.is_empty()) {
                    let (key, args) = split(item)?;
                    if key == "extend" {
                        crate::debug::push_log(
                            "Notice",
                            "Shape",
                            "Extend cannot be used recursively",
                        );
                        continue;
                    }
                    result.insert(key, args);
                }
            }
        } else {
            result.insert(key, args);
        }
    }
    Ok(result)
}

struct StrokeSettings {
    options: StrokeOptions,
    start: caps::Cap,
    end: caps::Cap,
    dash: caps::Cap,
}

fn stroke(attrs: &Modifiers) -> Result<StrokeSettings> {
    let mut settings = StrokeSettings {
        options: StrokeOptions::default()
            .with_line_join(LineJoin::MiterClip)
            .with_miter_limit(10.),
        start: caps::Cap::Flat,
        end: caps::Cap::Flat,
        dash: caps::Cap::Flat,
    };
    if let Some(width) = attrs.get("strokewidth") {
        let width = value(width)?;
        if width < 0. {
            crate::debug::push_log("Warning", "Shape", "StrokeWidth must not be negative");
        }
        settings.options.line_width = width.max(0.);
    }
    if let Some(start) = attrs.get("strokestartcap") {
        settings.start = caps::parse(start);
    }
    if let Some(end) = attrs.get("strokeendcap") {
        settings.end = caps::parse(end);
    }
    if let Some(dash) = attrs.get("strokedashcap") {
        settings.dash = caps::parse(dash);
    }
    if let Some(join) = attrs.get("strokelinejoin") {
        let mut parts = components(join);
        settings.options.line_join = match parts
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "miter" => LineJoin::MiterClip,
            "miterorbevel" => LineJoin::Miter,
            "bevel" => LineJoin::Bevel,
            "round" => LineJoin::Round,
            other => {
                crate::debug::push_log(
                    "Warning",
                    "Shape",
                    format!("Invalid line join style: {other}"),
                );
                LineJoin::MiterClip
            }
        };
        if let Some(limit) = parts.next() {
            let limit = value_or(limit, 10.)?;
            if limit >= 0. {
                settings.options.miter_limit = limit.max(1.);
            } else {
                crate::debug::push_log("Warning", "Shape", "Miter limit must be positive");
            }
        }
    }
    Ok(settings)
}

struct Shape<'a> {
    primitive: Option<crate::vector::Primitive>,
    path: Path,
    space: gradient::Space,
    controls: Vec<segments::Flags>,
    attrs: Modifiers<'a>,
    closed: bool,
    rule: FillRule,
    consumed: bool,
}

fn primitive<'a>(opts: &'a Options, raw: &'a str) -> Result<Shape<'a>> {
    let mut parts = parts(raw);
    let (kind, args) = split(parts.next().context("empty Shape")?)?;
    let attrs = modifiers(opts, parts)?;
    let mut controls = Vec::new();
    let mut primitive = None;
    let (path, closed) = geometry::build(opts, &kind, args, &mut controls, &mut primitive)?;
    let (path, space) = transform::apply(path, &attrs, primitive.as_ref())?;
    let rule = if kind == "path1" {
        FillRule::NonZero
    } else {
        FillRule::EvenOdd
    };
    Ok(Shape {
        primitive,
        path,
        space,
        controls,
        attrs,
        closed,
        rule,
        consumed: false,
    })
}

fn append(
    drawing: &mut Drawing,
    opts: &Options,
    shape: Shape<'_>,
    auto_size: &mut Option<(f32, f32)>,
) -> Result<()> {
    let Shape {
        primitive,
        path,
        mut space,
        controls,
        attrs,
        closed,
        rule,
        ..
    } = shape;
    let stroke = stroke(&attrs)?;
    let mut options = stroke.options;
    let pattern = attrs
        .get("strokedashes")
        .filter(|_| options.line_width > 0.);
    let native_stroke = crate::vector::ShapeStroke {
        custom: attrs.keys().any(|key| key.starts_with("stroke")),
        width: options.line_width,
        caps: [stroke.start, stroke.end, stroke.dash],
        join: options.line_join,
        limit: options.miter_limit,
        dashes: pattern
            .map(|list| numbers(list))
            .transpose()?
            .unwrap_or_default(),
        offset: attrs
            .get("strokedashoffset")
            .filter(|_| pattern.is_some())
            .map_or(Ok(0.), |raw| value(raw))?
            .max(0.),
    };
    let half = options.line_width / 2.;
    let bounds = match primitive {
        Some(crate::vector::Primitive::Rectangle { bounds, .. }) => bounds,
        Some(crate::vector::Primitive::Ellipse { center, radii }) => {
            lyon::math::Box2D::new(center - radii, center + radii)
        }
        _ => space.bounds,
    };
    space.bounds = bounds.inflate(half, half);
    if let Some(shape) = &primitive
        && ["fill", "stroke"]
            .iter()
            .filter_map(|key| attrs.get(*key))
            .any(|raw| {
                raw.split_whitespace()
                    .next()
                    .is_some_and(|s| s.to_ascii_lowercase().contains("gradient"))
            })
        && let Ok(bounds) =
            crate::view::stroke_bounds(shape, options.line_width, Some(&native_stroke), None)
    {
        space.bounds = bounds;
    }
    let fill = space.brush(opts, attrs.get("fill"), if closed { 0xffffffff } else { 0 })?;
    let fill_index = drawing.meshes.len();
    drawing.fill(&path, fill, rule)?;
    if let Some(primitive) = primitive.clone()
        && let Some(mesh) = drawing.meshes.get_mut(fill_index)
    {
        mesh.shape = Some(crate::vector::ShapeGeometry {
            primitive,
            transform: space.transform,
            stroke: None,
        });
    }
    let outline = space.brush(opts, attrs.get("stroke"), 0x000000ff)?;
    let (path, joins) =
        segments::outline(path, &controls, closed, attrs.contains_key("strokedashes"));
    let index = drawing.meshes.len();
    if pattern.is_some() {
        let dashed = dashes::cut(
            &path,
            &native_stroke.dashes,
            options.line_width,
            native_stroke.offset,
        )?;
        let joins = segments::dashed_joins(&path, &joins, &dashed.path);
        options = options.with_line_cap(stroke.dash.line());
        drawing.stroke_with_joins(&dashed.path, outline, &options, &joins, false)?;
        if stroke.dash == caps::Cap::Triangle {
            let brush = space.brush(opts, attrs.get("stroke"), 0x000000ff)?;
            caps::dashed_caps(&mut *drawing, &dashed, options.line_width, brush)?;
        }
    } else {
        let mut start = stroke.start;
        let mut end = stroke.end;
        if closed || controls.first().is_some_and(|f| f.hidden) {
            start = caps::Cap::Flat;
        }
        if closed || controls.last().is_some_and(|f| f.hidden) {
            end = caps::Cap::Flat;
        }
        options.start_cap = start.line();
        options.end_cap = end.line();
        drawing.stroke_with_joins(&path, outline, &options, &joins, true)?;
        if start == caps::Cap::Triangle || end == caps::Cap::Triangle {
            let brush = space.brush(opts, attrs.get("stroke"), 0x000000ff)?;
            caps::path_caps(&mut *drawing, &path, start, end, options.line_width, brush)?;
        }
    }
    // Direct2D strokes a collapsed rectangle even when Lyon emits no triangles.
    if drawing.meshes.len() == index
        && native_stroke.width > 0.
        && matches!(&primitive, Some(crate::vector::Primitive::Rectangle { bounds, .. }) if bounds.is_empty())
    {
        drawing.meshes.push(crate::vector::Mesh {
            fallback_only: false,
            shape: None,
            geometry: lyon::tessellation::VertexBuffers::new(),
            brush: space.brush(opts, attrs.get("stroke"), 0x000000ff)?,
        });
    }
    if let Some((w, h)) = auto_size {
        if let Some(shape) = &primitive
            && let Ok(bounds) = crate::view::stroke_bounds(
                shape,
                native_stroke.width,
                Some(&native_stroke),
                Some(space.transform),
            )
        {
            *w = w.max(bounds.max.x.ceil());
            *h = h.max(bounds.max.y.ceil());
        } else {
            *auto_size = None;
        }
    }
    if let Some(primitive) = primitive
        && let Some((mesh, caps)) = drawing.meshes[index..].split_first_mut()
    {
        mesh.shape = Some(crate::vector::ShapeGeometry {
            primitive,
            transform: space.transform,
            stroke: Some(native_stroke),
        });
        for cap in caps {
            cap.fallback_only = true;
        }
    }
    Ok(())
}

pub fn parse(
    opts: &Options,
    w: &mut f32,
    h: &mut f32,
    matrix: tiny_skia::Transform,
) -> Result<Drawing> {
    parse_with_regions(opts, w, h, matrix, crate::input::interactive(opts))
}

pub(super) fn parse_with_regions(
    opts: &Options,
    w: &mut f32,
    h: &mut f32,
    matrix: tiny_skia::Transform,
    interactive: bool,
) -> Result<Drawing> {
    let mut shapes = Vec::new();
    let mut combinations = Vec::new();
    let key = |index| {
        if index == 0 {
            "shape".to_owned()
        } else {
            format!("shape{}", index + 1)
        }
    };
    for index in 0.. {
        let name = key(index);
        let Some(raw) = opts.get(&name).filter(|s| !s.is_empty()) else {
            break;
        };
        if raw
            .split_whitespace()
            .next()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("combine"))
        {
            combinations.push((index, raw.as_str()));
            shapes.push(None);
        } else {
            shapes.push(Some(primitive(opts, raw).with_context(|| name)?));
        }
    }
    for (index, raw) in combinations {
        shapes[index] = Some(combine::build(opts, raw, &mut shapes).with_context(|| key(index))?);
    }
    let mut drawing = Drawing::shape(interactive);
    drawing.anti_alias = true;
    let defined = |key: &str| opts.get(key).is_some_and(|value| !value.is_empty());
    let measure = !defined("w") || !defined("h");
    let mut auto_size = measure.then_some((0., 0.));
    for (index, shape) in shapes.into_iter().enumerate() {
        if let Some(shape) = shape.filter(|s| !s.consumed) {
            append(&mut drawing, opts, shape, &mut auto_size).with_context(|| key(index))?;
        }
    }
    if measure {
        (*w, *h) = auto_size.unwrap_or((drawing.width, drawing.height));
    }
    drawing.cache_hitboxes(matrix)?;
    drawing.cache_texture()?;
    Ok(drawing)
}

#[cfg(test)]
mod tests;
