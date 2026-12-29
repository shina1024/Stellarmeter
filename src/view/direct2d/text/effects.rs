use super::*;
use crate::meter::inline::Shadow;

pub(super) fn hits(
    layout: &IDWriteTextLayout,
    range: DWRITE_TEXT_RANGE,
) -> Result<Vec<DWRITE_HIT_TEST_METRICS>> {
    let mut count = 0;
    unsafe {
        let result =
            layout.HitTestTextRange(range.startPosition, range.length, 0., 0., None, &mut count);
        if count == 0 {
            result?;
            return Ok(Vec::new());
        }
        let mut metrics = vec![DWRITE_HIT_TEST_METRICS::default(); count as usize];
        layout.HitTestTextRange(
            range.startPosition,
            range.length,
            0.,
            0.,
            Some(&mut metrics),
            &mut count,
        )?;
        metrics.truncate(count as usize);
        Ok(metrics)
    }
}

impl Canvas<'_> {
    pub(super) fn effects(
        &self,
        layout: &IDWriteTextLayout,
        label: &Label,
        ranges: &[DWRITE_TEXT_RANGE],
        rect: [f32; 4],
    ) -> Result<()> {
        if ranges.is_empty() {
            return Ok(());
        }
        let [x, y, width, height] = rect;
        let inline = &label.inline;
        let mut brushes = Vec::<(DWRITE_TEXT_RANGE, ID2D1Brush)>::new();
        let mut i = 0;
        while i < ranges.len() {
            let Some(key) = inline.spans[i].style.gradient else {
                i += 1;
                continue;
            };
            let mut range = ranges[i];
            i += 1;
            while i < ranges.len() && inline.spans[i].style.gradient == Some(key) {
                range.length += ranges[i].length;
                i += 1;
            }
            let ramp = inline.gradient(key.0).context("missing inline gradient")?;
            for hit in hits(layout, range)? {
                if hit.width <= 0. || hit.height <= 0. {
                    continue;
                }
                let bounds = D2D_RECT_F {
                    left: hit.left,
                    top: hit.top,
                    right: hit.left + hit.width,
                    bottom: hit.top + hit.height,
                };
                let brush = self.gradient(
                    bounds,
                    &GradientGeometry::Linear(ramp.angle),
                    &ramp.source,
                    ramp.gamma,
                    Vector2 { x, y },
                )?;
                brushes.push((
                    DWRITE_TEXT_RANGE {
                        startPosition: hit.textPosition,
                        length: hit.length,
                    },
                    brush,
                ));
            }
        }
        unsafe {
            for (span, &range) in inline.spans.iter().zip(ranges) {
                if let Some(rgba) = span.style.color {
                    brushes.push((
                        range,
                        self.target
                            .CreateSolidColorBrush(&color(rgba), None)?
                            .cast()?,
                    ));
                }
            }
            let apply = || -> Result<()> {
                for (range, brush) in &brushes {
                    layout.SetDrawingEffect(brush, *range)?;
                }
                Ok(())
            };
            apply()?;
            if width > 0. && height > 0. {
                for (index, shadow) in inline.shadows() {
                    if !inline
                        .spans
                        .iter()
                        .any(|s| s.style.shadows.contains(&index))
                    {
                        continue;
                    }
                    let clear = self.target.CreateSolidColorBrush(&color(0), None)?;
                    for (span, &range) in inline.spans.iter().zip(ranges) {
                        if !span.style.shadows.contains(&index) {
                            layout.SetDrawingEffect(&clear, range)?;
                        }
                    }
                    self.shadow(layout, shadow, label.color, rect)?;
                    let last = ranges[ranges.len() - 1];
                    layout.SetDrawingEffect(
                        None,
                        DWRITE_TEXT_RANGE {
                            startPosition: 0,
                            length: last.startPosition + last.length,
                        },
                    )?;
                    apply()?;
                }
            }
        }
        Ok(())
    }

    fn shadow(
        &self,
        layout: &IDWriteTextLayout,
        shadow: &Shadow,
        base: u32,
        [x, y, width, height]: [f32; 4],
    ) -> Result<()> {
        unsafe {
            let surface = self.target.CreateCompatibleRenderTarget(
                Some(&D2D_SIZE_F { width, height }),
                None,
                None,
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let brush = surface.CreateSolidColorBrush(&color(base), None)?;
            surface.BeginDraw();
            surface.Clear(None);
            surface.DrawTextLayout(
                Vector2::default(),
                layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            surface.EndDraw(None, None)?;
            let effect = self.dc.CreateEffect(&CLSID_D2D1Shadow)?;
            effect.SetInput(0, &surface.GetBitmap()?, true);
            effect.SetValue(
                D2D1_SHADOW_PROP_BLUR_STANDARD_DEVIATION.0 as u32,
                D2D1_PROPERTY_TYPE_FLOAT,
                &shadow.blur.to_ne_bytes(),
            )?;
            let rgba = color(shadow.color);
            let channels = [rgba.r, rgba.g, rgba.b, rgba.a].map(f32::to_ne_bytes);
            effect.SetValue(
                D2D1_SHADOW_PROP_COLOR.0 as u32,
                D2D1_PROPERTY_TYPE_VECTOR4,
                channels.as_flattened(),
            )?;
            effect.SetValue(
                D2D1_SHADOW_PROP_OPTIMIZATION.0 as u32,
                D2D1_PROPERTY_TYPE_ENUM,
                &D2D1_SHADOW_OPTIMIZATION_SPEED.0.to_ne_bytes(),
            )?;
            let at = Vector2 {
                x: x + shadow.x,
                y: y + shadow.y,
            };
            self.dc.DrawImage(
                &effect.GetOutput()?,
                Some(&at),
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
        }
        Ok(())
    }
}
