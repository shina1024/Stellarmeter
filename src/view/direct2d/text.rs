mod edit;
pub(in crate::view) use edit::EditLayout;
mod effects;
use super::*;
use crate::meter::inline::{Inline, Slant};
use crate::meter::{Align, Label, TextEffect, Vertical};
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{HSTRING, w},
};

fn system_face(factory: &IDWriteFactory, name: &str) -> Result<IDWriteFont> {
    use windows::Win32::Graphics::Gdi::{
        ANTIALIASED_QUALITY, DEFAULT_CHARSET, LOGFONTW, VARIABLE_PITCH,
    };
    let mut font = LOGFONTW {
        lfHeight: -12,
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: ANTIALIASED_QUALITY,
        lfPitchAndFamily: VARIABLE_PITCH.0,
        ..Default::default()
    };
    for (dst, unit) in font.lfFaceName[..31].iter_mut().zip(name.encode_utf16()) {
        *dst = unit;
    }
    Ok(unsafe { factory.GetGdiInterop()?.CreateFontFromLOGFONT(&font)? })
}

fn family_index(fonts: &IDWriteFontCollection, family: &HSTRING) -> Result<Option<u32>> {
    let mut index = 0;
    let mut found = Default::default();
    unsafe { fonts.FindFamilyName(family, &mut index, &mut found)? };
    Ok(found.as_bool().then_some(index))
}

fn apply_inline(
    factory: &IDWriteFactory,
    system: &IDWriteFontCollection,
    local: Option<&IDWriteFontCollection>,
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
                let family = HSTRING::from(face);
                if let Some(local) = local {
                    let collection = if family_index(local, &family)?.is_some() {
                        local
                    } else {
                        system
                    };
                    layout.SetFontCollection(collection, range)?;
                }
                layout.SetFontFamilyName(&family, range)?;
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
                    left.unwrap_or(leading * (4. / 3.)),
                    right.unwrap_or(trailing * (4. / 3.)),
                    min.unwrap_or(advance * (4. / 3.)),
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

fn vertical_offset(label: &Label, gap: f32, extra: f32) -> f32 {
    -gap - match label.vertical {
        Vertical::Top => 0.,
        Vertical::Center => extra * 0.5,
        Vertical::Bottom => extra,
    }
}

struct ResolvedFont {
    format: IDWriteTextFormat,
    font: Option<IDWriteFont>,
    system: IDWriteFontCollection,
    local: Option<IDWriteFontCollection>,
}

fn resolve_font(factory: &IDWriteFactory, label: &Label) -> Result<ResolvedFont> {
    let mut family = HSTRING::from(&label.face);
    let mut weight = if label.bold {
        DWRITE_FONT_WEIGHT_BOLD
    } else {
        DWRITE_FONT_WEIGHT_NORMAL
    };
    let mut style = if label.italic {
        DWRITE_FONT_STYLE_ITALIC
    } else {
        DWRITE_FONT_STYLE_NORMAL
    };
    let mut stretch = DWRITE_FONT_STRETCH_NORMAL;
    unsafe {
        let mut system = None;
        factory.GetSystemFontCollection(&mut system, false)?;
        let system = system.context("missing system font collection")?;
        let local = crate::fonts::direct_write::collection();
        let (fonts, face) = if let Ok(face) = system_face(factory, &label.face) {
            (&system, Some(face))
        } else if let Some(local) = &local
            && family_index(&system, &family)?.is_none()
        {
            (local, crate::fonts::direct_write::win32_face(&label.face))
        } else {
            (&system, None)
        };
        if let Some(face) = face {
            let names = face.GetFontFamily()?.GetFamilyNames()?;
            let len = names.GetStringLength(0)? as usize;
            let mut name = vec![0; len + 1];
            names.GetString(0, &mut name)?;
            family = HSTRING::from_wide(&name[..len]);
            weight = match (label.bold, face.GetWeight()) {
                (true, DWRITE_FONT_WEIGHT_NORMAL) => DWRITE_FONT_WEIGHT_BOLD,
                (true, w) if w.0 < 800 => DWRITE_FONT_WEIGHT(w.0 + 100),
                (_, base) => base,
            };
            if face.GetStyle() != DWRITE_FONT_STYLE_NORMAL {
                style = face.GetStyle();
            }
            stretch = face.GetStretch();
        }
        let format =
            factory.CreateTextFormat(&family, fonts, weight, style, stretch, label.size, w!(""))?;
        let font = if let Some(index) = family_index(fonts, &family)? {
            Some(
                fonts
                    .GetFontFamily(index)?
                    .GetFirstMatchingFont(weight, stretch, style)?,
            )
        } else {
            None
        };
        Ok(ResolvedFont {
            format,
            font,
            system,
            local,
        })
    }
}

pub(crate) fn password_glyph(label: &Label) -> char {
    let font = unsafe { DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) }
        .ok()
        .and_then(|factory| resolve_font(&factory, label).ok()?.font);
    if let Some(font) = font {
        for glyph in ['●', '•'] {
            if unsafe { font.HasCharacter(glyph as u32) }.is_ok_and(|found| found.as_bool()) {
                return glyph;
            }
        }
    }
    '*'
}

fn format(
    factory: &IDWriteFactory,
    label: &Label,
    text: &str,
    width: f32,
    height: f32,
    emulate_gdi: bool,
) -> Result<Formatted> {
    let utf16: Vec<_> = text.encode_utf16().collect();
    let ResolvedFont {
        format,
        font,
        system,
        local,
    } = resolve_font(factory, label)?;
    unsafe {
        let (gap, extra) = if let Some(font) = font {
            let mut metrics = DWRITE_FONT_METRICS::default();
            font.GetMetrics(&mut metrics);
            let unit = label.size / f32::from(metrics.designUnitsPerEm);
            let gap = f32::from(metrics.lineGap) * unit;
            (gap, label.size / 8. - gap)
        } else {
            (0., 0.)
        };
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
        if label.wrap && !label.editable {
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
        let full_range = DWRITE_TEXT_RANGE {
            startPosition: 0,
            length: utf16.len() as u32,
        };
        if label.explicit_weight {
            layout.SetFontWeight(DWRITE_FONT_WEIGHT(i32::from(label.weight)), full_range)?;
        }
        if emulate_gdi {
            let offset = label.size / 6. / 24.;
            layout
                .cast::<IDWriteTextLayout1>()?
                .SetCharacterSpacing(offset, offset, 0., full_range)?;
        }
        let ranges = apply_inline(
            factory,
            &system,
            local.as_ref(),
            &layout,
            &label.inline,
            text,
        )?;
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

pub(in crate::view) fn measure(
    label: &Label,
    text: &str,
    wrap: Option<f32>,
    accurate: bool,
) -> Result<(f32, f32)> {
    let multiline = text.contains('\n');
    let text = if text.ends_with('\n') && text.encode_utf16().count() > 2 {
        text.strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(text)
    } else {
        text
    };
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let formatted = format(&factory, label, text, 10000., 10000., !accurate)?;
    let mut metrics = DWRITE_TEXT_METRICS::default();
    unsafe {
        formatted.layout.GetMetrics(&mut metrics)?;
        if metrics.width <= 0. {
            return Ok((0., 0.));
        }
        if let Some(width) = wrap {
            let inset = 2. * label.inset(accurate);
            let available = width + inset;
            let natural = if accurate {
                metrics.width.ceil()
            } else {
                metrics.width + inset
            };
            let limit = if label.auto_width {
                available.min(natural)
            } else {
                available
            };
            if limit > 0. {
                formatted.layout.SetMaxWidth(limit)?;
                formatted.layout.GetMetrics(&mut metrics)?;
                metrics.width = (limit - inset).max(0.);
            }
        }
    }
    let gap = if multiline { 0. } else { formatted.gap };
    if wrap.is_some() {
        metrics.height += 1.;
    }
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
        field: Option<&crate::meter::textedit::Field>,
    ) -> Result<()> {
        if text.is_empty() && field.is_none() {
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
            let y = y + vertical_offset(label, gap, extra);
            let edit = field.map(|field| edit::Overlay {
                field,
                layout: &layout,
                origin: [x, y],
                gap: if text.contains('\n') { 0. } else { gap },
            });
            if let Some(edit) = &edit {
                edit.selection(self)?;
            }
            let draw = |dx: f32, dy: f32, rgba: u32| -> Result<()> {
                let brush = self.target.CreateSolidColorBrush(&color(rgba), None)?;
                let bounds = (label.wrap && !label.editable).then_some(D2D_RECT_F {
                    left: left + dx,
                    top: top + dy,
                    right: left + width + dx,
                    bottom: top + height + dy,
                });
                self.clipped(bounds, || {
                    self.target.DrawTextLayout(
                        Vector2 {
                            x: x + dx,
                            y: y + dy,
                        },
                        &layout,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                });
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
            draw(0., 0., label.color)?;
            if let Some(edit) = &edit {
                edit.composition(self)?;
                edit.caret(self, label.size)?;
            }
            Ok(())
        }
    }
}
