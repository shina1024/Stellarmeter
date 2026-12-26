mod bounds;
pub(super) mod surface;

use super::Widget;
use crate::{layer::Layer, meter::Kind, raster, vector};
use anyhow::Result;
use gpui::{App, Global, ImageId, PlatformTextSystem, RenderImage, Window};
use std::{collections::HashMap, sync::Arc};
use surface::{Painter, surface};
use tiny_skia::{Mask, MaskType, Pixmap};

pub struct Fonts(pub Arc<dyn PlatformTextSystem>);
impl Global for Fonts {}

#[derive(PartialEq)]
pub(super) struct Stamp {
    index: usize,
    revision: u64,
    bounds: [f32; 4],
    hidden: bool,
    frame: Option<ImageId>,
    container: Option<usize>,
    children: Vec<usize>,
}

impl Stamp {
    pub(super) fn new(index: usize, layer: &Layer) -> Self {
        let m = &layer.meter;
        let frame = match &m.kind {
            Kind::Bitmap(b) => b.image.as_ref().map(|i| i.id),
            Kind::Button(b) => Some(b.image().id),
            _ => None,
        };
        Self {
            index,
            revision: layer.revision,
            bounds: [m.x, m.y, m.w, m.h],
            hidden: layer.hidden,
            frame,
            container: layer.container,
            children: layer.children.clone(),
        }
    }
}

struct Frame {
    stamps: Vec<Stamp>,
    texture: Option<vector::Texture>,
    viewport: [f32; 2],
}

#[derive(Default)]
pub struct Composites(HashMap<usize, Frame>);

fn masked(mut content: Pixmap, mask: &Pixmap) -> Result<Arc<RenderImage>> {
    content.apply_mask(&Mask::from_pixmap(mask.as_ref(), MaskType::Alpha));
    Ok(raster::render(vector::into_rgba(content)?))
}

pub(super) fn compose(
    painter: &Painter,
    container: &Layer,
    layers: &[Layer],
    viewport: [f32; 2],
    zoom: f32,
) -> Result<Option<vector::Texture>> {
    if container.children.is_empty() {
        let Some(rect) = bounds::bounds(container, viewport) else {
            return Ok(None);
        };
        let (x, y) = (rect.x() as f32, rect.y() as f32);
        let mut content = surface(rect.width() as f32 * zoom, rect.height() as f32 * zoom)?;
        painter.draw(&mut content, container, (x, y), zoom)?;
        let image = raster::render(vector::into_rgba(content)?);
        return Ok(Some(vector::Texture { image, x, y }));
    }
    let meter = &container.meter;
    if meter.w <= 0. || meter.h <= 0. {
        return Ok(None);
    }
    let origin = (meter.x, meter.y);
    let mut content = surface(meter.w * zoom, meter.h * zoom)?;
    for &i in &container.children {
        painter.draw(&mut content, &layers[i], origin, zoom)?;
    }
    let mut mask = surface(meter.w * zoom, meter.h * zoom)?;
    painter.draw(&mut mask, container, origin, zoom)?;
    Ok(Some(vector::Texture {
        image: masked(content, &mask)?,
        x: meter.x,
        y: meter.y,
    }))
}

impl Widget {
    pub(crate) fn prepare_composites(&mut self, window: &Window, cx: &App) {
        self.prepare_fields(window);
        let layers = &self.skin.layers;
        let viewport = [self.skin.width, self.skin.height];
        let needed = |layer: &Layer| {
            !layer.hidden
                && layer.container.is_none()
                && (!layer.children.is_empty() || layer.meter.needs_texture())
        };
        self.composites
            .0
            .retain(|&i, _| layers.get(i).is_some_and(needed));
        for (index, layer) in layers.iter().enumerate() {
            if !needed(layer) {
                continue;
            }
            let stamps = std::iter::once(index)
                .chain(layer.children.iter().copied())
                .map(|i| Stamp::new(i, &layers[i]))
                .collect::<Vec<_>>();
            if self
                .composites
                .0
                .get(&index)
                .is_some_and(|f| f.viewport == viewport && f.stamps == stamps)
            {
                continue;
            }
            let painter = Painter {
                window,
                fields: &self.fields,
                fonts: cx.global::<Fonts>().0.as_ref(),
                accurate: self.skin.accurate_text(),
            };
            let texture = match compose(&painter, layer, layers, viewport, 1.0) {
                Ok(texture) => texture,
                Err(error) => {
                    eprintln!("Drawing [{}]: {error:#}", layer.section.name);
                    None
                }
            };
            self.composites.0.insert(
                index,
                Frame {
                    stamps,
                    texture,
                    viewport,
                },
            );
        }
    }
}

impl Composites {
    pub(super) fn texture(&self, index: usize) -> Option<&vector::Texture> {
        self.0.get(&index)?.texture.as_ref()
    }

    pub(super) fn images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.0
            .values()
            .filter_map(|f| f.texture.as_ref().map(|t| &t.image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meter::Fill;

    #[test]
    fn container_alpha_is_applied_once_after_the_contents_are_composited() -> Result<()> {
        let mut content = surface(3., 1.)?;
        surface::rectangle(
            &mut content,
            [0., 0., 3., 1.],
            Fill::solid(0xff0000ff),
            tiny_skia::Transform::identity(),
        );
        surface::rectangle(
            &mut content,
            [1., 0., 2., 1.],
            Fill::solid(0x0000ff80),
            tiny_skia::Transform::identity(),
        );
        let mut mask = surface(3., 1.)?;
        surface::rectangle(
            &mut mask,
            [0., 0., 2., 1.],
            Fill::solid(0x11aa4480),
            tiny_skia::Transform::identity(),
        );
        let output = masked(content, &mask)?;
        let bytes = output.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [0, 0, 255, 128]);
        assert!(bytes[4].abs_diff(128) <= 2 && bytes[6].abs_diff(127) <= 2);
        assert_eq!(bytes[7], 128);
        assert_eq!(bytes[8..], [0, 0, 0, 0]);
        Ok(())
    }
}
