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

pub struct Mesh {
    pub geometry: VertexBuffers<Point, u16>,
    pub color: Fill,
}

#[derive(Default)]
pub struct Drawing {
    pub meshes: Vec<Mesh>,
    pub width: f32,
    pub height: f32,
}

impl Drawing {
    pub fn push(&mut self, color: Fill, geometry: VertexBuffers<Point, u16>) {
        for point in &geometry.vertices {
            self.width = self.width.max(point.x.ceil());
            self.height = self.height.max(point.y.ceil());
        }
        if !geometry.indices.is_empty() && (color.start | color.end) & 255 != 0 {
            self.meshes.push(Mesh { color, geometry });
        }
    }

    pub fn fill(&mut self, path: &Path, color: Fill, rule: FillRule) -> Result<()> {
        let bounds = bounding_box(path.iter());
        self.width = self.width.max(bounds.max.x.ceil());
        self.height = self.height.max(bounds.max.y.ceil());
        if (color.start | color.end) & 255 == 0 {
            return Ok(());
        }
        let opts = FillOptions::default().with_fill_rule(rule);
        let mut geometry = VertexBuffers::new();
        FillTessellator::new().tessellate_path(
            path,
            &opts,
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex| v.position()),
        )?;
        self.push(color, geometry);
        Ok(())
    }

    pub fn stroke(&mut self, path: &Path, color: Fill, opts: &StrokeOptions) -> Result<()> {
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
        self.push(color, geometry);
        Ok(())
    }
}
