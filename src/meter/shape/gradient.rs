use super::{Fill, color_value, components, named, split, value};
use crate::{ini::Options, vector::Brush};
use anyhow::{Context, Result, bail, ensure};
use lyon::math::{Box2D, Transform};
use tiny_skia::{
    Color, ColorSpace, GradientStop, LinearGradient, Paint, Point, RadialGradient, Shader,
    SpreadMode, Transform as Matrix,
};

pub(super) struct Space {
    pub bounds: Box2D,
    pub transform: Transform,
}

struct Stop {
    at: f32,
    color: [u8; 4],
}

impl Stop {
    fn as_color(&self) -> Color {
        let [r, g, b, a] = self.color;
        Color::from_rgba8(r, g, b, a)
    }
}

fn interpolate(stops: &[Stop], at: f32, gamma: bool) -> Result<Color> {
    let i = stops.partition_point(|s| s.at < at);
    if i == 0 {
        return Ok(stops[0].as_color());
    }
    let left = &stops[i - 1];
    let Some(right) = stops.get(i) else {
        return Ok(left.as_color());
    };
    let t = (at - left.at) / (right.at - left.at);
    let [r, g, b, a] = [0, 1, 2, 3].map(|i| {
        let x = f32::from(left.color[i]) / 255.;
        let y = f32::from(right.color[i]) / 255.;
        if gamma && i != 3 {
            (x.powf(2.2) * (1. - t) + y.powf(2.2) * t).powf(1. / 2.2)
        } else {
            x * (1. - t) + y * t
        }
    });
    Color::from_rgba(r, g, b, a).context("invalid gradient color")
}

fn stops<'a>(parts: impl Iterator<Item = &'a str>, gamma: bool) -> Result<Vec<GradientStop>> {
    let mut stops = parts
        .filter(|s| !s.is_empty())
        .map(|part| {
            let (color, at) = part
                .split_once(';')
                .context("expected gradient color and position")?;
            Ok(Stop {
                at: value(at.trim())?,
                color: color_value(color.trim())?.to_be_bytes(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(!stops.is_empty(), "missing gradient stops");
    stops.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out = Vec::new();
    if stops[0].at < 0. && !stops.iter().any(|s| s.at == 0.) {
        out.push(GradientStop::new(0., interpolate(&stops, 0., gamma)?));
    }
    for stop in stops.iter().filter(|s| (0.0..=1.0).contains(&s.at)) {
        out.push(GradientStop::new(stop.at, stop.as_color()));
    }
    if stops.last().is_some_and(|s| s.at > 1.) && !stops.iter().any(|s| s.at == 1.) {
        out.push(GradientStop::new(1., interpolate(&stops, 1., gamma)?));
    }
    Ok(out)
}

fn linear(bounds: Box2D, angle: f32, stops: Vec<GradientStop>) -> Option<Shader<'static>> {
    let (sin, cos) = angle.rem_euclid(360.).to_radians().sin_cos();
    let center = bounds.center();
    let length = (bounds.width() * cos.abs() + bounds.height() * sin.abs()) / 2.;
    let (dx, dy) = (length * cos, length * sin);
    LinearGradient::new(
        Point::from_xy(center.x + dx, center.y + dy),
        Point::from_xy(center.x - dx, center.y - dy),
        stops,
        SpreadMode::Pad,
        Matrix::identity(),
    )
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
        Ok(Brush::Gradient(Box::new(Paint {
            shader,
            colorspace: if gamma {
                ColorSpace::SimpleSRGB
            } else {
                ColorSpace::Linear
            },
            force_hq_pipeline: true,
            ..Paint::default()
        })))
    }
}
