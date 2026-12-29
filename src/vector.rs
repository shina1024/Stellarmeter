mod rasterize;
mod region;
pub use rasterize::{Texture, into_rgba};

use crate::meter::Fill;
use anyhow::{Result, ensure};
use lyon::{
    algorithms::aabb::bounding_box,
    math::{Point, Vector, vector},
    path::{Path, PathEvent},
    tessellation::{
        BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
        StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
    },
};

pub struct Gradient {
    pub paint: tiny_skia::Paint<'static>,
    pub bounds: lyon::math::Box2D,
    pub geometry: GradientGeometry,
    pub stops: Vec<(f32, u32)>,
    pub gamma: bool,
    pub transform: lyon::math::Transform,
}

pub enum GradientGeometry {
    Linear(f32),
    Radial([f32; 6]),
}

pub enum Brush {
    Color(Fill),
    Gradient(Box<Gradient>),
    Image(std::sync::Arc<tiny_skia::Pixmap>),
}

impl From<Fill> for Brush {
    fn from(value: Fill) -> Self {
        Self::Color(value)
    }
}

impl Brush {
    fn visible(&self) -> bool {
        match self {
            Self::Color(fill) => (fill.start | fill.end) & 255 != 0,
            Self::Gradient(_) | Self::Image(_) => true,
        }
    }

    #[cfg(test)]
    pub fn color(&self) -> Fill {
        let Self::Color(color) = self else {
            panic!("expected solid color")
        };
        *color
    }
}

#[derive(Clone, Copy)]
pub enum PathCommand {
    Line(Point),
    Quadratic(Point, Point),
    Cubic(Point, Point, Point),
    Arc {
        to: Point,
        radii: Vector,
        rotation: f32,
        clockwise: bool,
        large: bool,
    },
    Flags {
        hidden: bool,
        round: bool,
    },
}

#[derive(Clone)]
pub enum Primitive {
    Path {
        start: Point,
        commands: std::sync::Arc<[PathCommand]>,
        closed: bool,
        winding: bool,
    },
    Line {
        from: Point,
        to: Point,
    },
    Rectangle {
        bounds: lyon::math::Box2D,
        radii: Vector,
    },
    Ellipse {
        center: Point,
        radii: Vector,
    },
    Combined(std::sync::Arc<[Operand]>),
}

pub struct Operand {
    pub primitive: Primitive,
    pub transform: lyon::math::Transform,
    pub operation: i_overlay::core::overlay_rule::OverlayRule,
}

pub struct ShapeGeometry {
    pub primitive: Primitive,
    pub transform: lyon::math::Transform,
    pub stroke: Option<ShapeStroke>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cap {
    #[default]
    Flat,
    Round,
    Square,
    Triangle,
}

pub struct ShapeStroke {
    pub custom: bool,
    pub width: f32,
    pub caps: [Cap; 3],
    pub join: LineJoin,
    pub limit: f32,
    pub dashes: Vec<f32>,
    pub offset: f32,
}

pub struct Mesh {
    pub fallback_only: bool,
    pub shape: Option<ShapeGeometry>,
    pub geometry: VertexBuffers<Point, u16>,
    pub brush: Brush,
}

#[derive(Default)]
pub struct Drawing {
    pub meshes: Vec<Mesh>,
    pub texture: Option<Texture>,
    pub hitboxes: Option<Vec<[f32; 4]>>,
    pub width: f32,
    pub height: f32,
    pub anti_alias: bool,
}

impl Drawing {
    pub fn push(&mut self, brush: impl Into<Brush>, geometry: VertexBuffers<Point, u16>) {
        for point in &geometry.vertices {
            self.width = self.width.max(point.x.ceil());
            self.height = self.height.max(point.y.ceil());
        }
        let brush = brush.into();
        if !geometry.indices.is_empty() && (self.hitboxes.is_some() || brush.visible()) {
            self.meshes.push(Mesh {
                fallback_only: false,
                brush,
                geometry,
                shape: None,
            });
        }
    }

    pub fn fill(&mut self, path: &Path, brush: impl Into<Brush>, rule: FillRule) -> Result<()> {
        let bounds = bounding_box(path.iter());
        self.width = self.width.max(bounds.max.x.ceil());
        self.height = self.height.max(bounds.max.y.ceil());
        let brush = brush.into();
        if self.hitboxes.is_none() && !brush.visible() {
            return Ok(());
        }
        let opts = FillOptions::default().with_fill_rule(rule);
        let mut geometry = VertexBuffers::new();
        FillTessellator::new().tessellate_path(
            path,
            &opts,
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex| v.position()),
        )?;
        self.push(brush, geometry);
        Ok(())
    }

    pub fn stroke(
        &mut self,
        path: &Path,
        brush: impl Into<Brush>,
        opts: &StrokeOptions,
    ) -> Result<()> {
        self.stroke_with_joins(path, brush, opts, &[], false)
    }

    pub fn stroke_with_joins(
        &mut self,
        path: &Path,
        brush: impl Into<Brush>,
        opts: &StrokeOptions,
        rounded: &[bool],
        gaps: bool,
    ) -> Result<()> {
        if opts.line_width == 0. {
            return Ok(());
        }
        ensure!(
            opts.line_width > 0. && opts.line_width <= 16384.,
            "invalid stroke width"
        );
        let mut settings = *opts;
        let clip = opts.line_join == LineJoin::MiterClip;
        if clip || opts.line_join == LineJoin::Miter {
            // Direct2D measures the limit in half-widths. Lyon tests full widths but clips in half-widths.
            settings.miter_limit *= 0.5;
            settings.line_join = LineJoin::Miter;
        }
        let opts = &settings;
        let mut geometry = VertexBuffers::new();
        let mut corners = Vec::new();
        let mut output = BuffersBuilder::new(
            &mut geometry,
            JoinVertices {
                limit: clip.then_some(opts.miter_limit * 2.),
                previous: None,
                index: 0,
                corners: &mut corners,
                rounded: path
                    .iter()
                    .filter(|e| !matches!(e, PathEvent::End { .. }))
                    .zip(rounded)
                    .filter(|(_, round)| **round)
                    .map(|(e, _)| point_key(e.to()))
                    .collect(),
            },
        );
        let mut tessellator = StrokeTessellator::new();
        if rounded.is_empty() {
            tessellator.tessellate_path(path, opts, &mut output)?;
        } else {
            let mut builder = tessellator.builder(opts, &mut output);
            let mut joins = rounded.iter();
            let mut events = path.iter().peekable();
            let mut first = true;
            while let Some(event) = events.next() {
                if gaps && matches!(event, PathEvent::Begin { .. }) {
                    builder.inner_mut().set_start_cap(if first {
                        opts.start_cap
                    } else {
                        LineCap::Butt
                    });
                    first = false;
                }
                if matches!(event, PathEvent::End { .. }) {
                    if gaps {
                        builder.inner_mut().set_end_cap(if events.peek().is_none() {
                            opts.end_cap
                        } else {
                            LineCap::Butt
                        });
                    }
                } else {
                    let round = joins.next().copied().unwrap_or(false);
                    builder.inner_mut().set_line_join(if round {
                        LineJoin::Round
                    } else {
                        opts.line_join
                    });
                }
                builder.path_event(event);
            }
            builder.build()?;
        }
        for (index, before, after) in corners {
            geometry.vertices[index - 1] += before;
            geometry.vertices[index] += after;
        }
        self.push(brush, geometry);
        Ok(())
    }
}

fn point_key(point: Point) -> (u32, u32) {
    (point.x.to_bits(), point.y.to_bits())
}

struct JoinVertices<'a> {
    limit: Option<f32>,
    previous: Option<(Point, f32, Vector)>,
    index: usize,
    corners: &'a mut Vec<(usize, Vector, Vector)>,
    rounded: std::collections::HashSet<(u32, u32)>,
}

impl lyon::tessellation::geometry_builder::StrokeVertexConstructor<Point> for JoinVertices<'_> {
    fn new_vertex(&mut self, v: StrokeVertex) -> Point {
        let Some(limit) = self.limit else {
            return v.position();
        };
        let at = v.position_on_path();
        let side = v.side().to_f32();
        let next = v.normal();
        if let Some((last, sign, prev)) = self.previous
            && at == last
            && sign == side
            && prev.cross(next) * side < 0.
        {
            let cos = (prev + next).length() * 0.5;
            if cos * limit < 1. && !self.rounded.contains(&point_key(at)) {
                let distance =
                    side * v.line_width() * 0.5 * (limit - cos) / (1. - cos * cos).sqrt();
                self.corners.push((
                    self.index,
                    vector(prev.y, -prev.x) * distance,
                    vector(-next.y, next.x) * distance,
                ));
            }
        }
        self.previous = Some((at, side, next));
        self.index += 1;
        v.position()
    }
}
