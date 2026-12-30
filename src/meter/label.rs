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
    clip_wrap: bool,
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
            "upper" => super::upper_case(&text),
            "lower" => super::lower_case(&text),
            "proper" => super::proper_case(&text),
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

    #[cfg(test)]
    pub(super) fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        Self::parse_named(opts, values, "Meter")
    }

    pub(super) fn parse_named(opts: &Options, values: &Readings, source: &str) -> Result<Self> {
        Self::parse_inherit_with(opts, values, None, source, true)
    }

    #[cfg(test)]
    pub(super) fn parse_inherit(
        opts: &Options,
        values: &Readings,
        old: Option<&Self>,
    ) -> Result<Self> {
        Self::parse_inherit_with(opts, values, old, "Meter", true)
    }

    pub(super) fn parse_inherit_named(
        opts: &Options,
        values: &Readings,
        old: Option<&Self>,
        source: &str,
    ) -> Result<Self> {
        Self::parse_inherit_with(opts, values, old, source, true)
    }

    pub(super) fn parse_inherit_silent(
        opts: &Options,
        values: &Readings,
        old: Option<&Self>,
    ) -> Result<Self> {
        Self::parse_inherit_with(opts, values, old, "", false)
    }

    fn parse_inherit_with(
        opts: &Options,
        values: &Readings,
        old: Option<&Self>,
        source: &str,
        validate: bool,
    ) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or_default();
        let bindings = super::bindings(opts, values)?;
        let mut size = opts.get("fontsize").map_or(10., |v| read_float(v, 10.)) as f32;
        if size < 0. {
            size = 10.;
        }
        ensure!((0. ..=12288.).contains(&size), "invalid font size");
        let raw_align = opts.get("stringalign").map_or("LEFT", String::as_str);
        let (current_align, vertical, justify, align_matched) = parse_alignment(raw_align);
        let (align, justify) = if align_matched {
            (current_align, justify)
        } else if let Some(old) = old {
            (old.align, old.justify)
        } else {
            (Align::Left, false)
        };
        let clip = opts.get("clipstring").map_or(0, |raw| read_int(raw, 0));
        if validate && !(0..=2).contains(&clip) {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!("ClipString={clip} is not valid"),
            );
        }
        let limit = |name: &str, fixed: &str| -> Option<f32> {
            if opts.get(fixed).is_some_and(|value| !value.is_empty()) {
                return None;
            }
            opts.get(name)
                .map(|raw| read_int(raw, -1))
                .filter(|&value| value != -1)
                .map(|value| value.max(0) as f32)
        };
        let (clip_wrap, auto_clip, max_width, max_height) = match clip {
            0 => (false, false, None, None),
            1 => (true, false, None, None),
            2 => (
                true,
                true,
                limit("clipstringw", "w"),
                limit("clipstringh", "h"),
            ),
            _ => old.map_or((false, false, None, None), |old| {
                (old.clip_wrap, old.auto_clip, old.max_width, old.max_height)
            }),
        };
        let style_raw = get("stringstyle");
        let style = style_raw.to_ascii_lowercase();
        let (bold, italic) = match style.as_str() {
            "" | "normal" => (false, false),
            "bold" => (true, false),
            "italic" => (false, true),
            "bolditalic" => (true, true),
            _ => {
                if validate {
                    crate::measure::invalid_enum(source, "StringStyle", style_raw);
                }
                (false, false)
            }
        };
        let default_weight = if bold { 700 } else { 400 };
        let (mut weight, mut explicit_weight) = match opts.get("fontweight") {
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
        if !explicit_weight
            && let Some(old) = old
            && old.explicit_weight
        {
            weight = old.weight;
            explicit_weight = true;
        }
        let effect_color = || color(opts, "fonteffectcolor", 0xff);
        let effect_raw = get("stringeffect");
        let effect = match effect_raw.to_ascii_lowercase().as_str() {
            "" | "none" => TextEffect::None,
            "shadow" => TextEffect::Shadow(effect_color()?),
            "border" => TextEffect::Border(effect_color()?),
            _ => {
                if validate {
                    crate::measure::invalid_enum(source, "StringEffect", effect_raw);
                }
                TextEffect::None
            }
        };
        let case_raw = get("stringcase");
        let case = match case_raw.to_ascii_lowercase().as_str() {
            "" | "none" => "none".to_owned(),
            "upper" => "upper".to_owned(),
            "lower" => "lower".to_owned(),
            "proper" => "proper".to_owned(),
            _ => {
                if validate {
                    crate::measure::invalid_enum(source, "StringCase", case_raw);
                }
                "none".to_owned()
            }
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
            case,
            italic,
            editable: get("meter").eq_ignore_ascii_case("textedit"),
            wrap: clip_wrap,
            auto_clip,
            align,
            angle: opts.get("angle").map_or(0., |v| read_float(v, 0.)) as f32,
            justify,
            vertical,
            auto_width: !opts.get("w").is_some_and(|value| !value.is_empty()),
            auto_height: !opts.get("h").is_some_and(|value| !value.is_empty()),
            max_width,
            max_height,
            face: opts
                .get("fontface")
                .filter(|value| !value.is_empty())
                .cloned()
                .unwrap_or_else(|| "Arial".into()),
            size: size * (4. / 3.),
            weight,
            bold,
            explicit_weight,
            color: color(opts, "fontcolor", 0xff)?,
            effect,
            inline: super::inline::Inline::parse(opts, values)?,
            clip_wrap,
        })
    }
}

fn parse_alignment(value: &str) -> (Align, Vertical, bool, bool) {
    let value = value.to_ascii_lowercase();
    let (align, justify, rest, matched) = if let Some(rest) = value.strip_prefix("center") {
        (Align::Center, false, rest, true)
    } else if let Some(rest) = value.strip_prefix("right") {
        (Align::Right, false, rest, true)
    } else if let Some(rest) = value.strip_prefix("left") {
        (Align::Left, false, rest, true)
    } else if let Some(rest) = value.strip_prefix("justify") {
        (Align::Left, true, rest, true)
    } else {
        (Align::Left, false, "", false)
    };
    let vertical = if matched {
        match rest.trim() {
            "center" => Vertical::Center,
            "bottom" => Vertical::Bottom,
            _ => Vertical::Top,
        }
    } else {
        Vertical::Top
    };
    (align, vertical, justify, matched)
}

pub(crate) fn alignment(value: &str) -> (Align, Vertical) {
    let (align, vertical, _, _) = parse_alignment(value);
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
    fn proper_case_uses_windows_title_case_mapping() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("text".into(), "hELLO-wORLD o'neill".into()),
            ("stringcase".into(), "Proper".into()),
        ]);
        assert_eq!(
            Label::parse(&opts, &values)?.text(&values)?,
            "Hello-World O'neill"
        );
        Ok(())
    }

    #[test]
    fn string_case_uses_windows_mapping_for_upper_and_lower() -> Result<()> {
        let values = Readings::new();
        for (case, text, expected) in [
            ("Upper", "straße", "STRAßE"),
            ("Lower", "İSTANBUL", "İstanbul"),
        ] {
            let opts = Options::from([
                ("text".into(), text.into()),
                ("stringcase".into(), case.into()),
            ]);
            assert_eq!(Label::parse(&opts, &values)?.text(&values)?, expected);
        }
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

    #[test]
    fn empty_font_face_and_clip_string_limits_follow_defined_dimensions() -> Result<()> {
        let values = Readings::new();
        let parse = |pairs: &[(&str, &str)]| -> Result<Label> {
            let opts = pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect();
            Label::parse(&opts, &values)
        };
        assert_eq!(parse(&[("fontface", "")])?.face, "Arial");
        assert_eq!(parse(&[("fontface", "Segoe UI")])?.face, "Segoe UI");
        let label = parse(&[("clipstring", "2"), ("w", ""), ("clipstringw", "12")])?;
        assert_eq!(label.max_width, Some(12.));
        let label = parse(&[("clipstring", "2"), ("w", "40"), ("clipstringw", "12")])?;
        assert_eq!(label.max_width, None);
        Ok(())
    }

    #[test]
    fn dynamic_string_options_keep_previous_valid_state() -> Result<()> {
        let values = Readings::new();
        let old = Label::parse(
            &Options::from([
                ("fontweight".into(), "350".into()),
                ("stringalign".into(), "RightCenter".into()),
                ("clipstring".into(), "2".into()),
                ("clipstringw".into(), "120".into()),
                ("clipstringh".into(), "40".into()),
            ]),
            &values,
        )?;
        let next = Label::parse_inherit(
            &Options::from([
                ("fontweight".into(), "invalid".into()),
                ("stringalign".into(), "Bogus".into()),
                ("clipstring".into(), "3".into()),
            ]),
            &values,
            Some(&old),
        )?;
        assert_eq!(next.weight, 350);
        assert!(next.explicit_weight);
        assert_eq!(next.align, Align::Right);
        assert!(matches!(next.vertical, Vertical::Top));
        assert!(!next.justify);
        assert!(next.wrap);
        assert!(next.auto_clip);
        assert_eq!(next.max_width, Some(120.));
        assert_eq!(next.max_height, Some(40.));

        let next = Label::parse_inherit(
            &Options::from([("stringalign".into(), "CenterBottom".into())]),
            &values,
            Some(&old),
        )?;
        assert_eq!(next.weight, 350);
        assert_eq!(next.align, Align::Center);
        assert!(matches!(next.vertical, Vertical::Bottom));
        assert!(!next.wrap);
        assert!(!next.auto_clip);
        Ok(())
    }

    #[test]
    fn invalid_string_enums_fall_back_and_log() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("text".into(), "hi".into()),
            ("stringstyle".into(), "Bogus".into()),
            ("stringcase".into(), "Bogus".into()),
            ("stringeffect".into(), "Bogus".into()),
            ("clipstring".into(), "3".into()),
        ]);
        let label = Label::parse_named(&opts, &values, "label-enum-fallback-test")?;
        assert!(!label.bold);
        assert!(!label.italic);
        assert!(matches!(label.effect, TextEffect::None));
        assert_eq!(label.text(&values)?, "hi");
        assert!(!label.wrap);
        assert!(!label.auto_clip);

        let entries = crate::debug::test_log_entries();
        for message in [
            "StringStyle=Bogus is not valid",
            "StringCase=Bogus is not valid",
            "StringEffect=Bogus is not valid",
            "ClipString=3 is not valid",
        ] {
            assert!(entries.iter().any(|(source, logged)| {
                source == "label-enum-fallback-test" && logged == message
            }));
        }
        Ok(())
    }
}
