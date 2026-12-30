use super::{color, numeric::NumericFormat};
use crate::{
    ini::Options,
    measure::{
        Readings,
        string::{read_float, read_int},
    },
};
use anyhow::{Result, ensure};

#[derive(Clone, Copy)]
pub enum Vertical {
    Top,
    Center,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEffect {
    None,
    Shadow(u32),
    Border(u32),
}

pub struct Label {
    template: String,
    prefix: String,
    postfix: String,
    trailing_spaces: bool,
    bindings: Vec<String>,
    numeric: NumericFormat,
    case: String,
    pub italic: bool,
    pub wrap: bool,
    pub auto_clip: bool,
    pub editable: bool,
    pub align: Align,
    pub angle: f32,
    pub justify: bool,
    pub vertical: Vertical,
    pub auto_width: bool,
    pub auto_height: bool,
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
    pub face: String,
    pub size: f32,
    pub weight: u16,
    pub bold: bool,
    pub explicit_weight: bool,
    pub color: u32,
    pub effect: TextEffect,
    pub inline: super::inline::Inline,
}

impl Label {
    pub(crate) fn measured_size(
        &self,
        text: &str,
        placeholder: bool,
        content_width: f32,
        accurate: bool,
        measure: &super::TextMeasure<'_>,
    ) -> Result<(f32, f32)> {
        let inset = 2. * self.inset(accurate);
        let width = if self.auto_width {
            self.max_width
        } else {
            Some(content_width)
        };
        let wrap = width
            .filter(|_| self.wrap && self.auto_clip)
            .map(|w| (w - inset).max(1.));
        let padded;
        let text = if self.editable && !placeholder && (text.is_empty() || text.ends_with('\n')) {
            padded = format!("{text}.");
            &padded
        } else {
            text
        };
        let (w, h) = measure(self, text, wrap, accurate)?;
        let extent = |value: f32, limit: Option<f32>| {
            let rounded = if accurate {
                value.ceil()
            } else {
                value.floor()
            };
            rounded.max(1.).min(limit.unwrap_or(f32::MAX))
        };
        Ok((
            extent(w + inset, self.max_width),
            extent(h, self.max_height),
        ))
    }

    #[cfg(test)]
    pub fn text(&self, values: &Readings) -> Result<String> {
        self.text_with_template(None, values)
    }

    pub fn text_with_template(&self, template: Option<&str>, values: &Readings) -> Result<String> {
        let mut text = template.unwrap_or(&self.template).to_owned();
        for (i, key) in self.bindings.iter().enumerate().rev() {
            text = text.replace(&format!("%{}", i + 1), &self.numeric.format(&values[key])?);
        }
        text.insert_str(0, &self.prefix);
        text.push_str(&self.postfix);
        text.retain(|c| c != '\r');
        if !self.trailing_spaces && text.ends_with([' ', '\t']) {
            text.truncate(text.trim_end_matches([' ', '\t']).len());
        }
        Ok(match self.case.as_str() {
            "upper" => text.to_uppercase(),
            "lower" => text.to_lowercase(),
            "proper" => text
                .split_inclusive(char::is_whitespace)
                .map(|word| {
                    let mut chars = word.chars();
                    let first = chars
                        .next()
                        .map(|c| c.to_uppercase().to_string())
                        .unwrap_or_default();
                    first + &chars.as_str().to_lowercase()
                })
                .collect(),
            _ => text,
        })
    }

    pub fn inset(&self, accurate: bool) -> f32 {
        if accurate { 0. } else { self.size / 6. }
    }

    pub(crate) fn layout_text(&self, template: Option<&str>, values: &Readings) -> Result<String> {
        let mut text = self.text_with_template(template, values)?;
        if text.contains(['\u{00a0}', '\u{205f}']) {
            let mut marked = String::with_capacity(text.len());
            for ch in text.chars() {
                marked.push(ch);
                if matches!(ch, '\u{00a0}' | '\u{205f}') {
                    marked.push('\u{200b}');
                }
            }
            text = marked;
        }
        if self.trailing_spaces {
            text.push('\u{200b}');
        }
        Ok(text)
    }

    pub fn line_height(&self) -> f32 {
        (self.size * 1.17).round().max(1.)
    }

    pub(super) fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or_default();
        let bindings = super::bindings(opts, values)?;
        let mut size = opts.get("fontsize").map_or(10., |v| read_float(v, 10.)) as f32;
        if size < 0. {
            size = 10.;
        }
        ensure!((0. ..=12288.).contains(&size), "invalid font size");
        let (align, vertical) = alignment(get("stringalign"));
        let clip = opts.get("clipstring").map_or(0, |raw| read_int(raw, 0));
        let limit = |name: &str, fixed: &str| -> Option<f32> {
            if clip != 2 || opts.contains_key(fixed) {
                return None;
            }
            opts.get(name)
                .map(|raw| read_int(raw, -1))
                .filter(|&value| value != -1)
                .map(|value| value.max(0) as f32)
        };
        let style = get("stringstyle").to_ascii_lowercase();
        let bold = matches!(style.as_str(), "bold" | "bolditalic");
        let italic = matches!(style.as_str(), "italic" | "bolditalic");
        let default_weight = if bold { 700 } else { 400 };
        let (weight, explicit_weight) = match opts.get("fontweight") {
            Some(raw) => {
                let n = read_int(raw, -1);
                if (1..1000).contains(&n) {
                    (n as u16, true)
                } else {
                    (default_weight, false)
                }
            }
            None => (default_weight, false),
        };
        let effect_color = || color(opts, "fonteffectcolor", 0xff);
        let effect = match get("stringeffect").to_ascii_lowercase().as_str() {
            "shadow" => TextEffect::Shadow(effect_color()?),
            "border" => TextEffect::Border(effect_color()?),
            _ => TextEffect::None,
        };
        let template = match get("text") {
            "" if !bindings.is_empty() => "%1",
            text => text,
        };
        Ok(Self {
            template: template.into(),
            prefix: get("prefix").into(),
            postfix: get("postfix").into(),
            trailing_spaces: crate::section::enabled(opts, "trailingspaces"),
            bindings,
            numeric: NumericFormat::parse(opts)?,
            case: get("stringcase").to_ascii_lowercase(),
            italic,
            editable: get("meter").eq_ignore_ascii_case("textedit"),
            wrap: matches!(clip, 1 | 2),
            auto_clip: clip == 2,
            align,
            angle: opts.get("angle").map_or(0., |v| read_float(v, 0.)) as f32,
            justify: get("stringalign")
                .to_ascii_lowercase()
                .starts_with("justify"),
            vertical,
            auto_width: !opts.get("w").is_some_and(|value| !value.is_empty()),
            auto_height: !opts.get("h").is_some_and(|value| !value.is_empty()),
            max_width: limit("clipstringw", "w"),
            max_height: limit("clipstringh", "h"),
            face: opts
                .get("fontface")
                .cloned()
                .unwrap_or_else(|| "Arial".into()),
            size: size * (4. / 3.),
            weight,
            bold,
            explicit_weight,
            color: color(opts, "fontcolor", 0xff)?,
            effect,
            inline: super::inline::Inline::parse(opts, values)?,
        })
    }
}

pub(crate) fn alignment(value: &str) -> (Align, Vertical) {
    let value = value.to_ascii_lowercase();
    let (align, rest) = if let Some(rest) = value.strip_prefix("center") {
        (Align::Center, rest)
    } else if let Some(rest) = value.strip_prefix("right") {
        (Align::Right, rest)
    } else {
        (
            Align::Left,
            value
                .strip_prefix("left")
                .or_else(|| value.strip_prefix("justify"))
                .unwrap_or_default(),
        )
    };
    let vertical = match rest.trim() {
        "center" => Vertical::Center,
        "bottom" => Vertical::Bottom,
        _ => Vertical::Top,
    };
    (align, vertical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;

    #[test]
    fn text_uses_bound_value_between_literal_affixes_before_changing_case() -> Result<()> {
        let values = Readings::from([(
            "reading".into(),
            Reading {
                text: Some("Ready".into()),
                ..Default::default()
            },
        )]);
        let opts = Options::from([
            ("measurename".into(), "Reading".into()),
            ("text".into(), String::new()),
            ("prefix".into(), "%1 status: ".into()),
            ("postfix".into(), "!\r\nOK".into()),
            ("stringcase".into(), "Upper".into()),
        ]);
        assert_eq!(
            Label::parse(&opts, &values)?.text(&values)?,
            "%1 STATUS: READY!\nOK"
        );
        Ok(())
    }

    #[test]
    fn explicit_weight_preserves_italic_and_border_color() -> Result<()> {
        let values = Readings::new();
        let mut opts = Options::from([
            ("stringstyle".into(), "BoldItalic".into()),
            ("stringeffect".into(), "Border".into()),
            ("fonteffectcolor".into(), "12345678".into()),
            ("text".into(), "  12  ".into()),
        ]);
        let label = Label::parse(&opts, &values)?;
        assert_eq!(label.weight, 700);
        assert_eq!(label.color, 0xff);
        assert_eq!(label.text(&values)?, "  12");
        opts.insert("fontweight".into(), "(300+50)".into());
        opts.insert("trailingspaces".into(), "1".into());
        let label = Label::parse(&opts, &values)?;
        assert!(label.italic);
        assert_eq!(label.weight, 350);
        assert_eq!(label.effect, TextEffect::Border(0x12345678));
        assert_eq!(label.text(&values)?, "  12  ");
        assert_eq!(label.layout_text(None, &values)?, "  12  \u{200b}");
        assert_eq!(
            label.layout_text(Some("a\u{a0}b\u{205f}"), &values)?,
            "a\u{a0}\u{200b}b\u{205f}\u{200b}\u{200b}"
        );
        Ok(())
    }

    #[test]
    fn rainmeter_string_options_use_defaults_and_prefix_reads() -> Result<()> {
        let values = Readings::new();
        let parse = |pairs: &[(&str, &str)]| -> Result<Label> {
            let opts = pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect();
            Label::parse(&opts, &values)
        };

        assert_eq!(parse(&[("fontsize", "abc")])?.size, 0.);
        assert_eq!(parse(&[("fontsize", "-1")])?.size, 10. * (4. / 3.));
        assert_eq!(parse(&[("fontsize", "0")])?.size, 0.);
        let label = parse(&[("w", ""), ("h", "")])?;
        assert!(label.auto_width && label.auto_height);

        assert_eq!(parse(&[("angle", "2abc")])?.angle, 2.);
        assert_eq!(parse(&[("angle", "-1")])?.angle, -1.);

        let label = parse(&[("stringstyle", "BOLDX")])?;
        assert!(!label.bold);
        assert!(!label.italic);
        assert_eq!(label.weight, 400);
        assert!(!label.explicit_weight);

        let label = parse(&[("stringstyle", "BoldItalic")])?;
        assert!(label.bold);
        assert!(label.italic);
        assert_eq!(label.weight, 700);

        for weight in ["abc", "0", "1000"] {
            let label = parse(&[("stringstyle", "Bold"), ("fontweight", weight)])?;
            assert_eq!(label.weight, 700, "{weight}");
            assert!(!label.explicit_weight, "{weight}");
        }
        let label = parse(&[("fontweight", "(300+50)")])?;
        assert_eq!(label.weight, 350);
        assert!(label.explicit_weight);

        let label = parse(&[
            ("clipstring", "2abc"),
            ("clipstringw", "abc"),
            ("clipstringh", "-1"),
        ])?;
        assert!(label.wrap);
        assert!(label.auto_clip);
        assert_eq!(label.max_width, Some(0.));
        assert_eq!(label.max_height, None);

        let label = parse(&[("clipstring", "2"), ("clipstringw", "-2")])?;
        assert_eq!(label.max_width, Some(0.));

        let label = parse(&[("clipstring", "1"), ("clipstringw", "12")])?;
        assert!(label.wrap);
        assert!(!label.auto_clip);
        assert_eq!(label.max_width, None);
        Ok(())
    }
}
