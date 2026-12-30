mod draw;
mod images;
use super::{Fill, color};
use crate::{
    ini::Options,
    measure::{
        Readings,
        string::{read_float, read_int},
    },
    vector::Drawing,
};
use anyhow::{Context, Result, ensure};
use lyon::tessellation::{LineJoin, StrokeOptions};
use std::{collections::VecDeque, sync::Arc};
use tiny_skia::Transform;

struct Trace {
    name: String,
    ink: Fill,
    scale: f64,
    history: VecDeque<f64>,
    min: f64,
    max: f64,
}

enum GraphKind {
    Lines {
        stroke: StrokeOptions,
        markers: Option<Fill>,
    },
    Histogram {
        overlap: Fill,
        images: images::Images,
    },
}

pub struct Graph {
    series: Vec<Trace>,
    measures: Vec<String>,
    kind: GraphKind,
    auto: bool,
    left: bool,
    horizontal: bool,
    flip: bool,
    grid_max: f64,
    size: Option<(f32, f32)>,
    fixed_stroke: bool,
    anti_alias: bool,
    pub drawing: Arc<Drawing>,
}

fn enum_bool(opts: &Options, option: &str, yes: &str, no: &str, source: &str) -> bool {
    let key = option.to_ascii_lowercase();
    let raw = opts.get(&key).map(String::as_str).unwrap_or("");
    let value = raw.to_ascii_lowercase();
    if value.is_empty() || value == no {
        false
    } else if value == yes {
        true
    } else {
        crate::measure::invalid_enum(source, option, raw);
        false
    }
}

fn ceiling(peak: f64) -> f64 {
    2_f64.powf(peak.max(2.).log2().ceil()).min(f64::MAX)
}

impl Graph {
    #[cfg(test)]
    pub fn parse(
        opts: &Options,
        values: &Readings,
        hist: bool,
        prev: Option<&Self>,
    ) -> Result<Self> {
        Self::parse_named(opts, values, hist, prev, "Meter")
    }

    pub(super) fn parse_named(
        opts: &Options,
        values: &Readings,
        hist: bool,
        prev: Option<&Self>,
        source: &str,
    ) -> Result<Self> {
        let enabled = |key: &str| crate::section::enabled(opts, key);
        let float = |key: &str, default: f64| {
            opts.get(key)
                .map_or(default, |raw| read_float(raw, default))
        };
        let integer =
            |key: &str, default: i32| opts.get(key).map_or(default, |raw| read_int(raw, default));
        let secondary = || {
            opts.get("measurename2")
                .filter(|s| !s.is_empty())
                .or_else(|| opts.get("secondarymeasurename").filter(|s| !s.is_empty()))
        };
        let count = if hist {
            if secondary().is_some() { 2 } else { 1 }
        } else {
            integer("linecount", 1).max(0) as usize
        };
        let measures = if hist {
            Vec::new()
        } else {
            super::bindings(opts, values)?
        };
        let mut series = Vec::new();
        for index in 1..=count {
            let suffix = if index == 1 {
                String::new()
            } else {
                index.to_string()
            };
            let name = if hist {
                let name = if index == 2 {
                    secondary()
                } else {
                    opts.get(&format!("measurename{suffix}"))
                }
                .with_context(|| format!("missing MeasureName{suffix}"))?
                .to_ascii_lowercase();
                ensure!(values.contains_key(&name), "unknown measure {name}");
                name
            } else {
                measures
                    .get(index - 1)
                    .cloned()
                    .with_context(|| format!("missing MeasureName{suffix}"))?
            };
            let (ink, scale) = if !hist {
                (
                    color(opts, &format!("linecolor{suffix}"), 0xffffffff)?,
                    float(&format!("scale{suffix}"), 1.),
                )
            } else if index == 1 {
                (color(opts, "primarycolor", 0x008000ff)?, 1.)
            } else {
                (color(opts, "secondarycolor", 0xff0000ff)?, 1.)
            };
            series.push(Trace {
                name,
                ink: Fill::solid(ink),
                scale,
                history: VecDeque::new(),
                min: 0.,
                max: 1.,
            });
        }
        let transform_stroke =
            !hist && enum_bool(opts, "TransformStroke", "fixed", "normal", source);
        let horizontal = enum_bool(opts, "GraphOrientation", "horizontal", "vertical", source);
        let kind = if hist {
            let previous = prev.and_then(|previous| match &previous.kind {
                GraphKind::Histogram { images, .. } => Some((images, previous.horizontal)),
                GraphKind::Lines { .. } => None,
            });
            let images = match previous {
                Some((images, old_horizontal))
                    if opts.get("primaryimage").is_none_or(String::is_empty)
                        && images.primary_configured()
                        && old_horizontal == horizontal =>
                {
                    images.clone()
                }
                _ => images::Images::load(opts, count, source)?,
            };
            GraphKind::Histogram {
                overlap: Fill::solid(color(opts, "bothcolor", 0xffff00ff)?),
                images,
            }
        } else {
            let join_raw = opts.get("linejoin").map(String::as_str).unwrap_or("MITER");
            let join = match join_raw.to_ascii_lowercase().as_str() {
                "miter" => LineJoin::MiterClip,
                "miterorbevel" => LineJoin::Miter,
                "bevel" => LineJoin::Bevel,
                "round" => LineJoin::Round,
                _ => {
                    crate::measure::invalid_enum(source, "LineJoin", join_raw);
                    LineJoin::MiterClip
                }
            };
            let miter = float("miterlimit", 10.) as f32;
            if miter <= 0. {
                crate::debug::push_log("Error", source.to_owned(), "MiterLimit must be positive");
            }
            let stroke = StrokeOptions::default()
                .with_line_width(float("linewidth", 1.).max(1.) as f32)
                .with_line_join(join)
                .with_miter_limit(if miter > 0. && miter.is_finite() {
                    miter
                } else {
                    10.
                });
            let markers = enabled("horizontallines")
                .then(|| {
                    let fallback = color(opts, "horizontalcolor", 0x000000ff)?;
                    color(opts, "horizontallinecolor", fallback).map(Fill::solid)
                })
                .transpose()?;
            GraphKind::Lines { stroke, markers }
        };
        Ok(Self {
            series,
            measures,
            kind,
            auto: enabled("autoscale"),
            left: enum_bool(opts, "GraphStart", "left", "right", source),
            horizontal,
            flip: enabled("flip"),
            grid_max: f64::MIN,
            size: None,
            fixed_stroke: transform_stroke,
            anti_alias: enabled("antialias"),
            drawing: Arc::default(),
        })
    }

    pub fn image_size(&self) -> Option<(f32, f32)> {
        match &self.kind {
            GraphKind::Histogram { images, .. } => images.size(),
            GraphKind::Lines { .. } => None,
        }
    }

    pub(crate) fn primary_image_configured(&self) -> bool {
        match &self.kind {
            GraphKind::Histogram { images, .. } => images.primary_configured(),
            GraphKind::Lines { .. } => false,
        }
    }

    pub(crate) fn size(&self) -> Option<(f32, f32)> {
        self.size
    }

    pub(crate) fn set_size(&mut self, size: (f32, f32)) {
        self.size = Some(size);
    }

    pub fn discard_latest(&mut self) {
        for trace in &mut self.series {
            trace.history.pop_front();
        }
    }

    pub fn inherit(&mut self, old: &mut Self) {
        for (trace, prev) in self.series.iter_mut().zip(&mut old.series) {
            if trace.name == prev.name {
                trace.history = std::mem::take(&mut prev.history);
            }
        }
    }

    pub fn fixed_stroke(&self) -> bool {
        self.fixed_stroke
    }

    #[cfg(test)]
    pub fn update(&mut self, values: &Readings, (w, h): (f32, f32)) -> Result<()> {
        self.update_with(values, (w, h), Transform::identity(), (0., 0.))
    }

    pub fn update_with(
        &mut self,
        values: &Readings,
        (w, h): (f32, f32),
        matrix: Transform,
        origin: (f32, f32),
    ) -> Result<()> {
        if matches!(&self.kind, GraphKind::Histogram { images, .. } if !images.active())
            || w < 1.
            || h < 1.
        {
            self.drawing = Arc::new(Drawing {
                anti_alias: self.anti_alias,
                ..Drawing::default()
            });
            return Ok(());
        }
        ensure!(w <= 16384. && h <= 16384., "invalid graph dimensions");
        let size = if self.horizontal {
            h as usize
        } else {
            w as usize
        };
        let (bound_min, bound_max) =
            if matches!(self.kind, GraphKind::Lines { .. }) && !self.measures.is_empty() {
                self.measures
                    .iter()
                    .fold((f64::MAX, f64::MIN), |(lo, hi), name| {
                        let reading = &values[name];
                        (lo.min(reading.min), hi.max(reading.max))
                    })
            } else {
                (f64::MAX, f64::MIN)
            };
        let mut peak = 0_f64;
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        for trace in &mut self.series {
            let current = &values[&trace.name];
            trace.history.push_front(current.value);
            trace.history.truncate(size);
            trace.min = current.min;
            trace.max = if self.auto {
                for raw in &trace.history {
                    peak = peak.max(*raw * trace.scale);
                }
                ceiling(peak)
            } else {
                current.max
            };
            lo = lo.min(trace.min);
            hi = hi.max(trace.max);
        }
        if matches!(self.kind, GraphKind::Lines { .. }) {
            let lo = lo.min(bound_min);
            let hi = if self.auto {
                if self.series.is_empty() { 2. } else { hi }
            } else {
                hi.max(bound_max)
            };
            for series in &mut self.series {
                series.min = lo;
                series.max = hi;
            }
            self.grid_max = hi;
        }
        let mut drawing = Drawing {
            anti_alias: self.anti_alias,
            ..Drawing::default()
        };
        let transform = self
            .fixed_stroke
            .then_some(matrix.pre_translate(origin.0, origin.1));
        match &self.kind {
            GraphKind::Lines { stroke, markers } => {
                if let Some(ink) = markers {
                    self.grid(&mut drawing, w, h, *ink, transform)?;
                }
                self.lines(&mut drawing, w, h, stroke, transform)?;
            }
            GraphKind::Histogram { .. } => {
                self.histogram(&mut drawing, w, h)?;
            }
        }
        drawing.cache_texture()?;
        self.drawing = Arc::new(drawing);
        Ok(())
    }
}

impl Trace {
    fn bar_length(&self, age: usize, extent: f32) -> f32 {
        let v = self.history.get(age).copied().unwrap_or(0.);
        if self.max == self.min {
            return extent;
        }
        if self.max < self.min {
            return 0.;
        }
        let fraction = (v - self.min) / (self.max - self.min);
        (f64::from(extent) * fraction)
            .clamp(0., f64::from(extent))
            .trunc() as f32
    }
}

#[cfg(test)]
mod tests;
