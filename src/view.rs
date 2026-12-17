use crate::{
    Widget, input,
    meter::{Align, Fit, Kind},
};
use gpui::{Context, prelude::*, *};

impl Render for Widget {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative().overflow_hidden();
        let interactive = input::interactive(&self.skin.config);
        if !interactive {
            root = root.window_control_area(WindowControlArea::Drag);
        }
        if let Some(path) = &self.background {
            root = root.child(img(path.clone()).absolute().top_0().left_0());
        }
        for (index, state) in self.skin.layers.iter().enumerate() {
            if state.hidden {
                continue;
            }
            let meter = &state.meter;
            let mut layer = div()
                .absolute()
                .left(px(meter.x))
                .top(px(meter.y))
                .w(px(meter.w))
                .h(px(meter.h))
                .bg(rgba(meter.color))
                .overflow_hidden();
            match &meter.kind {
                Kind::Solid => {}
                Kind::Image(pic) => {
                    let fit = match pic.fit {
                        Fit::Fill => ObjectFit::Fill,
                        Fit::Contain => ObjectFit::Contain,
                        Fit::Cover => ObjectFit::Cover,
                    };
                    layer = layer.child(
                        img(pic.path.clone())
                            .size_full()
                            .object_fit(fit)
                            .grayscale(pic.grayscale)
                            .opacity(pic.alpha),
                    );
                }
                Kind::Bar {
                    color, vertical, ..
                } => {
                    let fraction = state.fraction;
                    let fill = div().absolute().left_0().bottom_0().bg(rgba(*color));
                    layer = layer.child(if *vertical {
                        fill.w_full().h(px(meter.h * fraction))
                    } else {
                        fill.w(px(meter.w * fraction)).h_full()
                    });
                }
                Kind::String(label) => {
                    let inset = if self
                        .skin
                        .config
                        .get("accuratetext")
                        .is_some_and(|v| v == "1")
                    {
                        0.
                    } else {
                        label.size / 6.
                    };
                    let value = state.text.replace("\r\n", "\n");
                    let wrap = label.wrap && meter.h >= label.size * 1.8;
                    let line_height = if wrap || value.contains('\n') {
                        (label.size * 1.17).round()
                    } else {
                        meter.h
                    };
                    let text = |offset: f32, color: u32| {
                        div()
                            .absolute()
                            .top(px(offset))
                            .left(px(offset + inset))
                            .w(px((meter.w - 2. * inset).max(0.)))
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
            root = if input::interactive(&state.section.options) {
                root.child(input::bind(layer.occlude(), Some(index), cx))
            } else {
                root.child(layer)
            };
        }
        if let Some(editor) = &mut self.editor {
            root = root.child(editor.draw(window, cx));
        }
        if interactive {
            input::bind(root, None, cx).into_any_element()
        } else {
            root.into_any_element()
        }
    }
}
