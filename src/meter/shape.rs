mod combine;
mod dashes;
mod geometry;
mod transform;

use super::fill::{Fill, color_value, components};
use crate::{formula::number, ini::Options, vector::Drawing};
use anyhow::{Context, Result, bail, ensure};
use lyon::path::Path;
use lyon::tessellation::{FillRule, LineCap, LineJoin, StrokeOptions};
use std::collections::HashMap;

type Modifiers<'a> = HashMap<String, &'a str>;

fn split(raw: &str) -> Result<(String, &str)> {
    let (name, args) = raw
        .trim()
        .split_once(char::is_whitespace)
        .with_context(|| format!("missing arguments for {raw}"))?;
    Ok((name.to_ascii_lowercase(), args.trim()))
}

fn value(raw: &str) -> Result<f32> {
    let n = number(raw)? as f32;
    ensure!(n.abs() <= 1_000_000., "shape argument out of range");
    Ok(n)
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
                for item in named(opts, name)?.split('|') {
                    let (key, args) = split(item)?;
                    ensure!(key != "extend", "nested Extend is not supported");
                    result.insert(key, args);
                }
            }
        } else {
            result.insert(key, args);
        }
    }
    Ok(result)
}

fn brush(opts: &Options, raw: Option<&&str>, default: u32) -> Result<Fill> {
    let Some(raw) = raw else {
        return Ok(Fill::solid(default));
    };
    let (kind, args) = split(raw)?;
    match kind.as_str() {
        "color" => Ok(Fill::solid(color_value(args)?)),
        "lineargradient" => {
            let mut parts = named(opts, args)?.split('|').map(str::trim);
            let angle = value(parts.next().unwrap_or_default())?;
            let stops = parts
                .map(|stop| {
                    let (color, pos) = stop
                        .split_once(';')
                        .context("expected gradient color and position")?;
                    Ok((color_value(color.trim())?, value(pos)?))
                })
                .collect::<Result<Vec<_>>>()?;
            let [(start, 0.), (end, 1.)] = stops.as_slice() else {
                bail!("linear gradient requires stops at 0 and 1")
            };
            Ok(Fill {
                start: *start,
                end: *end,
                angle: (angle + 180.).rem_euclid(360.),
            })
        }
        _ => bail!("unsupported shape brush {kind}"),
    }
}

fn cap(raw: &str) -> Result<LineCap> {
    Ok(match raw.to_ascii_lowercase().as_str() {
        "flat" => LineCap::Butt,
        "round" => LineCap::Round,
        "square" => LineCap::Square,
        _ => bail!("unsupported cap {raw}"),
    })
}

fn stroke(attrs: &Modifiers) -> Result<StrokeOptions> {
    let mut stroke = StrokeOptions::default().with_miter_limit(10.);
    if let Some(width) = attrs.get("strokewidth") {
        stroke.line_width = value(width)?;
    }
    if let Some(start) = attrs.get("strokestartcap") {
        stroke.start_cap = cap(start)?;
    }
    if let Some(end) = attrs.get("strokeendcap") {
        stroke.end_cap = cap(end)?;
    }
    if let Some(join) = attrs.get("strokelinejoin") {
        let mut parts = components(join);
        stroke.line_join = match parts
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "miter" | "miterorbevel" => LineJoin::Miter,
            "bevel" => LineJoin::Bevel,
            "round" => LineJoin::Round,
            other => bail!("unsupported stroke join {other}"),
        };
        if let Some(limit) = parts.next() {
            stroke.miter_limit = value(limit)?.max(1.);
        }
    }
    Ok(stroke)
}

struct Shape<'a> {
    path: Path,
    attrs: Modifiers<'a>,
    closed: bool,
    rule: FillRule,
    consumed: bool,
}

fn primitive<'a>(opts: &'a Options, raw: &'a str) -> Result<Shape<'a>> {
    let mut parts = raw.split('|');
    let (kind, args) = split(parts.next().context("empty Shape")?)?;
    let attrs = modifiers(opts, parts)?;
    let (path, closed) = geometry::build(opts, &kind, args)?;
    let path = transform::apply(path, &attrs)?;
    let rule = if kind == "path1" {
        FillRule::NonZero
    } else {
        FillRule::EvenOdd
    };
    Ok(Shape {
        path,
        attrs,
        closed,
        rule,
        consumed: false,
    })
}

fn append(drawing: &mut Drawing, opts: &Options, shape: Shape<'_>) -> Result<()> {
    let Shape {
        path,
        attrs,
        closed,
        rule,
        ..
    } = shape;
    let fill = brush(opts, attrs.get("fill"), if closed { 0xffffffff } else { 0 })?;
    drawing.fill(&path, fill, rule)?;
    let outline = brush(opts, attrs.get("stroke"), 0x000000ff)?;
    let mut stroke = stroke(&attrs)?;
    if let Some(list) = attrs.get("strokedashes")
        && stroke.line_width > 0.
    {
        let cap = cap(attrs.get("strokedashcap").copied().unwrap_or("flat"))?;
        let offset = attrs
            .get("strokedashoffset")
            .map_or(Ok(0.), |raw| value(raw))?;
        let path = dashes::cut(&path, numbers(list)?, stroke.line_width, offset)?;
        stroke = stroke.with_line_cap(cap);
        drawing.stroke(&path, outline, &stroke)
    } else {
        drawing.stroke(&path, outline, &stroke)
    }
}

pub fn parse(opts: &Options, w: &mut f32, h: &mut f32) -> Result<Drawing> {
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
        let Some(raw) = opts.get(&name) else {
            ensure!(index > 0, "missing Shape");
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
    let mut drawing = Drawing::default();
    for (index, shape) in shapes.into_iter().enumerate() {
        if let Some(shape) = shape.filter(|s| !s.consumed) {
            append(&mut drawing, opts, shape).with_context(|| key(index))?;
        }
    }
    if !opts.contains_key("w") {
        *w = drawing.width.max(1.);
    }
    if !opts.contains_key("h") {
        *h = drawing.height.max(1.);
    }
    Ok(drawing)
}

#[cfg(test)]
mod tests;
