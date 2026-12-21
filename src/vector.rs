mod rasterize;
pub use rasterize::Texture;

use crate::meter::Fill;
use anyhow::{Result, ensure};
use lyon::{
    algorithms::aabb::bounding_box,
    math::Point,
    path::Path,
    tessellation::{
        BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, StrokeOptions,
        StrokeTessellator, StrokeVertex, VertexBuffers,
    },
};

pub enum Brush {
    Color(Fill),
    Gradient(Box<tiny_skia::Paint<'static>>),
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
            Self::Gradient(_) => true,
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
    pub width: f32,
    pub height: f32,
}

impl Drawing {
    pub fn push(&mut self, brush: impl Into<Brush>, geometry: VertexBuffers<Point, u16>) {
        for point in &geometry.vertices {
            self.width = self.width.max(point.x.ceil());
            self.height = self.height.max(point.y.ceil());
        }
        let brush = brush.into();
        if !geometry.indices.is_empty() && brush.visible() {
            self.meshes.push(Mesh { brush, geometry });
        }
    }

    pub fn fill(&mut self, path: &Path, brush: impl Into<Brush>, rule: FillRule) -> Result<()> {
        let bounds = bounding_box(path.iter());
        self.width = self.width.max(bounds.max.x.ceil());
        self.height = self.height.max(bounds.max.y.ceil());
        let brush = brush.into();
        if !brush.visible() {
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
        if opts.line_width == 0. {
            return Ok(());
        }
        ensure!(
            opts.line_width > 0. && opts.line_width <= 16384.,
            "invalid stroke width"
        );
        let mut geometry = VertexBuffers::new();
        StrokeTessellator::new().tessellate_path(
            path,
            opts,
            &mut BuffersBuilder::new(&mut geometry, |v: StrokeVertex| v.position()),
        )?;
        self.push(brush, geometry);
        Ok(())
    }
}
