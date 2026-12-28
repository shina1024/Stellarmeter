mod composite;
mod direct2d;
pub(crate) use direct2d::Devices;
mod label;
mod zoom;
use crate::{
    Widget, input,
    meter::{Fit, Kind},
    skin::Skin,
};
pub use composite::{Composites, Fonts};
use gpui::{Context, prelude::*, *};
pub(crate) use label::edit::TextLayout;
use std::{path::Path, sync::Arc};
pub use zoom::Zoom;

fn push_cursor_regions(
    skin: &Skin,
    index: usize,
    state: &crate::layer::Layer,
    zoom: f32,
    priority: u32,
    cursor: isize,
    regions: &mut Vec<crate::desktop::CursorRegion>,
) {
    if let Kind::Shape(drawing) = &state.meter.kind {
        if state.hidden {
            return;
        }
        let m = &state.meter;
        let clip = state.container.and_then(|p| skin.visible_bounds(p));
        if state.container.is_some() && clip.is_none() {
            return;
        }
        for &[dx, dy, w, h] in drawing.hitboxes.iter().flatten() {
            let (mut x, mut y) = (
                (m.x + m.padding[0] + dx) * zoom,
                (m.y + m.padding[1] + dy) * zoom,
            );
            let (mut right, mut bottom) = (x + w * zoom, y + h * zoom);
            if let Some([cx, cy, cw, ch]) = clip {
                x = x.max(cx * zoom);
                y = y.max(cy * zoom);
                right = right.min((cx + cw) * zoom);
                bottom = bottom.min((cy + ch) * zoom);
            }
            if right > x && bottom > y {
                regions.push(crate::desktop::CursorRegion {
                    bounds: [x, y, right - x, bottom - y],
                    priority,
                    cursor,
                });
            }
        }
    } else if let Some([x, y, w, h]) = skin.visible_bounds(index) {
        regions.push(crate::desktop::CursorRegion {
            bounds: [x * zoom, y * zoom, w * zoom, h * zoom],
            priority,
            cursor,
        });
    }
}

#[derive(Default)]
pub struct Textures(Vec<Arc<RenderImage>>);

impl Textures {
    pub fn sync(&mut self, next: Vec<Arc<RenderImage>>, window: &mut Window) {
        for image in std::mem::replace(&mut self.0, next) {
            if !self.0.iter().any(|current| current.id == image.id) {
                let _ = window.drop_image(image);
            }
        }
    }
}

pub fn measure_text(
    window: &Window,
    label: &crate::meter::Label,
    text: &str,
    wrap: Option<f32>,
    accurate: bool,
) -> (f32, f32) {
    if !label.editable
        && wrap.is_none()
        && !label.inline.spans.is_empty()
        && let Ok(size) = direct2d::text::measure(label, text, accurate)
    {
        return size;
    }
    label::measure(window, label, text, wrap, accurate)
}

impl Skin {
    pub fn layout(&mut self, window: &Window) -> anyhow::Result<bool> {
        let accurate = self.accurate_text();
        self.reflow(|label, text, wrap| Ok(measure_text(window, label, text, wrap, accurate)))
    }
}

impl Widget {
    pub fn animate(&mut self, window: &Window) {
        let now = std::time::Instant::now();
        let mut animating = false;
        for layer in &mut self.skin.layers {
            if let Kind::Bitmap(bitmap) = &mut layer.meter.kind {
                match bitmap.animate(now, self.skin.transition_update) {
                    Ok(active) => animating |= active,
                    Err(error) => eprintln!("Bitmap: {error:#}"),
                }
            }
        }
        if animating {
            window.request_animation_frame();
        }
    }

    pub fn images(&self) -> Vec<Arc<RenderImage>> {
        self.background
            .iter()
            .chain(self.composites.images())
            .chain(self.zoom.images())
            .chain(
                self.skin
                    .layers
                    .iter()
                    .filter_map(|layer| match &layer.meter.kind {
                        Kind::Image(pic) => pic.image.as_ref(),
                        Kind::Shape(shape) => shape.texture.as_ref().map(|t| &t.image),
                        Kind::Roundline(line) => line.drawing.texture.as_ref().map(|t| &t.image),
                        Kind::Graph(graph) => graph.drawing.texture.as_ref().map(|t| &t.image),
                        Kind::Rotator(hand) => hand.image.as_ref(),
                        Kind::Bitmap(bitmap) => bitmap.image.as_ref(),
                        Kind::Button(button) => Some(button.image()),
                        Kind::Svg(svg) => svg.image.as_ref(),
                        _ => None,
                    }),
            )
            .cloned()
            .collect()
    }

    pub fn update_layout(&mut self, window: &mut Window) -> anyhow::Result<()> {
        if self.skin.layout(window)? {
            self.background = crate::background::load(&self.skin)?;
            let (width, height) = self.window_dimensions();
            crate::raster::check_size(width.ceil() as u32, height.ceil() as u32)?;
            window.resize(size(px(width), px(height)));
        }
        self.sync_tooltips(window);
        Ok(())
    }
}

fn paint(fill: crate::meter::Fill) -> Background {
    if fill.start == fill.end {
        return rgba(fill.start).into();
    }
    linear_gradient(
        (fill.angle + 90.).rem_euclid(360.),
        linear_color_stop(rgba(fill.start), 0.),
        linear_color_stop(rgba(fill.end), 1.),
    )
}

fn bevel(bevel: crate::meter::Bevel, x: f32, y: f32, w: f32, h: f32) -> Div {
    let (light, dark) = bevel.colors();
    let thickness = px(2.);
    div()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(px(w))
                .h(thickness)
                .bg(rgba(light)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .w(thickness)
                .h(px(h))
                .bg(rgba(light)),
        )
        .child(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .w(px(w))
                .h(thickness)
                .bg(rgba(dark)),
        )
        .child(
            div()
                .absolute()
                .right_0()
                .top_0()
                .w(thickness)
                .h(px(h))
                .bg(rgba(dark)),
        )
}

fn vector(drawing: std::sync::Arc<crate::vector::Drawing>) -> AnyElement {
    if let Some(texture) = &drawing.texture {
        return img(texture.image.clone())
            .absolute()
            .left(px(texture.x))
            .top(px(texture.y))
            .into_any_element();
    }
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for mesh in &drawing.meshes {
                let crate::vector::Brush::Color(color) = mesh.brush else {
                    continue;
                };
                let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
                    fill_rule: FillRule::NonZero,
                }));
                for triangle in mesh.geometry.indices.as_chunks::<3>().0 {
                    let points = triangle.map(|index| {
                        let vertex = mesh.geometry.vertices[index as usize];
                        bounds.origin + point(px(vertex.x), px(vertex.y))
                    });
                    path.add_polygon(&points, true);
                }
                match path.build() {
                    Ok(path) => window.paint_path(path, paint(color)),
                    Err(error) => eprintln!("Path: {error:#}"),
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}

impl Widget {
    pub fn surface(&self, window: &Window, cx: Option<&mut Context<Self>>) -> Div {
        if self.presentation.zoom != 1.0 {
            return self.zoom_surface(cx);
        }
        let mut root = div().size_full().relative().overflow_hidden();
        let mut first = 0;
        if let Some((image, count)) = self.composites.base() {
            root = root.child(
                img(image.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(self.skin.width))
                    .h(px(self.skin.height))
                    .object_fit(ObjectFit::Fill),
            );
            first = count;
        } else {
            root = root.bg(paint(self.skin.fill));
            if let Some(path) = &self.background {
                root = root.child(img(path.clone()).absolute().top_0().left_0());
            }
        }
        if let Some(skin_bevel) = self.skin.bevel {
            root = root.child(bevel(skin_bevel, 0., 0., self.skin.width, self.skin.height));
        }
        for (index, state) in self.skin.layers.iter().enumerate().skip(first) {
            if state.hidden || state.container.is_some() {
                continue;
            }
            let meter = &state.meter;
            if let Some(meter_bevel) = meter.bevel {
                root = root.child(bevel(
                    meter_bevel,
                    meter.x - 2.,
                    meter.y - 2.,
                    meter.w + 4.,
                    meter.h + 4.,
                ));
            }
            if !state.children.is_empty() || meter.needs_texture() {
                if let Some(texture) = self.composites.texture(index) {
                    root = root.child(
                        img(texture.image.clone())
                            .absolute()
                            .left(px(texture.x))
                            .top(px(texture.y)),
                    );
                }
                continue;
            }
            let clip = match &meter.kind {
                Kind::String(label) => label.wrap || meter.edit.is_some(),
                Kind::Rotator(_) | Kind::Bitmap(_) | Kind::Shape(_) => false,
                _ => true,
            };
            let outer = div()
                .absolute()
                .left(px(meter.x))
                .top(px(meter.y))
                .w(px(meter.w))
                .h(px(meter.h))
                .bg(paint(meter.fill))
                .when(clip, |d| d.overflow_hidden());
            let (w, h) = meter.content_size();
            let mut layer = div()
                .absolute()
                .left(px(meter.padding[0]))
                .top(px(meter.padding[1]))
                .w(px(w))
                .h(px(h))
                .when(clip, |d| d.overflow_hidden());
            match &meter.kind {
                Kind::Solid => {}
                Kind::Button(button) => {
                    layer = layer.child(img(button.image().clone()).size_full());
                }
                Kind::Graph(graph) => {
                    layer = layer.child(vector(graph.drawing.clone()));
                }
                Kind::Roundline(line) => {
                    layer = layer.child(vector(line.drawing.clone()));
                }
                Kind::Bitmap(bitmap) => {
                    if let Some(image) = &bitmap.image {
                        layer = layer.child(
                            img(image.clone())
                                .absolute()
                                .left(px(bitmap.offset))
                                .top_0(),
                        );
                    }
                }
                Kind::Rotator(hand) => {
                    if let Some(image) = &hand.image {
                        layer = layer.child(
                            img(image.clone())
                                .absolute()
                                .left(px(hand.offset.0))
                                .top(px(hand.offset.1)),
                        );
                    }
                }
                Kind::Shape(drawing) => {
                    layer = layer.child(vector(drawing.clone()));
                }
                Kind::Image(pic) => {
                    let fit = match pic.fit {
                        Fit::Fill => ObjectFit::Fill,
                        Fit::Contain => ObjectFit::Contain,
                        Fit::Cover => ObjectFit::Cover,
                    };
                    if let Some(image) = &pic.image {
                        layer = layer.child(img(image.clone()).size_full().object_fit(fit));
                    }
                }
                Kind::Svg(svg) => {
                    if let Some(image) = &svg.image {
                        layer = layer.child(img(image.clone()).size_full());
                    }
                }
                Kind::Bar(bar) => {
                    let [x, y, width, height] = bar.area(w, h, state.fraction);
                    layer = layer.child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .w(px(width))
                            .h(px(height))
                            .bg(rgba(bar.color)),
                    );
                }
                Kind::String(label) => {
                    layer = label::draw(
                        layer,
                        window,
                        meter.display_label(label),
                        &state.text,
                        (w, h),
                        self.skin.accurate_text(),
                    );
                }
            }
            root = root.child(outer.child(layer));
        }
        if let Some(cx) = cx
            && !self.presentation.selected
        {
            if self.presentation.effective_draggable()
                && !self.skin.measures.has_mouse_drag_action()
            {
                let [x, y, w, h] = self.skin.drag_area();
                if w > 0. && h > 0. {
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y))
                            .w(px(w))
                            .h(px(h))
                            .window_control_area(WindowControlArea::Drag),
                    );
                }
            }
            for (index, state) in self.skin.layers.iter().enumerate() {
                let button = matches!(state.meter.kind, Kind::Button(_));
                let field = state.meter.edit.is_some() && self.skin.accurate_text();
                if !button && !field && !input::interactive(&state.section.options) {
                    continue;
                }
                if !state.hidden
                    && let Kind::Shape(drawing) = &state.meter.kind
                {
                    let m = &state.meter;
                    let clip = if let Some(p) = state.container {
                        let Some(bounds) = self.skin.visible_bounds(p) else {
                            continue;
                        };
                        Some(bounds)
                    } else {
                        None
                    };
                    let area = input::shape::Area {
                        index,
                        drawing: drawing.clone(),
                        origin: (m.x + m.padding[0], m.y + m.padding[1]),
                        clip,
                        scale: 1.0,
                        cursor: input::cursor(
                            &state.section.options,
                            &self.skin.config,
                            &state.mouse_actions,
                            button,
                        ),
                    };
                    root = root.child(input::shape::bind(area, cx));
                    continue;
                }
                let Some([x, y, w, h]) = self.skin.visible_bounds(index) else {
                    continue;
                };
                let hitbox = div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(w))
                    .h(px(h))
                    .occlude();
                let hitbox = input::bind(
                    hitbox,
                    Some(index),
                    button,
                    input::cursor(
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
        }
        root
    }

    fn cursor_regions(&self, zoom: f32) -> Vec<crate::desktop::CursorRegion> {
        let base = self.path.parent().unwrap_or_else(|| Path::new(""));
        let mut regions = Vec::new();
        if input::interactive(&self.skin.config)
            && let Some(cursor) = input::cursor_handle(
                &self.skin.config,
                &self.skin.config,
                &self.skin.mouse_actions,
                false,
                base,
            )
        {
            regions.push(crate::desktop::CursorRegion {
                bounds: [0., 0., self.skin.width * zoom, self.skin.height * zoom],
                priority: 0,
                cursor,
            });
        }
        for (index, state) in self.skin.layers.iter().enumerate() {
            let button = matches!(state.meter.kind, Kind::Button(_));
            let field = state.meter.edit.is_some() && self.skin.accurate_text();
            if !button && !field && !input::interactive(&state.section.options) {
                continue;
            }
            let cursor = input::cursor_handle(
                &state.section.options,
                &self.skin.config,
                &state.mouse_actions,
                button,
                base,
            )
            .unwrap_or(0);
            push_cursor_regions(
                &self.skin,
                index,
                state,
                zoom,
                index as u32 + 1,
                cursor,
                &mut regions,
            );
        }
        if regions.iter().all(|region| region.cursor == 0) {
            regions.clear();
        }
        regions
    }
}

impl Render for Widget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_selection_registration(window, cx);
        let selected = crate::desktop::selection::is_selected(cx, &self.path);
        if let Ok(hwnd) = crate::desktop::handle(window)
            && let Err(error) = self.presentation.set_selected(selected, hwnd)
        {
            eprintln!("Selection style: {error:#}");
        }
        if self
            .tooltips
            .scale_changed(window.scale_factor() * self.presentation.zoom)
        {
            self.sync_tooltips(window);
        }
        self.animate(window);
        if self.presentation.zoom == 1.0 {
            self.prepare_composites(window, cx);
        } else {
            self.prepare_zoom(window, cx);
        }
        self.textures.sync(self.images(), window);
        let zoom = self.presentation.zoom;
        let regions = if selected {
            Vec::new()
        } else {
            self.cursor_regions(zoom)
        };
        self.presentation
            .set_cursor_regions(regions, window.scale_factor());
        if selected {
            let surface = self.surface(window, Some(cx)).opacity(0.9);
            let overlay = self.selection_overlay(cx);
            let root = div()
                .size_full()
                .relative()
                .child(div().absolute().size_full().bg(rgba(0x0000001A)))
                .child(surface)
                .child(overlay);
            if let Some(focus) = &self.focus {
                return root
                    .id("skin-selection-root")
                    .track_focus(focus)
                    .on_key_down(cx.listener(Widget::selection_key))
                    .into_any_element();
            }
            return root.into_any_element();
        }
        let root = self.surface(window, Some(cx));
        let interactive =
            input::interactive(&self.skin.config) || self.skin.measures.has_mouse_measure();
        let has_mouse = self.skin.measures.has_mouse_measure();
        let has_dragdrop = self.skin.measures.has_dragdrop_measure();
        let mut root = if interactive {
            let bound = input::bind(
                root,
                None,
                false,
                input::cursor(
                    &self.skin.config,
                    &self.skin.config,
                    &self.skin.mouse_actions,
                    false,
                ),
                cx,
            );
            if has_mouse {
                input::bind_mouse_measure(bound, cx)
            } else {
                bound
            }
        } else {
            input::bind_context(root, cx)
        };
        if has_dragdrop {
            root = input::bind_file_drop(root, cx);
        }
        root.into_any_element()
    }
}
