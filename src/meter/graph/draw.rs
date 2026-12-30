use super::{Drawing, Fill, Graph};
use anyhow::Result;
use lyon::{
    math::{Point, point},
    path::Path,
    tessellation::{StrokeOptions, VertexBuffers},
};
use tiny_skia::Transform;

fn map(value: Point, transform: Option<Transform>) -> Point {
    transform.map_or(value, |transform| {
        let mut mapped = tiny_skia::Point::from_xy(value.x, value.y);
        transform.map_point(&mut mapped);
        point(mapped.x, mapped.y)
    })
}

impl Graph {
    pub(crate) fn grid_rows(&self, h: f32) -> impl Iterator<Item = f32> {
        let spacing = (h as u32 / 4).max(2).next_power_of_two();
        let max = if (i32::MIN as f64..=i32::MAX as f64).contains(&self.grid_max) {
            self.grid_max as i32
        } else {
            i32::MIN
        };
        let count = max % spacing as i32 + 1;
        (1..=count).map(move |i| h - (i * h as i32 / (count + 1)) as f32 - 0.5)
    }

    pub(super) fn grid(
        &self,
        drawing: &mut Drawing,
        w: f32,
        h: f32,
        ink: Fill,
        transform: Option<Transform>,
    ) -> Result<()> {
        let mut builder = Path::builder();
        for y in self.grid_rows(h) {
            builder.begin(map(point(0., y), transform));
            builder.line_to(map(point(w - 1., y), transform));
            builder.end(false);
        }
        drawing.stroke(&builder.build(), ink, &StrokeOptions::default())
    }

    pub(crate) fn line_style(&self) -> Option<(&StrokeOptions, Option<Fill>)> {
        match &self.kind {
            super::GraphKind::Lines { stroke, markers } => Some((stroke, *markers)),
            _ => None,
        }
    }

    pub(crate) fn line_paths(
        &self,
        w: f32,
        h: f32,
        mut draw: impl FnMut(Fill, Point, &[Point]) -> Result<()>,
    ) -> Result<()> {
        let (span, range, reverse, rising) = if self.horizontal {
            (h as usize, w - 1., self.flip, self.left)
        } else {
            (w as usize, h - 1., self.left, self.flip)
        };
        if span == 0 {
            return Ok(());
        }
        let mut points = Vec::with_capacity(span);
        for trace in &self.series {
            let delta = trace.max - trace.min;
            let scale = trace.scale * f64::from(range) / delta;
            points.clear();
            for age in (0..span).rev() {
                let value = if delta == 0. {
                    range
                } else if delta < 0. {
                    f32::from(self.horizontal)
                } else {
                    let raw = trace.history.get(age).copied().unwrap_or(0.);
                    (((raw - trace.min) * scale) as f32 + 0.55).clamp(0.55, range + 0.55)
                };
                let value = if rising { value } else { range - value + 1. };
                let pos = if reverse { age } else { span - 1 - age } as f32;
                let at = |p| {
                    if self.horizontal {
                        point(value, p)
                    } else {
                        point(p, value)
                    }
                };
                points.push(at(pos));
            }
            let mut start = points[0];
            if reverse {
                if self.horizontal {
                    start.y = h;
                } else {
                    start.x = w;
                }
            }
            draw(trace.ink, start, &points)?;
        }
        Ok(())
    }

    pub(super) fn lines(
        &self,
        out: &mut Drawing,
        w: f32,
        h: f32,
        stroke: &StrokeOptions,
        transform: Option<Transform>,
    ) -> Result<()> {
        self.line_paths(w, h, |ink, start, points| {
            let mut path = Path::builder();
            path.begin(map(start, transform));
            if start != points[0] && points.len() > 1 {
                path.line_to(map(points[0], transform));
            }
            for &p in &points[1..] {
                path.line_to(map(p, transform));
            }
            path.end(false);
            out.stroke(&path.build(), ink, stroke)
        })
    }

    pub(crate) fn bar_brushes(&self) -> Vec<crate::vector::Brush> {
        let super::GraphKind::Histogram { images, overlap } = &self.kind else {
            return Vec::new();
        };
        let mut brushes = vec![images.brush(0, self.series[0].ink)];
        if let Some(series) = self.series.get(1) {
            brushes.push(images.brush(1, series.ink));
            brushes.push(images.brush(2, *overlap));
        }
        brushes
    }

    pub(crate) fn bars(&self, w: f32, h: f32) -> impl Iterator<Item = (usize, [f32; 4])> + '_ {
        let (length, extent, reverse) = if self.horizontal {
            (h as usize, w, self.flip)
        } else {
            (w as usize, h, self.left)
        };
        (0..length).flat_map(move |i| {
            let age = if reverse { i } else { length - 1 - i };
            let a = self.series[0].bar_length(age, extent);
            let b = self.series.get(1).map_or(0., |s| s.bar_length(age, extent));
            let shared = a.min(b);
            [(2, 0., shared), (usize::from(b > a), shared, a.max(b))]
                .into_iter()
                .filter_map(move |(index, low, high)| {
                    if high <= low {
                        return None;
                    }
                    let (l, t, r, b) = self.column(w, h, age as f32, low, high);
                    Some((index, [l, t, r, b]))
                })
        })
    }

    pub(super) fn histogram(&self, out: &mut Drawing, w: f32, h: f32) -> Result<()> {
        let mut buffers = [
            VertexBuffers::new(),
            VertexBuffers::new(),
            VertexBuffers::new(),
        ];
        for (index, [x0, y0, x1, y1]) in self.bars(w, h) {
            let buffer = &mut buffers[index];
            let n = u16::try_from(buffer.vertices.len())?;
            buffer
                .vertices
                .extend([point(x0, y0), point(x1, y0), point(x1, y1), point(x0, y1)]);
            buffer.indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
        }
        for (brush, buffer) in self.bar_brushes().into_iter().zip(buffers) {
            out.push(brush, buffer);
        }
        Ok(())
    }

    fn column(&self, w: f32, h: f32, age: f32, low: f32, high: f32) -> (f32, f32, f32, f32) {
        if self.horizontal {
            let y = if self.flip { age } else { h - age - 1. };
            if self.left {
                (low, y, high, y + 1.)
            } else {
                (w - high, y, w - low, y + 1.)
            }
        } else {
            let x = if self.left { age } else { w - age - 1. };
            if self.flip {
                (x, low, x + 1., high)
            } else {
                (x, h - high, x + 1., h - low)
            }
        }
    }
}
