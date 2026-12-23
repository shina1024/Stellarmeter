use super::TextLayout;
use crate::{
    meter::{Fill, Label, textedit::Field},
    view::{
        composite::surface::{Painter, clip, rectangle},
        label::{row::Canvas, shadow},
    },
};
use anyhow::Result;
use gpui::{Bounds, Pixels, point, px};
use tiny_skia::{Pixmap, Transform};

impl TextLayout {
    pub(in crate::view) fn rasterize(
        &self,
        painter: &Painter,
        target: &mut Pixmap,
        label: &Label,
        field: &Field,
        matrix: Transform,
    ) -> Result<()> {
        let r = self.rect;
        let rect = [
            f32::from(r.origin.x),
            f32::from(r.origin.y),
            f32::from(r.size.width),
            f32::from(r.size.height),
        ];
        let mask = clip(target, rect, matrix);
        let mut canvas = Canvas {
            fonts: painter.fonts,
            target,
            clip: mask.as_ref(),
            matrix,
            inline: None,
            shadow: None,
        };
        let quad = |canvas: &mut Canvas, rect: Bounds<Pixels>, color| {
            let bounds = [
                f32::from(r.origin.x + rect.origin.x),
                f32::from(r.origin.y + rect.origin.y),
                f32::from(rect.size.width),
                f32::from(rect.size.height),
            ];
            let [x, y, w, h] = bounds;
            if let Some(area) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                let [red, green, blue, alpha] = u32::to_be_bytes(color);
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(red, green, blue, alpha);
                canvas
                    .target
                    .fill_rect(area, &paint, canvas.matrix, canvas.clip);
            }
        };
        if self.focused {
            for &rect in &self.selection {
                quad(&mut canvas, rect, field.selection_color);
            }
        }
        shadow::draw(&mut canvas, label, &self.pass, r.origin)?;
        for effect in &self.effects {
            effect.rasterize(&mut canvas, self.align, r.origin)?;
        }
        canvas.inline = Some(&label.inline);
        self.pass.rasterize(&mut canvas, self.align, r.origin)?;
        if self.focused {
            for &rect in &self.marked {
                quad(
                    &mut canvas,
                    Bounds::from_corners(
                        point(rect.left(), rect.bottom() - px(1.)),
                        rect.bottom_right(),
                    ),
                    field.caret_color,
                );
            }
            if self.caret_on && !field.read_only {
                quad(&mut canvas, self.caret, field.caret_color);
            }
            let [x, y, w, h] = self.outer;
            let b = field.border.min(w / 2.).min(h / 2.);
            for edge in [
                [x, y, w, b],
                [x, y + h - b, w, b],
                [x, y + b, b, h - 2. * b],
                [x + w - b, y + b, b, h - 2. * b],
            ] {
                rectangle(canvas.target, edge, Fill::solid(field.border_color), matrix);
            }
        }
        Ok(())
    }
}
