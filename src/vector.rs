mod rasterize;
mod region;
pub use rasterize::{Texture, into_rgba};

use crate::meter::Fill;
use anyhow::{Result, ensure};
use lyon::{
    algorithms::aabb::bounding_box,
    math::Point,
    path::{Path, PathEvent},
    tessellation::{
        BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, LineCap, LineJoin,
        StrokeOptions, StrokeTessellator, StrokeVertex, VertexBuffers,
    },
};

pub enum Brush {
    Color(Fill),
    Gradient(Box<tiny_skia::Paint<'static>>),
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

pub struct Mesh {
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
            self.meshes.push(Mesh { brush, geometry });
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
        let mut geometry = VertexBuffers::new();
        let mut output = BuffersBuilder::new(&mut geometry, |v: StrokeVertex| v.position());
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
        self.push(brush, geometry);
        Ok(())
    }
}
