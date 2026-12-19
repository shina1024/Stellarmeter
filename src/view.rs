use crate::{
    Widget, input,
    meter::{Align, Fit, Kind, Label},
    skin::Skin,
};
use gpui::{Context, prelude::*, *};
use std::sync::Arc;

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

impl Skin {
    pub fn layout(&mut self, window: &Window) -> anyhow::Result<bool> {
        self.reflow(|label, text, wrap| measure(window, label, text, wrap))
    }
}

fn label_font(label: &Label) -> Font {
    let mut face = font(label.face.clone());
    if label.bold {
        face.weight = FontWeight::BOLD;
    }
    if label.italic {
        face.style = FontStyle::Italic;
    }
    face
}

fn natural_height(window: &Window, label: &Label) -> f32 {
    let system = window.text_system();
    let face = system.resolve_font(&label_font(label));
    let size = px(label.size);
    f32::from(system.ascent(face, size) - system.descent(face, size)).max(1.)
}

fn measure(
    window: &Window,
    label: &Label,
    text: &str,
    wrap: Option<f32>,
) -> anyhow::Result<(f32, f32)> {
    let font = label_font(label);
    let text = text.replace("\r\n", "\n");
    let run = TextRun {
        font,
        len: text.len(),
        color: rgba(label.color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let lines =
        window
            .text_system()
            .shape_text(text.into(), px(label.size), &[run], wrap.map(px), None)?;
    let mut width = 0_f32;
    let mut height = 0_f32;
    let spacing = natural_height(window, label);
    for line in lines {
        let size = line.size(px(spacing));
        width = width.max(size.width.into());
        height += f32::from(size.height);
    }
    if wrap.is_some() && height > spacing {
        height += 1.;
    }
    Ok((width, height.max(spacing)))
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
            .chain(
                self.skin
                    .layers
                    .iter()
                    .filter_map(|layer| match &layer.meter.kind {
                        Kind::Image(pic) => pic.image.as_ref(),
                        Kind::Rotator(hand) => hand.image.as_ref(),
                        Kind::Bitmap(bitmap) => bitmap.image.as_ref(),
                        Kind::Button(button) => Some(button.image()),
                        _ => None,
                    }),
            )
            .cloned()
            .collect()
    }

    pub fn update_layout(&mut self, window: &mut Window) -> anyhow::Result<()> {
        if self.skin.layout(window)? {
            self.background = crate::background::load(&self.skin)?;
            window.resize(size(px(self.skin.width), px(self.skin.height)));
        }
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

fn vector(drawing: std::sync::Arc<crate::vector::Drawing>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for mesh in &drawing.meshes {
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
                    Ok(path) => window.paint_path(path, paint(mesh.color)),
                    Err(error) => eprintln!("Path: {error:#}"),
                }
            }
        },
    )
    .size_full()
}

impl Widget {
    pub fn surface(&self, window: &Window, mut cx: Option<&mut Context<Self>>) -> Div {
        let mut root = div()
            .bg(paint(self.skin.fill))
            .size_full()
            .relative()
            .overflow_hidden();
        if let Some(path) = &self.background {
            root = root.child(img(path.clone()).absolute().top_0().left_0());
        }
        for (index, state) in self.skin.layers.iter().enumerate() {
            if state.hidden {
                continue;
            }
            let meter = &state.meter;
            let clip = !matches!(meter.kind, Kind::Rotator(_) | Kind::Bitmap(_));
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
                Kind::Bar {
                    color, vertical, ..
                } => {
                    let fraction = state.fraction;
                    let fill = div().absolute().left_0().bottom_0().bg(rgba(*color));
                    layer = layer.child(if *vertical {
                        fill.w_full().h(px(h * fraction))
                    } else {
                        fill.w(px(w * fraction)).h_full()
                    });
                }
                Kind::String(label) => {
                    let inset = label.inset(self.skin.accurate_text());
                    let value = state.text.replace("\r\n", "\n");
                    let wrap = label.wrap && h >= label.size * 1.8;
                    let line_height = if label.auto_height {
                        natural_height(window, label)
                    } else if wrap || value.contains('\n') {
                        label.line_height()
                    } else {
                        h
                    };
                    let text = |offset: f32, color: u32| {
                        div()
                            .absolute()
                            .top(px(offset))
                            .left(px(offset + inset))
                            .w(px((w - 2. * inset).max(0.)))
                            .font_family(label.face.clone())
                            .text_size(px(label.size))
                            .line_height(px(line_height))
                            .font_weight(if label.bold {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_align(match label.align {
                                Align::Left => TextAlign::Left,
                                Align::Center => TextAlign::Center,
                                Align::Right => TextAlign::Right,
                            })
                            .when(label.italic, |text| text.italic())
                            .when(!wrap, |text| text.whitespace_nowrap())
                            .when(wrap, |text| text.whitespace_normal())
                            .text_color(rgba(color))
                            .child(value.clone())
                    };
                    if let Some(color) = label.shadow {
                        layer = layer.child(text(1., color));
                    }
                    layer = layer.child(text(0., label.color));
                }
            }
            let layer = outer.child(layer);
            let button = matches!(meter.kind, Kind::Button(_));
            root = if (button || input::interactive(&state.section.options))
                && let Some(cx) = cx.as_deref_mut()
            {
                root.child(input::bind(
                    layer.occlude(),
                    Some(index),
                    button,
                    input::cursor(&state.section.options, &self.skin.config),
                    cx,
                ))
            } else {
                root.child(layer)
            };
        }
        root
    }
}

impl Render for Widget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.animate(window);
        self.textures.sync(self.images(), window);
        let mut root = self.surface(window, Some(cx));
        let interactive = input::interactive(&self.skin.config);
        if !interactive {
            root = root.window_control_area(WindowControlArea::Drag);
        }
        if let Some(editor) = &mut self.editor {
            root = root.child(editor.draw(window, cx));
        }
        if interactive {
            input::bind(
                root,
                None,
                false,
                input::cursor(&self.skin.config, &self.skin.config),
                cx,
            )
            .into_any_element()
        } else {
            root.into_any_element()
        }
    }
}
