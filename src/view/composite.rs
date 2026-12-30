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
    focused_caret: Option<bool>,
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
            Kind::Button(b) => b.image().map(|image| image.id),
            Kind::Image(pic) => pic.image.as_ref().map(|i| i.id),
            _ => None,
        };
        Self {
            index,
            focused_caret: m.edit.as_ref().and_then(|field| field.focused_caret),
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

struct Base {
    scale: f32,
    background: Option<ImageId>,
    accurate: bool,
    stamps: Vec<Stamp>,
    viewport: [f32; 2],
    fill: crate::meter::Fill,
    bevel: Option<crate::meter::Bevel>,
    image: Option<Arc<RenderImage>>,
}

#[derive(Default)]
pub struct Composites {
    frames: HashMap<usize, Frame>,
    base: Option<Base>,
}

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
        let fill = self.skin.fill;
        let background = self.rendering.background.as_ref().map(|bg| bg.image.id);
        let accurate = self.skin.accurate_text();
        let scale = window.scale_factor();
        let bevel = self.skin.bevel;
        if bevel.is_none()
            && background.is_none()
            && fill.start == fill.end
            && !layers.iter().any(|l| !l.hidden)
        {
            self.rendering.composites.base = None;
        } else {
            let stamps = layers
                .iter()
                .enumerate()
                .map(|(i, l)| Stamp::new(i, l))
                .collect::<Vec<_>>();
            if !self.rendering.composites.base.as_ref().is_some_and(|b| {
                b.viewport == viewport
                    && b.scale == scale
                    && b.stamps == stamps
                    && b.fill == fill
                    && b.bevel == bevel
                    && b.background == background
                    && b.accurate == accurate
            }) {
                let image = match super::direct2d::render(
                    cx.global::<super::Devices>(),
                    super::direct2d::Scene {
                        viewport,
                        fill,
                        bevel,
                        layers,
                        accurate,
                        scale,
                        background: self.rendering.background.as_ref(),
                    },
                ) {
                    Ok(image) => Some(raster::render(image)),
                    Err(error) => {
                        eprintln!("Direct2D: {error:#}");
                        None
                    }
                };
                self.rendering.composites.base = Some(Base {
                    scale,
                    background,
                    accurate,
                    stamps,
                    viewport,
                    fill,
                    bevel,
                    image,
                });
            }
        }
        let baked = self
            .rendering
            .composites
            .base()
            .map_or(0, |(_, count)| count);
        let needed = |index: usize, layer: &Layer| {
            index >= baked
                && !layer.hidden
                && layer.container.is_none()
                && (!layer.children.is_empty() || layer.meter.needs_texture())
        };
        self.rendering
            .composites
            .frames
            .retain(|&i, _| layers.get(i).is_some_and(|layer| needed(i, layer)));
        for (index, layer) in layers.iter().enumerate() {
            if !needed(index, layer) {
                continue;
            }
            let stamps = std::iter::once(index)
                .chain(layer.children.iter().copied())
                .map(|i| Stamp::new(i, &layers[i]))
                .collect::<Vec<_>>();
            if self
                .rendering
                .composites
                .frames
                .get(&index)
                .is_some_and(|f| f.viewport == viewport && f.stamps == stamps)
            {
                continue;
            }
            let painter = Painter {
                window,
                fields: &self.input.fields,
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
            self.rendering.composites.frames.insert(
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
    pub(super) fn base(&self) -> Option<(&Arc<RenderImage>, usize)> {
        let base = self.base.as_ref()?;
        Some((base.image.as_ref()?, base.stamps.len()))
    }

    pub(super) fn texture(&self, index: usize) -> Option<&vector::Texture> {
        self.frames.get(&index)?.texture.as_ref()
    }

    pub(super) fn images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.frames
            .values()
            .filter_map(|f| f.texture.as_ref().map(|t| &t.image))
            .chain(self.base().map(|(image, _)| image))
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
