use super::fill::color_value;
use crate::measure::string::parse_float;
use anyhow::{Context, Result, ensure};
use lyon::math::{Box2D, point};
use tiny_skia::{
    Color, GradientStop, LinearGradient, Paint, Point, Shader, SpreadMode, Transform as Matrix,
};

#[derive(Clone, Copy)]
struct Stop {
    at: f32,
    color: [f32; 4],
}

impl Stop {
    fn mix(self, other: Self, at: f32) -> Self {
        let t = (at - self.at) / (other.at - self.at);
        Self {
            at,
            color: std::array::from_fn(|i| self.color[i] * (1. - t) + other.color[i] * t),
        }
    }

    fn srgb(mut self) -> Self {
        for c in &mut self.color[..3] {
            *c = if *c <= 0.0031308 {
                *c * 12.92
            } else {
                1.055 * c.powf(1. / 2.4) - 0.055
            };
        }
        self
    }

    fn gradient_stop(self) -> Result<GradientStop> {
        let [r, g, b, a] = self.color.map(|c| c.clamp(0., 1.));
        Ok(GradientStop::new(
            self.at,
            Color::from_rgba(r, g, b, a).context("invalid gradient color")?,
        ))
    }
}

fn interpolate(stops: &[Stop], at: f32) -> Stop {
    let i = stops.partition_point(|s| s.at < at);
    if i == 0 {
        return Stop { at, ..stops[0] };
    }
    let left = &stops[i - 1];
    let Some(right) = stops.get(i) else {
        return Stop { at, ..*left };
    };
    left.mix(*right, at)
}

// Direct2D converts interpolated RGB to sRGB before applying alpha. A paint-wide
// transfer function would also convert the premultiplied result and backdrop.
fn refine(left: Stop, right: Stop, depth: u8, out: &mut Vec<GradientStop>) -> Result<()> {
    let at = (left.at + right.at) * 0.5;
    if depth == 0 || at <= left.at || at >= right.at {
        return Ok(());
    }
    let mid = left.mix(right, at);
    let actual = mid.srgb();
    let chord = left.srgb().mix(right.srgb(), at);
    if (0..3).any(|i| (actual.color[i] - chord.color[i]).abs() > 0.25 / 255.) {
        refine(left, mid, depth - 1, out)?;
        out.push(actual.gradient_stop()?);
        refine(mid, right, depth - 1, out)?;
    }
    Ok(())
}

fn stops<'a>(
    parts: impl Iterator<Item = &'a str>,
    gamma: bool,
    shape: bool,
    source: &mut Vec<(f32, u32)>,
) -> Result<Vec<GradientStop>> {
    let mut valid = false;
    let mut colors = parts
        .filter(|s| !s.is_empty())
        .map(|part| {
            let Some((color, at)) = part.split_once(';').filter(|(_, at)| !at.contains(';')) else {
                ensure!(shape, "expected gradient color and position");
                return Ok((0., 0));
            };
            valid = true;
            Ok((
                parse_float(at.trim(), 0.) as f32,
                if shape {
                    super::fill::meter_color(color.trim())?
                } else {
                    color_value(color.trim())
                },
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(valid, "missing gradient stops");
    if shape && colors.len() == 1 {
        colors.push((if colors[0].0 < 0.5 { 1. } else { 0. }, 0));
    }
    ensure!(
        colors.iter().all(|(at, _)| at.abs() <= 1_000_000.),
        "gradient position out of range"
    );
    build_stops(colors, gamma, source)
}

fn build_stops(
    mut colors: Vec<(f32, u32)>,
    gamma: bool,
    source: &mut Vec<(f32, u32)>,
) -> Result<Vec<GradientStop>> {
    if colors.is_empty() {
        source.clear();
        return Ok(Vec::new());
    }
    colors.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut stops = colors
        .iter()
        .map(|&(at, color)| Stop {
            at,
            color: color.to_be_bytes().map(|v| f32::from(v) / 255.),
        })
        .collect::<Vec<_>>();
    *source = colors;
    if gamma {
        for stop in &mut stops {
            for c in &mut stop.color[..3] {
                *c = if *c <= 0.04045 {
                    *c / 12.92
                } else {
                    ((*c + 0.055) / 1.055).powf(2.4)
                };
            }
        }
    }
    let mut visible = Vec::new();
    if stops[0].at < 0. && !stops.iter().any(|s| s.at == 0.) {
        visible.push(interpolate(&stops, 0.));
    }
    for stop in stops.iter().filter(|s| (0.0..=1.0).contains(&s.at)) {
        visible.push(*stop);
    }
    if stops.last().is_some_and(|s| s.at > 1.) && !stops.iter().any(|s| s.at == 1.) {
        visible.push(interpolate(&stops, 1.));
    }
    let mut out = Vec::new();
    for (i, stop) in visible.iter().enumerate() {
        if gamma && i > 0 {
            refine(visible[i - 1], *stop, 10, &mut out)?;
        }
        out.push(if gamma { stop.srgb() } else { *stop }.gradient_stop()?);
    }
    Ok(out)
}

pub(super) fn shape_stops<'a>(
    parts: impl Iterator<Item = &'a str>,
    gamma: bool,
    source: &mut Vec<(f32, u32)>,
) -> Result<Vec<GradientStop>> {
    stops(parts, gamma, true, source)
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

pub(super) fn paint(shader: Shader<'static>) -> Paint<'static> {
    Paint {
        shader,
        force_hq_pipeline: true,
        ..Paint::default()
    }
}

pub(crate) struct Ramp {
    pub angle: f32,
    pub source: Vec<(f32, u32)>,
    pub gamma: bool,
    colors: Vec<GradientStop>,
}

impl Ramp {
    pub fn from_stops(mut angle: f32, mut colors: Vec<(f32, u32)>, gamma: bool) -> Self {
        if !angle.is_finite() {
            angle = 0.;
        }
        for (at, _) in &mut colors {
            if !at.is_finite() {
                *at = 0.;
            }
            *at = at.clamp(-1_000_000., 1_000_000.);
        }
        let mut source = Vec::new();
        let colors = build_stops(colors, gamma, &mut source).unwrap_or_default();
        Self {
            angle,
            colors,
            source,
            gamma,
        }
    }

    pub fn paint(&self, left: f32, top: f32, right: f32, bottom: f32) -> Option<Paint<'static>> {
        let bounds = Box2D::new(point(left, top), point(right, bottom));
        linear(bounds, self.angle, self.colors.clone()).map(paint)
    }
}
