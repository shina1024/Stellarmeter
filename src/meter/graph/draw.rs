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

pub(super) fn grid(
    drawing: &mut Drawing,
    w: f32,
    h: f32,
    high: f64,
    ink: Fill,
    transform: Option<Transform>,
) -> Result<()> {
    let spacing = (h as u32 / 4).max(2).next_power_of_two();
    let count = (high as u32) % spacing + 1;
    let mut builder = Path::builder();
    for i in 1..=count {
        let y = h - (i * h as u32 / (count + 1)) as f32 - 0.5;
        builder.begin(map(point(0., y), transform));
        builder.line_to(map(point(w - 1., y), transform));
        builder.end(false);
    }
    drawing.stroke(&builder.build(), ink, &StrokeOptions::default())
}

impl Graph {
    pub(super) fn lines(
        &self,
        out: &mut Drawing,
        w: f32,
        h: f32,
        stroke: &StrokeOptions,
        transform: Option<Transform>,
    ) -> Result<()> {
        let (span, range) = if self.horizontal {
            (h as usize, w)
        } else {
            (w as usize, h)
        };
        for trace in &self.series {
            let position = |age: usize| {
                let value = (range - 1.) * trace.fraction(age) + 0.55;
                if self.horizontal {
                    point(
                        if self.left { value } else { w - value },
                        if self.flip {
                            age as f32 + 1.
                        } else {
                            h - 1. - age as f32
                        },
                    )
                } else {
                    point(
                        if self.left {
                            age as f32 + 1.
                        } else {
                            w - 1. - age as f32
                        },
                        if self.flip { value } else { h - value },
                    )
                }
            };
            let mut path = Path::builder();
            path.begin(map(position(span - 1), transform));
            for age in (0..span - 1).rev() {
                path.line_to(map(position(age), transform));
            }
            path.end(false);
            out.stroke(&path.build(), trace.ink, stroke)?;
        }
        Ok(())
    }

    pub(super) fn histogram(
        &self,
        out: &mut Drawing,
        w: f32,
        h: f32,
        overlap: Fill,
        images: &super::images::Images,
    ) -> Result<()> {
        let mut primary = VertexBuffers::new();
        let mut secondary = VertexBuffers::new();
        let mut both = VertexBuffers::new();
        let (length, extent) = if self.horizontal { (h, w) } else { (w, h) };
        for age in 0..length as usize {
            let a = (self.series[0].fraction(age) * extent).floor();
            let b = self
                .series
                .get(1)
                .map_or(0., |s| (s.fraction(age) * extent).floor());
            let shared = a.min(b);
            let bar = |buffer: &mut VertexBuffers<Point, u16>, low: f32, high: f32| -> Result<()> {
                if high <= low {
                    return Ok(());
                }
                let (x0, y0, x1, y1) = self.column(w, h, age as f32, low, high);
                let n = u16::try_from(buffer.vertices.len())?;
                buffer.vertices.extend([
                    point(x0, y0),
                    point(x1, y0),
                    point(x1, y1),
                    point(x0, y1),
                ]);
                buffer.indices.extend([n, n + 1, n + 2, n, n + 2, n + 3]);
                Ok(())
            };
            bar(&mut primary, shared, a)?;
            bar(&mut secondary, shared, b)?;
            bar(&mut both, 0., shared)?;
        }
        out.push(images.brush(0, self.series[0].ink), primary);
        if let Some(series) = self.series.get(1) {
            out.push(images.brush(1, series.ink), secondary);
            out.push(images.brush(2, overlap), both);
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
