use super::Drawing;
use crate::raster;
use anyhow::{Context, Result, ensure};
use tiny_skia::{FillRule, Mask, Transform};

fn regions(mask: &Mask, x: f32, y: f32) -> Result<Vec<[f32; 4]>> {
    let mut boxes = Vec::<[f32; 4]>::new();
    let mut previous = &[][..];
    let mut begin = 0;
    for (i, row) in mask.data().chunks(mask.width() as usize).enumerate() {
        if row == previous {
            for rect in &mut boxes[begin..] {
                rect[3] += 1.;
            }
            continue;
        }
        begin = boxes.len();
        previous = row;
        let mut col = 0;
        while col < row.len() {
            let Some(start) = row[col..].iter().position(|&a| a != 0).map(|s| s + col) else {
                break;
            };
            col = row[start..]
                .iter()
                .position(|&a| a == 0)
                .map_or(row.len(), |end| end + start);
            ensure!(boxes.len() < 131_072, "shape has too many mouse regions");
            boxes.push([x + start as f32, y + i as f32, (col - start) as f32, 1.]);
        }
    }
    Ok(boxes)
}

impl Drawing {
    pub fn shape(interactive: bool) -> Self {
        Self {
            hitboxes: interactive.then(Vec::new),
            ..Self::default()
        }
    }

    pub fn cache_hitboxes(&mut self, matrix: Transform) -> Result<()> {
        if self.hitboxes.is_none() || self.meshes.is_empty() {
            return Ok(());
        }
        let (mask, x, y) =
            crate::view::shape_mask(&self.meshes, matrix).or_else(|_| self.mesh_mask(matrix))?;
        self.hitboxes = Some(regions(&mask, x, y)?);
        self.meshes.retain(|mesh| mesh.brush.visible());
        Ok(())
    }

    fn mesh_mask(&self, matrix: Transform) -> Result<(Mask, f32, f32)> {
        let mut x = f32::INFINITY;
        let mut y = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        let mut bottom = f32::NEG_INFINITY;
        for point in self.meshes.iter().flat_map(|mesh| &mesh.geometry.vertices) {
            let mut point = tiny_skia::Point::from_xy(point.x, point.y);
            matrix.map_point(&mut point);
            x = x.min(point.x.floor());
            y = y.min(point.y.floor());
            right = right.max(point.x.ceil());
            bottom = bottom.max(point.y.ceil());
        }
        let w = (right - x).max(1.) as u32;
        let h = (bottom - y).max(1.) as u32;
        raster::check_size(w, h)?;
        let mut mask = Mask::new(w, h).context("invalid Shape mouse region")?;
        let transform = matrix.post_translate(-x, -y);
        for mesh in &self.meshes {
            if let Some(path) = mesh.path() {
                mask.fill_path(&path, FillRule::Winding, false, transform);
            }
        }
        Ok((mask, x, y))
    }
}
