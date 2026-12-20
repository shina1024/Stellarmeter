use super::{Slant, Style};
use crate::{formula::number, meter::fill::color_value};
use anyhow::{Context, Result, ensure};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Case {
    Upper,
    Lower,
    Proper,
    Sentence,
}

pub(super) enum Setting {
    Color(u32),
    Size(f32),
    Face(String),
    Weight(u16),
    Slant(Slant),
    Case(Case),
    Underline,
    Strike,
    Spacing([Option<f32>; 3]),
    Typography(String, u32),
}

impl Setting {
    pub fn parse(input: &str) -> Result<Option<Self>> {
        let mut fields = input.split('|').map(str::trim);
        let key = fields.next().unwrap_or_default().to_ascii_lowercase();
        let value = fields.next().unwrap_or_default();
        let result = match key.as_str() {
            "color" => Self::Color(color_value(value)?),
            "size" => {
                let size = number(value)? as f32;
                ensure!(size > 0. && size <= 12288., "invalid inline font size");
                Self::Size(size * 4. / 3.)
            }
            "face" => Self::Face(value.into()),
            "weight" => {
                let weight = number(value)?;
                ensure!((1.0..=999.0).contains(&weight), "invalid inline weight");
                Self::Weight(weight as u16)
            }
            "italic" => Self::Slant(Slant::Italic),
            "oblique" => Self::Slant(Slant::Oblique),
            "underline" => Self::Underline,
            "strikethrough" => Self::Strike,
            "case" => Self::Case(match value.to_ascii_lowercase().as_str() {
                "lower" => Case::Lower,
                "upper" => Case::Upper,
                "proper" => Case::Proper,
                "sentence" => Case::Sentence,
                _ => return Ok(None),
            }),
            "characterspacing" => {
                let mut spacing = [None; 3];
                for (slot, s) in spacing.iter_mut().zip(std::iter::once(value).chain(fields)) {
                    if !matches!(s, "" | "*") {
                        let n = number(s)? as f32;
                        ensure!(n.abs() <= 16384., "invalid inline character spacing");
                        *slot = Some(n * 4. / 3.);
                    }
                }
                ensure!(spacing[2].is_none_or(|n| n >= 0.), "negative advance width");
                Self::Spacing(spacing)
            }
            "typography" => {
                ensure!(
                    value.len() == 4 && value.is_ascii(),
                    "invalid OpenType feature tag"
                );
                let index = fields
                    .next()
                    .unwrap_or("1")
                    .parse()
                    .context("invalid feature index")?;
                Self::Typography(value.to_ascii_lowercase(), index)
            }
            _ => return Ok(None),
        };
        Ok(Some(result))
    }

    pub fn apply(&self, style: &mut Style, start: usize) {
        match self {
            Self::Color(c) => style.color = Some(*c),
            Self::Face(face) => style.face = Some(face.clone()),
            Self::Size(size) => style.size = Some(*size),
            Self::Weight(w) => style.weight = Some(*w),
            Self::Slant(slant) => style.slant = Some(*slant),
            Self::Case(case) => style.case = Some((*case, start)),
            Self::Underline => style.underline = true,
            Self::Strike => style.strike = true,
            Self::Spacing(values) => {
                for (slot, v) in style.spacing.iter_mut().zip(values) {
                    if v.is_some() {
                        *slot = *v;
                    }
                }
            }
            Self::Typography(tag, index) => {
                style.features.retain(|(key, _)| key != tag);
                style.features.push((tag.clone(), *index));
            }
        }
    }
}
