use super::{Fill, color_value, components, named, split, value};
use crate::meter::gradient::{linear, paint, shape_stops};
use crate::{
    ini::Options,
    vector::{Brush, Gradient, GradientGeometry},
};
use anyhow::{Context, Result, bail, ensure};
use lyon::math::{Box2D, Transform};
use tiny_skia::{GradientStop, Point, RadialGradient, Shader, SpreadMode, Transform as Matrix};

pub(super) struct Space {
    pub bounds: Box2D,
    pub transform: Transform,
}

fn radial_settings(bounds: Box2D, args: &str) -> Result<[f32; 6]> {
    let fields: Vec<_> = components(args).collect();
    ensure!(
        (2..=6).contains(&fields.len()),
        "expected center, optional origin and radii"
    );
    let mut settings = [0., 0., 0., 0., bounds.width() / 2., bounds.height() / 2.];
    for (i, field) in fields.iter().enumerate() {
        if *field != "*" {
            settings[i] = value(field)?;
        }
    }
    let [_, _, _, _, rx, ry] = settings;
    ensure!(rx > 0. && ry > 0., "invalid gradient radii");
    Ok(settings)
}

fn radial(
    bounds: Box2D,
    [x, y, ox, oy, rx, ry]: [f32; 6],
    stops: Vec<GradientStop>,
) -> Option<Shader<'static>> {
    let center = bounds.center();
    RadialGradient::new(
        Point::from_xy(ox / rx, oy / ry),
        0.,
        Point::from_xy(0., 0.),
        1.,
        stops,
        SpreadMode::Pad,
        Matrix::from_row(rx, 0., 0., ry, center.x + x, center.y + y),
    )
}

impl Space {
    pub fn brush(&self, opts: &Options, raw: Option<&&str>, default: u32) -> Result<Brush> {
        let Some(raw) = raw else {
            return Ok(Fill::solid(default).into());
        };
        let (kind, args) = split(raw)?;
        let radial_brush = match kind.as_str() {
            "color" => return Ok(Fill::solid(color_value(args)?).into()),
            "lineargradient" | "lineargradient1" => false,
            "radialgradient" | "radialgradient1" => true,
            _ => bail!("unsupported shape brush {kind}"),
        };
        let mut parts = super::parts(named(opts, args)?);
        let geometry = parts.next().context("missing gradient geometry")?;
        let gamma = kind.ends_with('1');
        let mut source = Vec::new();
        let stops = shape_stops(parts, gamma, &mut source)?;
        let geometry = if radial_brush {
            GradientGeometry::Radial(radial_settings(self.bounds, geometry)?)
        } else {
            GradientGeometry::Linear(value(geometry)?)
        };
        let mut shader = match geometry {
            GradientGeometry::Radial(settings) => radial(self.bounds, settings, stops),
            GradientGeometry::Linear(angle) => linear(self.bounds, angle, stops),
        }
        .context("invalid gradient geometry")?;
        let m = self.transform;
        shader.transform(Matrix::from_row(m.m11, m.m12, m.m21, m.m22, m.m31, m.m32));
        Ok(Brush::Gradient(Box::new(Gradient {
            paint: paint(shader),
            bounds: self.bounds,
            geometry,
            stops: source,
            gamma,
            transform: m,
        })))
    }
}
