use super::{Fill, color, rotation::Rotation};
use crate::{
    ini::Options,
    measure::{Readings, string::read_float},
    vector::Drawing,
};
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
    shifted_start: (f64, f64),
    shifted_length: (f64, f64),
    width: f32,
    padding: [f32; 4],
    solid: bool,
    anti_alias: bool,
    color: Fill,
    last: Option<f64>,
    pub drawing: Arc<Drawing>,
}

pub(crate) struct RoundlinePath {
    pub from: f32,
    pub to: f32,
    pub start: f32,
    pub end: f32,
    pub sweep_degrees: f32,
    pub stroke: Option<f32>,
    pub color: u32,
}

impl Roundline {
    pub fn parse(opts: &Options, _values: &Readings) -> Result<Self> {
        let read = |key: &str, default: f64| -> Result<f64> {
            let n = opts
                .get(key)
                .map_or(default, |raw| read_float(raw, default));
            ensure!(n.is_finite() && n.abs() <= 1_000_000., "invalid {key}");
            Ok(n)
        };
        let enabled = |key: &str| crate::section::enabled(opts, key);
        let shift = |control: &str, key: &str| {
            if enabled(control) {
                read(key, 0.)
            } else {
                Ok(0.)
            }
        };
        let rotation = Rotation::parse_roundline(opts)?;
        let padding = super::padding(opts)?.map(|value| value as f32);
        Ok(Self {
            rotation,
            control_angle: crate::section::enabled_or(opts, "controlangle", true),
            shifted_start: (
                read("linestart", -1.)?,
                shift("controlstart", "startshift")?,
            ),
            shifted_length: (
                read("linelength", 20.)?,
                shift("controllength", "lengthshift")?,
            ),
            width: read("linewidth", 1.)? as f32,
            padding,
            solid: enabled("solid"),
            anti_alias: enabled("antialias"),
            color: Fill::solid(color(opts, "linecolor", 0x000000ff)?),
            last: None,
            drawing: Arc::default(),
        })
    }

    pub(crate) fn path(&self) -> RoundlinePath {
        self.path_at(self.last.unwrap_or(0.))
    }

    fn path_at(&self, fraction: f64) -> RoundlinePath {
        let radius = |(base, shift): (f64, f64)| (base + fraction * shift) as f32;
        let start = self.rotation.start as f32;
        let sweep = self.rotation.sweep as f32;
        let factor = if self.control_angle { fraction } else { 1. };
        let end = if self.solid {
            start + (sweep * factor as f32).clamp(-TAU, TAU)
        } else {
            (self.rotation.start + self.rotation.sweep * factor) as f32
        };
        RoundlinePath {
            from: radius(self.shifted_start),
            to: radius(self.shifted_length),
            start,
            end,
            sweep_degrees: (sweep * fraction as f32).clamp(-TAU, TAU)
                * (180. / std::f32::consts::PI),
            stroke: (!self.solid).then_some(self.width),
            color: self.color.start,
        }
    }

    pub fn update(&mut self, values: &Readings, (w, h): (f32, f32)) -> Result<bool> {
        let fraction = self.rotation.fraction(values);
        if self.last == Some(fraction) {
            return Ok(false);
        }
        let path = self.path_at(fraction);
        let (a, b) = (path.from, path.to);
        let origin = point(w / 2. - self.padding[0], h / 2. - self.padding[1]);
        let mut drawing = Drawing {
            anti_alias: self.anti_alias,
            ..Drawing::default()
        };
        if self.solid {
            let ring = sector(origin, path.start, path.end - path.start, a, b);
            drawing.fill(&ring, self.color, FillRule::EvenOdd)?;
        } else {
            let (sin, cos) = path.end.sin_cos();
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
