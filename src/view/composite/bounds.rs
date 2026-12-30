use crate::{layer::Layer, meter::Kind};
use tiny_skia::{IntRect, Rect};

pub(super) fn bounds(layer: &Layer, window: [f32; 2]) -> Option<IntRect> {
    let m = &layer.meter;
    let (x, y) = (m.x + m.padding[0], m.y + m.padding[1]);
    let (w, h) = m.content_size();
    let base = Rect::from_xywh(m.x, m.y, m.w, m.h).and_then(|r| r.transform(m.matrix));
    let content = match &m.kind {
        Kind::Shape(drawing) => {
            let (mut left, mut top) = (x, y);
            let (mut right, mut bottom) = (x + w, y + h);
            for p in drawing
                .meshes
                .iter()
                .flat_map(|mesh| &mesh.geometry.vertices)
            {
                left = left.min(x + p.x);
                top = top.min(y + p.y);
                right = right.max(x + p.x);
                bottom = bottom.max(y + p.y);
            }
            Rect::from_ltrb(left, top, right, bottom)?
        }
        Kind::String(label) => {
            let pad = label.size * 0.5 + 2.;
            let (dx, dy) = label.inline.shadows().fold((pad, pad), |(x, y), (_, s)| {
                (
                    x.max(s.x.abs() + s.blur * 3. + 2.),
                    y.max(s.y.abs() + s.blur * 3. + 2.),
                )
            });
            Rect::from_xywh(x, y, w, h)?.outset(dx, dy)?
        }
        Kind::Rotator(hand) if hand.frame.is_some() => {
            let frame = hand.frame.as_ref()?;
            Rect::from_xywh(
                x + frame.offset.0,
                y + frame.offset.1,
                frame.size.0 as f32,
                frame.size.1 as f32,
            )?
        }
        Kind::Bitmap(bitmap) if bitmap.image.is_some() => {
            let size = bitmap.image.as_ref()?.size(0);
            Rect::from_xywh(
                x + bitmap.offset,
                y,
                size.width.0 as f32,
                size.height.0 as f32,
            )?
        }
        Kind::Button(button) if button.image().is_some() => Rect::from_xywh(x, y, m.w, m.h)?,
        _ => Rect::from_xywh(x, y, w, h)?,
    };
    let content = content.transform(m.content_matrix())?;
    let visual = match base {
        Some(base) => base.join(&content)?,
        None => content,
    };
    let viewport = Rect::from_xywh(0., 0., window[0], window[1])?;
    visual.outset(1., 1.)?.intersect(&viewport)?.round_out()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, skin::Skin};
    use image::{Rgba, RgbaImage};

    #[test]
    fn padded_button_bounds_include_rainmeter_full_meter_draw_extent() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("frames.png");
        RgbaImage::from_pixel(12, 4, Rgba([255, 0, 0, 255])).save(&path)?;
        let ini = Ini::parse(
            format!(
                "[Button]\nMeter=Button\nButtonImage={}\nPadding=2,2,2,2",
                path.display()
            )
            .as_bytes(),
        )?;
        let skin = Skin::from_ini(ini, std::path::Path::new("."))?;
        let rect = bounds(&skin.layers[0], [32., 32.]).unwrap();
        assert!(rect.x() + rect.width() as i32 >= 11);
        assert!(rect.y() + rect.height() as i32 >= 11);
        Ok(())
    }
}
