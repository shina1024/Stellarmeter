mod draw;
mod images;
use super::{Fill, color};
use crate::{formula::number, ini::Options, measure::Readings, vector::Drawing};
use anyhow::{Context, Result, bail, ensure};
use lyon::tessellation::{LineJoin, StrokeOptions};
use std::{collections::VecDeque, sync::Arc};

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
    kind: GraphKind,
    auto: bool,
    left: bool,
    horizontal: bool,
    flip: bool,
    pub drawing: Arc<Drawing>,
}

fn pair(opts: &Options, name: &str, yes: &str, no: &str) -> Result<bool> {
    match opts.get(name) {
        Some(v) if v.eq_ignore_ascii_case(yes) => Ok(true),
        None => Ok(false),
        Some(v) if v.eq_ignore_ascii_case(no) => Ok(false),
        Some(v) => bail!("invalid {name} {v}"),
    }
}

fn ceiling(peak: f64) -> f64 {
    2_f64.powf(peak.max(2.).log2().ceil()).min(f64::MAX)
}

impl Graph {
    pub fn parse(opts: &Options, values: &Readings, hist: bool) -> Result<Self> {
        let enabled = |key: &str| opts.get(key).is_some_and(|v| v == "1");
        let read = |key: &str, default: f64| opts.get(key).map_or(Ok(default), |raw| number(raw));
        let count = if hist {
            if opts.get("measurename2").is_some_and(|s| !s.is_empty()) {
                2
            } else {
                1
            }
        } else {
            let count = read("linecount", 1.)?;
            ensure!(count >= 1. && count.fract() == 0., "invalid LineCount");
            count as usize
        };
        let mut series = Vec::new();
        for index in 1..=count {
            let suffix = if index == 1 {
                String::new()
            } else {
                index.to_string()
            };
            let name = opts
                .get(&format!("measurename{suffix}"))
                .with_context(|| format!("missing MeasureName{suffix}"))?
                .to_ascii_lowercase();
            ensure!(values.contains_key(&name), "unknown measure {name}");
            let (ink, scale) = if !hist {
                (
                    color(opts, &format!("linecolor{suffix}"), 0xffffffff)?,
                    read(&format!("scale{suffix}"), 1.)?,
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
        let kind = if hist {
            GraphKind::Histogram {
                overlap: Fill::solid(color(opts, "bothcolor", 0xffff00ff)?),
                images: images::Images::load(opts, count)?,
            }
        } else {
            let join = match opts
                .get("linejoin")
                .map(|v| v.to_ascii_lowercase())
                .as_deref()
            {
                None | Some("miter" | "miterorbevel") => LineJoin::Miter,
                Some("bevel") => LineJoin::Bevel,
                Some("round") => LineJoin::Round,
                Some(v) => bail!("invalid LineJoin {v}"),
            };
            let miter = read("miterlimit", 10.)? as f32;
            let stroke = StrokeOptions::default()
                .with_line_width(read("linewidth", 1.)?.max(1.) as f32)
                .with_line_join(join)
                .with_miter_limit(if miter >= 1. { miter } else { 10. });
            let markers = enabled("horizontallines")
                .then(|| color(opts, "horizontallinecolor", 0x000000ff).map(Fill::solid))
                .transpose()?;
            GraphKind::Lines { stroke, markers }
        };
        Ok(Self {
            series,
            kind,
            auto: enabled("autoscale"),
            left: pair(opts, "graphstart", "left", "right")?,
            horizontal: pair(opts, "graphorientation", "horizontal", "vertical")?,
            flip: enabled("flip"),
            drawing: Arc::default(),
        })
    }

    pub fn image_size(&self) -> Option<(f32, f32)> {
        match &self.kind {
            GraphKind::Histogram { images, .. } => images.size(),
            GraphKind::Lines { .. } => None,
        }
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

    pub fn update(&mut self, values: &Readings, (w, h): (f32, f32)) -> Result<()> {
        ensure!(
            (1.0..=16384.).contains(&w) && (1.0..=16384.).contains(&h),
            "invalid graph dimensions"
        );
        let size = if self.horizontal {
            h as usize
        } else {
            w as usize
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
        let mut drawing = Drawing::default();
        match &self.kind {
            GraphKind::Lines { stroke, markers } => {
                if let Some(ink) = markers {
                    draw::grid(&mut drawing, w, h, hi, *ink)?;
                }
                for series in &mut self.series {
                    series.min = lo;
                    series.max = hi;
                }
                self.lines(&mut drawing, w, h, stroke)?;
            }
            GraphKind::Histogram { overlap, images } => {
                self.histogram(&mut drawing, w, h, *overlap, images)?;
                drawing.cache_texture()?;
            }
        }
        self.drawing = Arc::new(drawing);
        Ok(())
    }
}

impl Trace {
    fn fraction(&self, age: usize) -> f32 {
        let v = self.history.get(age).copied().unwrap_or(0.);
        if self.max == self.min {
            return 1.;
        }
        if self.max < self.min {
            return 0.;
        }
        (((v - self.min) * self.scale) / (self.max - self.min)).clamp(0., 1.) as f32
    }
}

#[cfg(test)]
mod tests;
