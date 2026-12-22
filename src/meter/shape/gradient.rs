use super::{Fill, color_value, components, named, split, value};
use crate::meter::gradient::{linear, paint, stops};
use crate::{ini::Options, vector::Brush};
use anyhow::{Context, Result, bail, ensure};
use lyon::math::{Box2D, Transform};
use tiny_skia::{GradientStop, Point, RadialGradient, Shader, SpreadMode, Transform as Matrix};

pub(super) struct Space {
    pub bounds: Box2D,
    pub transform: Transform,
}

fn radial(bounds: Box2D, args: &str, stops: Vec<GradientStop>) -> Result<Option<Shader<'static>>> {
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
    let [x, y, ox, oy, rx, ry] = settings;
    ensure!(rx > 0. && ry > 0., "invalid gradient radii");
    let center = bounds.center();
    Ok(RadialGradient::new(
        Point::from_xy(ox / rx, oy / ry),
        0.,
        Point::from_xy(0., 0.),
        1.,
        stops,
        SpreadMode::Pad,
        Matrix::from_row(rx, 0., 0., ry, center.x + x, center.y + y),
    ))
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
        let mut parts = named(opts, args)?.split('|').map(str::trim);
        let geometry = parts.next().context("missing gradient geometry")?;
        let gamma = kind.ends_with('1');
        let stops = stops(parts, gamma)?;
        let mut shader = if radial_brush {
            radial(self.bounds, geometry, stops)?
        } else {
            linear(self.bounds, value(geometry)?, stops)
        }
        .context("invalid gradient geometry")?;
        let m = self.transform;
        shader.transform(Matrix::from_row(m.m11, m.m12, m.m21, m.m22, m.m31, m.m32));
        Ok(Brush::Gradient(Box::new(paint(shader, gamma))))
    }
}
