use super::{Fill, color};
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
    key: Option<String>,
    remainder: u32,
    start: f32,
    rotation: f32,
    control_angle: bool,
    shifted_start: (f32, f32),
    shifted_length: (f32, f32),
    width: f32,
    solid: bool,
    color: Fill,
    last: Option<f32>,
    pub drawing: Arc<Drawing>,
}

impl Roundline {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let key = opts
            .get("measurename")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_lowercase());
        if let Some(key) = &key {
            ensure!(values.contains_key(key), "unknown measure {key}");
        }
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
        let remainder = opts
            .get("valueremainder")
            .or_else(|| opts.get("valuereminder"))
            .map_or(Ok(0.), |raw| number(raw))?;
        ensure!(
            (0.0..=u32::MAX as f64).contains(&remainder),
            "invalid ValueRemainder"
        );
        Ok(Self {
            key,
            remainder: remainder as u32,
            start: read("startangle", 0.)?,
            rotation: read("rotationangle", TAU)?,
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
            color: Fill::solid(color(opts, "linecolor", 0x000000ff)?),
            last: None,
            drawing: Arc::default(),
        })
    }

    fn fraction(&self, readings: &Readings) -> f32 {
        let Some(key) = &self.key else { return 1. };
        let reading = &readings[key];
        if self.remainder != 0 {
            let period = f64::from(self.remainder);
            ((reading.value.trunc() % period) / period) as f32
        } else {
            reading.fraction as f32
        }
    }

    pub fn update(&mut self, values: &Readings, (w, h): (f32, f32)) -> Result<bool> {
        let fraction = self.fraction(values);
        if self.last == Some(fraction) {
            return Ok(false);
        }
        let radius = |(base, shift): (f32, f32)| base + fraction * shift;
        let a = radius(self.shifted_start);
        let b = radius(self.shifted_length);
        let origin = point(w / 2., h / 2.);
        let sweep = self.rotation * if self.control_angle { fraction } else { 1. };
        let mut drawing = Drawing::default();
        if self.solid {
            let ring = sector(origin, self.start, sweep, a, b);
            drawing.fill(&ring, self.color, FillRule::EvenOdd)?;
        } else {
            let (sin, cos) = (self.start + sweep).sin_cos();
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
