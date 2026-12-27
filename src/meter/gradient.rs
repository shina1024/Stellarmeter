use super::fill::color_value;
use crate::formula::number;
use anyhow::{Context, Result, ensure};
use lyon::math::{Box2D, point};
use tiny_skia::{
    Color, ColorSpace, GradientStop, LinearGradient, Paint, Point, Shader, SpreadMode,
    Transform as Matrix,
};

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

fn stops<'a>(
    parts: impl Iterator<Item = &'a str>,
    gamma: bool,
    shape: bool,
) -> Result<Vec<GradientStop>> {
    let mut valid = false;
    let mut stops = parts
        .filter(|s| !s.is_empty())
        .map(|part| {
            let Some((color, at)) = part.split_once(';').filter(|(_, at)| !at.contains(';')) else {
                ensure!(shape, "expected gradient color and position");
                return Ok(Stop {
                    at: 0.,
                    color: [0; 4],
                });
            };
            valid = true;
            Ok(Stop {
                at: number(at.trim())? as f32,
                color: if shape {
                    super::fill::meter_color(color.trim())?
                } else {
                    color_value(color.trim())?
                }
                .to_be_bytes(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(valid, "missing gradient stops");
    if shape && stops.len() == 1 {
        stops.push(Stop {
            at: if stops[0].at < 0.5 { 1. } else { 0. },
            color: [0; 4],
        });
    }
    ensure!(
        stops.iter().all(|s| s.at.abs() <= 1_000_000.),
        "gradient position out of range"
    );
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

pub(super) fn shape_stops<'a>(
    parts: impl Iterator<Item = &'a str>,
    gamma: bool,
) -> Result<Vec<GradientStop>> {
    stops(parts, gamma, true)
}

pub(super) fn linear(
    bounds: Box2D,
    angle: f32,
    stops: Vec<GradientStop>,
) -> Option<Shader<'static>> {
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

pub(super) fn paint(shader: Shader<'static>, gamma: bool) -> Paint<'static> {
    Paint {
        shader,
        colorspace: if gamma {
            ColorSpace::SimpleSRGB
        } else {
            ColorSpace::Linear
        },
        force_hq_pipeline: true,
        ..Paint::default()
    }
}

pub(crate) struct Ramp {
    angle: f32,
    colors: Vec<GradientStop>,
    gamma: bool,
}

impl Ramp {
    pub fn parse<'a>(
        angle: &str,
        parts: impl Iterator<Item = &'a str>,
        gamma: bool,
    ) -> Result<Self> {
        let angle = number(angle)?.rem_euclid(360.) as f32;
        let parts = parts.filter(|s| !s.is_empty()).collect::<Vec<_>>();
        ensure!(
            parts.len() >= 2,
            "GradientColor requires at least two stops"
        );
        Ok(Self {
            angle,
            colors: stops(parts.into_iter(), gamma, false)?,
            gamma,
        })
    }

    pub fn paint(&self, left: f32, top: f32, right: f32, bottom: f32) -> Option<Paint<'static>> {
        let bounds = Box2D::new(point(left, top), point(right, bottom));
        linear(bounds, self.angle, self.colors.clone()).map(|shader| paint(shader, self.gamma))
    }
}
