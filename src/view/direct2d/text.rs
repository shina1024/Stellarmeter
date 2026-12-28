use super::*;
use crate::meter::{Align, Label, TextEffect, Vertical};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{HSTRING, w},
};

impl Canvas<'_> {
    pub(super) fn label(
        &self,
        label: &Label,
        text: &str,
        [x, y, width, height]: [f32; 4],
        aa: bool,
        accurate: bool,
    ) -> Result<()> {
        if text.is_empty() {
            return Ok(());
        }
        let family = HSTRING::from(&label.face);
        let weight = DWRITE_FONT_WEIGHT(i32::from(label.weight));
        let style = if label.italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let stretch = DWRITE_FONT_STRETCH_NORMAL;
        let utf16: Vec<_> = text.encode_utf16().collect();
        unsafe {
            let format = self.text.CreateTextFormat(
                &family,
                None,
                weight,
                style,
                stretch,
                label.size,
                w!(""),
            )?;
            let fonts = format.GetFontCollection()?;
            let mut index = 0;
            let mut found = Default::default();
            fonts.FindFamilyName(&family, &mut index, &mut found)?;
            anyhow::ensure!(
                found.as_bool(),
                "font unavailable to DirectWrite: {}",
                label.face
            );
            let font = fonts
                .GetFontFamily(index)?
                .GetFirstMatchingFont(weight, stretch, style)?;
            let mut metrics = DWRITE_FONT_METRICS::default();
            font.GetMetrics(&mut metrics);
            let unit = label.size / f32::from(metrics.designUnitsPerEm);
            let gap = f32::from(metrics.lineGap) * unit;
            let extra = label.size / 8. - gap;
            format.SetTextAlignment(match label.align {
                Align::Left if label.justify => DWRITE_TEXT_ALIGNMENT_JUSTIFIED,
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            })?;
            format.SetParagraphAlignment(match label.vertical {
                Vertical::Top => DWRITE_PARAGRAPH_ALIGNMENT_NEAR,
                Vertical::Center => DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
                Vertical::Bottom => DWRITE_PARAGRAPH_ALIGNMENT_FAR,
            })?;
            format.SetWordWrapping(if label.wrap || label.justify {
                DWRITE_WORD_WRAPPING_WRAP
            } else {
                DWRITE_WORD_WRAPPING_NO_WRAP
            })?;
            if label.wrap {
                let ellipsis = self.text.CreateEllipsisTrimmingSign(&format)?;
                format.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &ellipsis,
                )?;
            }
            let layout_height = height.max(0.) + if label.wrap { 2. } else { 0. };
            let layout =
                self.text
                    .CreateTextLayout(&utf16, &format, width.max(0.), layout_height)?;
            if !accurate && aa {
                let offset = label.size / 6. / 24.;
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                    offset,
                    offset,
                    0.,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: utf16.len() as u32,
                    },
                )?;
            }
            if label.wrap {
                let mut lines = [DWRITE_LINE_METRICS::default(); 2];
                let mut count = 0;
                if layout.GetLineMetrics(Some(&mut lines), &mut count).is_ok()
                    && count == 2
                    && lines[0].isTrimmed.as_bool()
                    && lines[1].isTrimmed.as_bool()
                    && lines[1].height == 0.
                {
                    layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                }
            }
            self.target.SetTextAntialiasMode(if aa {
                D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE
            } else {
                D2D1_TEXT_ANTIALIAS_MODE_ALIASED
            });
            let (left, top) = (x, y);
            let x = x + match label.align {
                Align::Left => label.inset(accurate),
                Align::Right => -label.inset(accurate),
                Align::Center => 0.,
            };
            let y = y
                - gap
                - match label.vertical {
                    Vertical::Top => 0.,
                    Vertical::Center => extra * 0.5,
                    Vertical::Bottom => extra,
                };
            let draw = |dx: f32, dy: f32, rgba: u32| -> Result<()> {
                let brush = self.target.CreateSolidColorBrush(&color(rgba), None)?;
                if label.wrap {
                    self.target.PushAxisAlignedClip(
                        &D2D_RECT_F {
                            left: left + dx,
                            top: top + dy,
                            right: left + width + dx,
                            bottom: top + height + dy,
                        },
                        D2D1_ANTIALIAS_MODE_ALIASED,
                    );
                }
                self.target.DrawTextLayout(
                    Vector2 {
                        x: x + dx,
                        y: y + dy,
                    },
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                );
                if label.wrap {
                    self.target.PopAxisAlignedClip();
                }
                Ok(())
            };
            match label.effect {
                TextEffect::None => {}
                TextEffect::Shadow(c) => draw(1., 1., c)?,
                TextEffect::Border(c) => {
                    for (dx, dy) in [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)] {
                        draw(dx, dy, c)?;
                    }
                }
            }
            draw(0., 0., label.color)
        }
    }
}
