use super::composite::{
    self, Fonts,
    surface::{self, Painter},
};
use crate::{
    Widget,
    meter::{Bevel, Fill, Fit, Kind},
    raster, vector,
};
use gpui::{prelude::*, *};
use std::sync::Arc;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

#[derive(PartialEq)]
struct Stamp {
    focused: Option<usize>,
    dpi: u32,
    accurate: bool,
    zoom: u32,
    viewport: [f32; 2],
    background: Option<ImageId>,
    fill: Fill,
    bevel: Option<Bevel>,
    layers: Vec<composite::Stamp>,
}

impl Stamp {
    fn new(widget: &Widget, zoom: f32, dpi: f32) -> Self {
        Self {
            focused: widget.skin.focused,
            dpi: dpi.to_bits(),
            accurate: widget.skin.accurate_text(),
            zoom: zoom.to_bits(),
            viewport: [widget.skin.width, widget.skin.height],
            background: widget.background.as_ref().map(|bg| bg.image.id),
            fill: widget.skin.fill,
            bevel: widget.skin.bevel,
            layers: widget
                .skin
                .layers
                .iter()
                .enumerate()
                .map(|(index, layer)| composite::Stamp::new(index, layer))
                .collect(),
        }
    }
}

#[derive(Default)]
pub struct Zoom {
    stamp: Option<Stamp>,
    image: Option<Arc<RenderImage>>,
}

impl Zoom {
    pub(super) fn images(&self) -> impl Iterator<Item = &Arc<RenderImage>> {
        self.image.iter()
    }
}

fn draw_bevel(
    target: &mut Pixmap,
    bevel: Bevel,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    matrix: Transform,
) {
    let (light, dark) = bevel.colors();
    let thickness = 2.;
    surface::rectangle(target, [x, y, width, thickness], Fill::solid(light), matrix);
    surface::rectangle(
        target,
        [x, y, thickness, height],
        Fill::solid(light),
        matrix,
    );
    surface::rectangle(
        target,
        [x, y + height - thickness, width, thickness],
        Fill::solid(dark),
        matrix,
    );
    surface::rectangle(
        target,
        [x + width - thickness, y, thickness, height],
        Fill::solid(dark),
        matrix,
    );
}

fn render_skin(
    widget: &Widget,
    painter: &Painter,
    zoom: f32,
) -> anyhow::Result<Option<Arc<RenderImage>>> {
    let skin = &widget.skin;
    let mut target = surface::surface(skin.width * zoom, skin.height * zoom)?;
    let matrix = Transform::from_scale(zoom, zoom);
    surface::rectangle(
        &mut target,
        [0., 0., skin.width, skin.height],
        skin.fill,
        matrix,
    );
    if let Some(background) = &widget.background {
        surface::image(
            &mut target,
            &background.image,
            [0., 0., skin.width, skin.height],
            Some(&Fit::Fill),
            matrix,
        )?;
    }
    if let Some(bevel) = skin.bevel {
        draw_bevel(&mut target, bevel, 0., 0., skin.width, skin.height, matrix);
    }
    for layer in &skin.layers {
        if layer.hidden || layer.container.is_some() {
            continue;
        }
        let meter = &layer.meter;
        if let Some(bevel) = meter.bevel {
            draw_bevel(
                &mut target,
                bevel,
                meter.x - 2.,
                meter.y - 2.,
                meter.w + 4.,
                meter.h + 4.,
                matrix,
            );
        }
        if !layer.children.is_empty() || meter.needs_texture() {
            if let Some(texture) = composite::compose(
                painter,
                layer,
                &skin.layers,
                [skin.width, skin.height],
                zoom,
            )? {
                let pixels = surface::image_pixels(&texture.image)?;
                let paint = PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                };
                target.draw_pixmap(
                    0,
                    0,
                    pixels.as_ref(),
                    &paint,
                    Transform::from_translate(texture.x * zoom, texture.y * zoom),
                    None,
                );
            }
            continue;
        }
        painter.draw(&mut target, layer, (0., 0.), zoom)?;
    }
    Ok(Some(raster::render(vector::into_rgba(target)?)))
}

impl Widget {
    pub(super) fn prepare_zoom(&mut self, window: &Window, cx: &App) {
        self.prepare_fields(window);
        let zoom = self.presentation.zoom;
        let stamp = Stamp::new(self, zoom, window.scale_factor());
        if self.zoom.stamp.as_ref() == Some(&stamp) {
            return;
        }
        let painter = Painter {
            window,
            fields: &self.fields,
            fonts: cx.global::<Fonts>().0.as_ref(),
            accurate: self.skin.accurate_text(),
        };
        let native = if super::direct2d::prefix(&self.skin.layers, stamp.focused)
            == self.skin.layers.len()
        {
            super::direct2d::render(
                cx.global::<super::Devices>(),
                super::direct2d::Scene {
                    viewport: stamp.viewport,
                    fill: stamp.fill,
                    bevel: stamp.bevel,
                    layers: &self.skin.layers,
                    scale: zoom * window.scale_factor(),
                    accurate: stamp.accurate,
                    background: self.background.as_ref(),
                },
            )
            .ok()
            .map(raster::render)
        } else {
            None
        };
        let image = match native.map_or_else(
            || render_skin(self, &painter, zoom),
            |image| Ok(Some(image)),
        ) {
            Ok(image) => image,
            Err(error) => {
                eprintln!("Zoom: {error:#}");
                None
            }
        };
        self.zoom.stamp = Some(stamp);
        self.zoom.image = image;
    }

    pub(super) fn zoom_surface(&self, cx: Option<&mut Context<Self>>) -> Div {
        let zoom = self.presentation.zoom;
        let mut root = div().size_full().relative().overflow_hidden();
        if let Some(image) = &self.zoom.image {
            root = root.child(
                img(image.clone())
                    .absolute()
                    .left_0()
                    .top_0()
                    .size_full()
                    .object_fit(ObjectFit::Fill),
            );
        }
        let Some(cx) = cx else {
            return root;
        };
        if self.presentation.selected {
            return root;
        }
        if self.presentation.effective_draggable() && !self.skin.measures.has_mouse_drag_action() {
            let [x, y, w, h] = self.skin.drag_area();
            if w > 0. && h > 0. {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(x * zoom))
                        .top(px(y * zoom))
                        .w(px(w * zoom))
                        .h(px(h * zoom))
                        .window_control_area(WindowControlArea::Drag),
                );
            }
        }
        for (index, state) in self.skin.layers.iter().enumerate() {
            let button = matches!(state.meter.kind, Kind::Button(_));
            let field = state.meter.edit.is_some() && self.skin.accurate_text();
            if !button && !field && !crate::input::interactive(&state.section.options) {
                continue;
            }
            if !state.hidden
                && let Kind::Shape(drawing) = &state.meter.kind
            {
                let m = &state.meter;
                let clip = if let Some(parent) = state.container {
                    let Some(bounds) = self.skin.visible_bounds(parent) else {
                        continue;
                    };
                    Some(bounds)
                } else {
                    None
                };
                let area = crate::input::shape::Area {
                    index,
                    drawing: drawing.clone(),
                    origin: (m.x + m.padding[0], m.y + m.padding[1]),
                    clip,
                    scale: zoom,
                    cursor: crate::input::cursor(
                        &state.section.options,
                        &self.skin.config,
                        &state.mouse_actions,
                        button,
                    ),
                };
                root = root.child(crate::input::shape::bind(area, cx));
                continue;
            }
            let Some([x, y, w, h]) = self.skin.visible_bounds(index) else {
                continue;
            };
            let hitbox = div()
                .absolute()
                .left(px(x * zoom))
                .top(px(y * zoom))
                .w(px(w * zoom))
                .h(px(h * zoom))
                .occlude();
            let hitbox = crate::input::bind(
                hitbox,
                Some(index),
                button,
                crate::input::cursor(
                    &state.section.options,
                    &self.skin.config,
                    &state.mouse_actions,
                    button,
                ),
                cx,
            );
            if field {
                let focus = self
                    .fields
                    .focus
                    .as_ref()
                    .filter(|f| f.index == index)
                    .map(|f| f.handle.clone());
                root = root.child(crate::textedit::bind(hitbox, index, focus, cx));
            } else {
                root = root.child(hitbox);
            }
        }
        root
    }
}
