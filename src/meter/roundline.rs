use super::{Fill, color, rotation::Rotation};
use crate::{formula::number, ini::Options, measure::Readings, vector::Drawing};
use anyhow::{Result, ensure};
use lyon::{
    math::{Angle, Point, point, vector},
    path::{ArcFlags, Path, Winding, traits::SvgPathBuilder},
    tessellation::{FillRule, StrokeOptions},
};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::Arc,
};

pub struct Roundline {
    rotation: Rotation,
    control_angle: bool,
    shifted_start: (f32, f32),
    shifted_length: (f32, f32),
    width: f32,
    solid: bool,
    anti_alias: bool,
    color: Fill,
    last: Option<f32>,
    pub drawing: Arc<Drawing>,
}

impl Roundline {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let read = |key: &str, default: f32| -> Result<f32> {
            let n = opts
                .get(key)
                .map_or(Ok(f64::from(default)), |raw| number(raw))? as f32;
            ensure!(n.abs() <= 1_000_000., "invalid {key}");
            Ok(n)
        };
        let enabled = |key: &str| opts.get(key).is_some_and(|v| v == "1");
        let shift = |control: &str, key: &str| {
            if enabled(control) {
                read(key, 0.)
            } else {
                Ok(0.)
            }
        };
        Ok(Self {
            rotation: Rotation::parse(opts, values)?,
            control_angle: opts.get("controlangle").is_none_or(|v| v != "0"),
            shifted_start: (
                read("linestart", -1.)?,
                shift("controlstart", "startshift")?,
            ),
            shifted_length: (
                read("linelength", 20.)?,
                shift("controllength", "lengthshift")?,
            ),
            width: read("linewidth", 1.)?,
            solid: enabled("solid"),
            anti_alias: enabled("antialias"),
            color: Fill::solid(color(opts, "linecolor", 0x000000ff)?),
            last: None,
            drawing: Arc::default(),
        })
    }

    pub fn update(&mut self, values: &Readings, (w, h): (f32, f32)) -> Result<bool> {
        let fraction = self.rotation.fraction(values) as f32;
        if self.last == Some(fraction) {
            return Ok(false);
        }
        let radius = |(base, shift): (f32, f32)| base + fraction * shift;
        let a = radius(self.shifted_start);
        let b = radius(self.shifted_length);
        let origin = point(w / 2., h / 2.);
        let sweep = self.rotation.sweep as f32 * if self.control_angle { fraction } else { 1. };
        let mut drawing = Drawing {
            anti_alias: self.anti_alias,
            ..Drawing::default()
        };
        if self.solid {
            let ring = sector(origin, self.rotation.start as f32, sweep, a, b);
            drawing.fill(&ring, self.color, FillRule::EvenOdd)?;
        } else {
            let (sin, cos) = (self.rotation.start as f32 + sweep).sin_cos();
            let dir = vector(cos, sin);
            let mut builder = Path::builder();
            builder.begin(origin + dir * a);
            builder.line_to(origin + dir * b);
            builder.end(false);
            drawing.stroke(
                &builder.build(),
                self.color,
                &StrokeOptions::default().with_line_width(self.width),
            )?;
        }
        drawing.cache_texture()?;
        self.drawing = Arc::new(drawing);
        self.last = Some(fraction);
        Ok(true)
    }
}

fn sector(center: Point, start: f32, sweep: f32, a: f32, b: f32) -> Path {
    let inner = a.min(b).max(0.);
    let outer = a.max(b).max(0.);
    let mut path = Path::builder();
    if sweep.abs() < f32::EPSILON || inner == outer {
        return path.build();
    }
    if sweep.abs() >= TAU - 0.00001 {
        path.add_circle(center, outer, Winding::Positive);
        if inner > 0. {
            path.add_circle(center, inner, Winding::Negative);
        }
        return path.build();
    }
    let mut path = path.with_svg();
    let turns = (sweep.abs() / FRAC_PI_2).ceil() as i32;
    let position = |radius, i| {
        let (sin, cos) = (start + sweep * i as f32 / turns as f32).sin_cos();
        center + vector(cos, sin) * radius
    };
    let flags = |positive| ArcFlags {
        large_arc: false,
        sweep: positive,
    };
    path.move_to(position(outer, 0));
    for i in 1..=turns {
        path.arc_to(
            vector(outer, outer),
            Angle::zero(),
            flags(sweep > 0.),
            position(outer, i),
        );
    }
    path.line_to(position(inner, turns));
    if inner > 0. {
        for i in (0..turns).rev() {
            path.arc_to(
                vector(inner, inner),
                Angle::zero(),
                flags(sweep < 0.),
                position(inner, i),
            );
        }
    }
    path.close();
    path.build()
}

#[cfg(test)]
mod tests;
