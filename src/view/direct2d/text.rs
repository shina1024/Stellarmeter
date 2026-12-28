mod effects;
use super::*;
use crate::meter::inline::{Inline, Slant};
use crate::meter::{Align, Label, TextEffect, Vertical};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{HSTRING, w},
};

fn apply_inline(
    factory: &IDWriteFactory,
    layout: &IDWriteTextLayout,
    inline: &Inline,
    text: &str,
) -> Result<Vec<DWRITE_TEXT_RANGE>> {
    let mut ranges = Vec::with_capacity(inline.spans.len());
    let mut start = 0;
    for span in &inline.spans {
        let part = text
            .get(span.range.clone())
            .context("invalid inline text range")?;
        let length = part.encode_utf16().count() as u32;
        let range = DWRITE_TEXT_RANGE {
            startPosition: start,
            length,
        };
        start += length;
        let style = &span.style;
        ranges.push(range);
        unsafe {
            if let Some(face) = &style.face {
                layout.SetFontFamilyName(&HSTRING::from(face), range)?;
            }
            if let Some(size) = style.size {
                layout.SetFontSize(size, range)?;
            }
            if let Some(weight) = style.weight {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT(i32::from(weight)), range)?;
            }
            if let Some(slant) = style.slant {
                layout.SetFontStyle(
                    match slant {
                        Slant::Italic => DWRITE_FONT_STYLE_ITALIC,
                        Slant::Oblique => DWRITE_FONT_STYLE_OBLIQUE,
                    },
                    range,
                )?;
            }
            if let Some(stretch) = style.stretch {
                layout.SetFontStretch(DWRITE_FONT_STRETCH(i32::from(stretch)), range)?;
            }
            if style.underline {
                layout.SetUnderline(true, range)?;
            }
            if style.strike {
                layout.SetStrikethrough(true, range)?;
            }
            if style.spacing.iter().any(Option::is_some) {
                let spaced = layout.cast::<IDWriteTextLayout1>()?;
                let (mut leading, mut trailing, mut advance) = (0., 0., 0.);
                spaced.GetCharacterSpacing(
                    range.startPosition,
                    &mut leading,
                    &mut trailing,
                    &mut advance,
                    None,
                )?;
                let [left, right, min] = style.spacing;
                spaced.SetCharacterSpacing(
                    left.unwrap_or(leading * 4. / 3.),
                    right.unwrap_or(trailing * 4. / 3.),
                    min.unwrap_or(advance * 4. / 3.),
                    range,
                )?;
            }
            if !style.features.is_empty() {
                let typography = factory.CreateTypography()?;
                for (tag, parameter) in &style.features {
                    let bytes = tag
                        .as_bytes()
                        .try_into()
                        .context("invalid OpenType feature tag")?;
                    typography.AddFontFeature(DWRITE_FONT_FEATURE {
                        nameTag: DWRITE_FONT_FEATURE_TAG(u32::from_le_bytes(bytes)),
                        parameter: *parameter,
                    })?;
                }
                layout.SetTypography(&typography, range)?;
            }
        }
    }
    Ok(ranges)
}

struct Formatted {
    layout: IDWriteTextLayout,
    ranges: Vec<DWRITE_TEXT_RANGE>,
    gap: f32,
    extra: f32,
}

fn format(
    factory: &IDWriteFactory,
    label: &Label,
    text: &str,
    width: f32,
    height: f32,
    emulate_gdi: bool,
) -> Result<Formatted> {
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
        let format =
            factory.CreateTextFormat(&family, None, weight, style, stretch, label.size, w!(""))?;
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
            let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;
        }
        let layout_height = height.max(0.) + if label.wrap { 2. } else { 0. };
        let layout = factory.CreateTextLayout(&utf16, &format, width.max(0.), layout_height)?;
        if emulate_gdi {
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
        let ranges = apply_inline(factory, &layout, &label.inline, text)?;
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
        Ok(Formatted {
            layout,
            ranges,
            gap,
            extra,
        })
    }
}

pub(in crate::view) fn measure(label: &Label, text: &str, accurate: bool) -> Result<(f32, f32)> {
    let multiline = text.contains('\n');
    let text = if text.ends_with('\n') && text.encode_utf16().count() > 2 {
        text.strip_suffix('\n').unwrap_or(text)
    } else {
        text
    };
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let formatted = format(&factory, label, text, 10000., 10000., !accurate)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        formatted.layout.GetMetrics(&mut metrics)?;
    }
    if metrics.width <= 0. {
        return Ok((0., 0.));
    }
    let gap = if multiline { 0. } else { formatted.gap };
    if accurate {
        Ok((metrics.width.ceil(), (metrics.height.ceil() - gap).trunc()))
    } else {
        Ok((
            metrics.width,
            metrics.height + formatted.extra + formatted.gap - gap,
        ))
    }
}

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
        let Formatted {
            layout,
            ranges,
            gap,
            extra,
        } = format(self.text, label, text, width, height, !accurate && aa)?;
        unsafe {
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
            let mut matrix = Matrix3x2::identity();
            self.target.GetTransform(&mut matrix);
            let axis_aligned = (matrix.m11 == matrix.m22 && matrix.m12 == -matrix.m21)
                && ((matrix.m11.abs() == 1. && matrix.m12 == 0.)
                    || (matrix.m11 == 0. && matrix.m12.abs() == 1.));
            let draw = |dx: f32, dy: f32, rgba: u32| -> Result<()> {
                let brush = self.target.CreateSolidColorBrush(&color(rgba), None)?;
                if label.wrap {
                    let bounds = D2D_RECT_F {
                        left: left + dx,
                        top: top + dy,
                        right: left + width + dx,
                        bottom: top + height + dy,
                    };
                    if axis_aligned {
                        self.target
                            .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
                    } else {
                        self.dc.PushLayer(
                            &D2D1_LAYER_PARAMETERS1 {
                                contentBounds: bounds,
                                maskAntialiasMode: D2D1_ANTIALIAS_MODE_ALIASED,
                                maskTransform: Matrix3x2::identity(),
                                opacity: 1.,
                                ..Default::default()
                            },
                            None,
                        );
                    }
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
                    if axis_aligned {
                        self.target.PopAxisAlignedClip();
                    } else {
                        self.target.PopLayer();
                    }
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
            self.effects(&layout, label, &ranges, [x, y, width, height])?;
            draw(0., 0., label.color)
        }
    }
}
