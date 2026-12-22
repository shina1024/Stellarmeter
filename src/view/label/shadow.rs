use super::{Pass, row::Canvas};
use crate::meter::{Label, inline::Shadow};
use anyhow::{Context, Result};
use image::{GrayImage, imageops};
use tiny_skia::{IntSize, Mask, Paint, Pixmap, Rect, Transform};

fn shadow_mask(pixels: &Pixmap, blur: f32) -> Result<Mask> {
    let (w, h) = (pixels.width(), pixels.height());
    let size = IntSize::from_wh(w, h).context("invalid shadow size")?;
    let mut mask = Mask::from_pixmap(pixels.as_ref(), tiny_skia::MaskType::Alpha);
    if blur > 0. {
        let alpha = GrayImage::from_raw(w, h, mask.take()).context("invalid shadow pixels")?;
        let blurred = if blur < 1. {
            imageops::blur(&alpha, blur)
        } else {
            imageops::fast_blur(&alpha, blur)
        };
        mask = Mask::from_vec(blurred.into_raw(), size).context("invalid shadow mask")?;
    }
    Ok(mask)
}

fn tint(target: &mut Pixmap, shadow: &Shadow, pixels: &Pixmap, scale: f32) -> Result<()> {
    let mask = shadow_mask(pixels, shadow.blur * scale)?;
    let [r, g, b, a] = shadow.color.to_be_bytes();
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, a);
    let rect = Rect::from_xywh(0., 0., target.width() as f32, target.height() as f32)
        .context("invalid shadow bounds")?;
    target.fill_rect(rect, &paint, Transform::identity(), Some(&mask));
    Ok(())
}

pub(super) fn draw(
    canvas: &mut Canvas,
    label: &Label,
    pass: &Pass,
    at: gpui::Point<gpui::Pixels>,
) -> Result<()> {
    for (index, shadow) in label.inline.shadows() {
        if shadow.color & 255 == 0
            || !label
                .inline
                .spans
                .iter()
                .any(|s| s.style.shadows.contains(&index))
        {
            continue;
        }
        let mut pixels = Pixmap::new(canvas.target.width(), canvas.target.height())
            .context("invalid shadow surface")?;
        let mut source = Canvas {
            target: &mut pixels,
            fonts: canvas.fonts,
            clip: canvas.clip,
            matrix: canvas.matrix.pre_translate(shadow.x, shadow.y),
            inline: Some(&label.inline),
            shadow: Some(index),
        };
        pass.rasterize(&mut source, label.align, at)?;
        let (x, y) = canvas.matrix.get_scale();
        tint(canvas.target, shadow, &pixels, x.max(y).min(4.))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_skia::ColorU8;

    #[test]
    fn tint_multiplies_color_and_glyph_opacity_before_blending() -> Result<()> {
        let mut source = Pixmap::new(3, 1).unwrap();
        source.pixels_mut()[1] = ColorU8::from_rgba(25, 36, 126, 128).premultiply();
        let mut target = Pixmap::new(3, 1).unwrap();
        let shadow = Shadow {
            x: 0.,
            y: 0.,
            blur: 0.,
            color: 0xff000080,
        };
        tint(&mut target, &shadow, &source, 1.)?;
        assert_eq!(target.data(), [0, 0, 0, 0, 64, 0, 0, 64, 0, 0, 0, 0]);
        Ok(())
    }

    #[test]
    fn blur_softens_the_silhouette_in_both_directions() -> Result<()> {
        let mut source = Pixmap::new(21, 21).unwrap();
        source.pixels_mut()[220] = ColorU8::from_rgba(255, 255, 255, 255).premultiply();
        for sigma in [0.75, 2.5] {
            let mask = shadow_mask(&source, sigma)?;
            let data = mask.data();
            assert!((1..255).contains(&data[220]));
            assert!(data[221] > 0 && data[241] > 0);
            assert_eq!(data[0], 0);
        }
        Ok(())
    }
}
