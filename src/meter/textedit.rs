mod navigation;
mod state;
pub use state::State;

use super::{Label, color};
use crate::{
    ini::Options,
    measure::{
        Readings,
        string::{read_float, read_int},
    },
    pattern::InputMask,
};
use anyhow::Result;
use std::cell::OnceCell;

fn system_selection_color() -> u32 {
    system_color(windows::Win32::Graphics::Gdi::COLOR_HIGHLIGHT, 128)
}

pub(crate) fn system_color(
    index: windows::Win32::Graphics::Gdi::SYS_COLOR_INDEX,
    alpha: u8,
) -> u32 {
    let color = unsafe { windows::Win32::Graphics::Gdi::GetSysColor(index) };
    u32::from_be_bytes([
        (color & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        ((color >> 16) & 0xff) as u8,
        alpha,
    ])
}

pub struct Field {
    pub state: State,
    pub focused_caret: Option<bool>,
    initial: String,
    placeholder: Option<(String, Label)>,
    pub multiline: bool,
    pub submit_on_enter: bool,
    pub read_only: bool,
    pub password: bool,
    password_glyph: char,
    pub caret_color: u32,
    pub selection_color: u32,
    pub border_color: u32,
    pub border: f32,
    pattern: String,
    mask: OnceCell<Option<InputMask>>,
    max_length: usize,
    case: Case,
    input_case: Case,
}

#[derive(Clone, Copy)]
enum Case {
    Literal,
    Upper,
    Lower,
    Proper,
}

impl Case {
    fn parse(value: &str) -> Self {
        Self::parse_checked(value).unwrap_or(Self::Literal)
    }

    fn parse_checked(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "" | "none" => Some(Self::Literal),
            "upper" => Some(Self::Upper),
            "lower" => Some(Self::Lower),
            "proper" => Some(Self::Proper),
            _ => None,
        }
    }
    fn apply(self, text: String) -> String {
        match self {
            Self::Upper => super::upper_case(&text),
            Self::Lower => super::lower_case(&text),
            Self::Proper => super::proper_case(&text),
            Self::Literal => text,
        }
    }
}

impl Field {
    #[cfg(test)]
    pub(super) fn parse(opts: &Options, values: &Readings, label: &mut Label) -> Result<Self> {
        Self::parse_named(opts, values, label, "Meter")
    }

    pub(super) fn parse_named(
        opts: &Options,
        values: &Readings,
        label: &mut Label,
        source: &str,
    ) -> Result<Self> {
        let get = |key: &str| opts.get(key).map(String::as_str).unwrap_or_default();
        let multiline = crate::section::enabled(opts, "multiline");
        label.wrap &= multiline;
        let placeholder = if !get("placeholdertext").is_empty() {
            let mut style = opts.clone();
            style.retain(|key, _| {
                !key.starts_with("inlinesetting") && !key.starts_with("inlinepattern")
            });
            style.remove("fontweight");
            for key in ["fontface", "fontsize", "fontcolor", "stringstyle"] {
                if let Some(value) = opts
                    .get(&format!("placeholder{key}"))
                    .filter(|s| !s.is_empty())
                {
                    if key == "fontsize" {
                        let size = read_float(value, f64::from(label.size) * 0.75);
                        if size < 0. {
                            continue;
                        }
                        style.insert(key.into(), size.to_string());
                        continue;
                    }
                    if key == "stringstyle"
                        && !matches!(
                            value.to_ascii_lowercase().as_str(),
                            "normal" | "bold" | "italic" | "bolditalic"
                        )
                    {
                        crate::measure::invalid_enum(source, "PlaceholderStringStyle", value);
                        continue;
                    }
                    style.insert(key.into(), value.clone());
                }
            }
            let mut placeholder = Label::parse_inherit_silent(&style, values, None)?;
            placeholder.wrap = label.wrap;
            if opts
                .get("placeholderfontcolor")
                .is_none_or(String::is_empty)
            {
                placeholder.color = (label.color & !255) | ((label.color & 255) * 2 / 5);
            }
            Some((get("placeholdertext").to_owned(), placeholder))
        } else {
            None
        };
        let input_filter = get("inputfilter");
        let pattern = match input_filter.to_ascii_lowercase().as_str() {
            "" | "none" => "",
            "integer" => "-?[0-9]*",
            "numeric" => "[0-9]*",
            "decimal" => r"-?[0-9]*\.?[0-9]*",
            "regexp" => opts.get("inputregexp").map_or(".*", String::as_str),
            _ => {
                crate::measure::invalid_enum(source, "InputFilter", input_filter);
                ""
            }
        };
        let border_color = color(opts, "focusbordercolor", 0)?;
        let border = if border_color & 255 == 0 {
            1.
        } else {
            opts.get("focusborderwidth")
                .map_or(1., |s| read_float(s, 1.))
                .max(0.) as f32
        };
        let input_case = match Case::parse_checked(get("inputcase")) {
            Some(Case::Proper) => {
                crate::measure::invalid_enum(source, "InputCase", "PROPER");
                Case::Literal
            }
            Some(case) => case,
            None => {
                crate::measure::invalid_enum(source, "InputCase", get("inputcase"));
                Case::Literal
            }
        };
        let mut field = Self {
            state: State::default(),
            focused_caret: None,
            initial: get("initialtext").into(),
            placeholder,
            multiline,
            submit_on_enter: crate::section::enabled_or(opts, "submitonenter", !multiline),
            read_only: crate::section::enabled(opts, "readonly"),
            password: crate::section::enabled(opts, "password"),
            password_glyph: '*',
            caret_color: color(opts, "caretcolor", label.color)?,
            selection_color: color(opts, "selectioncolor", system_selection_color())?,
            border_color,
            border,
            pattern: pattern.to_owned(),
            mask: OnceCell::new(),
            max_length: opts.get("maxlength").map_or(0, |s| read_int(s, 0)).max(0) as usize,
            case: Case::parse(get("stringcase")),
            input_case,
        };
        field.update_password_glyph(label);
        field.reset();
        Ok(field)
    }

    pub fn update_password_glyph(&mut self, label: &Label) {
        if self.password {
            self.password_glyph = crate::view::password_glyph(label);
        }
    }

    pub fn masked(&self, text: &str) -> String {
        std::iter::repeat_n(self.password_glyph, text.encode_utf16().count()).collect()
    }

    pub fn placeholder(&self) -> Option<&Label> {
        if !self.state.buffer.text.is_empty() {
            return None;
        }
        self.placeholder.as_ref().map(|(_, style)| style)
    }

    pub fn display(&self) -> String {
        let text = &self.state.buffer.text;
        if text.is_empty() {
            return self
                .placeholder
                .as_ref()
                .map(|(text, _)| text.clone())
                .unwrap_or_default();
        }
        if self.password {
            return self.masked(text);
        }
        text.clone()
    }

    pub fn display_index(&self, byte: usize) -> usize {
        if self.password {
            self.state.buffer.text[..byte].encode_utf16().count() * self.password_glyph.len_utf8()
        } else {
            byte
        }
    }

    pub fn buffer_index(&self, byte: usize) -> usize {
        if self.password {
            let units = byte / self.password_glyph.len_utf8();
            self.state.buffer.bytes(units..units).start
        } else {
            self.state
                .buffer
                .text
                .floor_char_boundary(byte.min(self.state.buffer.text.len()))
        }
    }

    fn input_mask(&self) -> Option<&InputMask> {
        self.mask
            .get_or_init(|| {
                if self.pattern.is_empty() {
                    return None;
                }
                InputMask::new(&self.pattern)
                    .map_err(|error| {
                        crate::debug::push_log("Error", "TextEdit", error.to_string());
                    })
                    .ok()
            })
            .as_ref()
    }

    pub fn newline_allowed(&self) -> bool {
        self.multiline && self.input_mask().is_none() && !self.read_only
    }

    pub fn inputs(&self) -> Result<Vec<String>> {
        let text = &self.state.buffer.text;
        let mut captures = self
            .input_mask()
            .map(|m| m.captures(text))
            .transpose()?
            .unwrap_or_default();
        if captures.is_empty() {
            captures.push(text.clone());
        }
        Ok(captures)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_caret_uses_font_color_and_selection_uses_system_highlight() -> Result<()> {
        let opts = Options::from([("fontcolor".into(), "112233".into())]);
        let values = Readings::new();
        let mut label = Label::parse(&opts, &values)?;
        let field = Field::parse(&opts, &values, &mut label)?;
        assert_eq!(field.caret_color, 0x112233ff);
        assert_eq!(field.selection_color, system_selection_color());
        assert_eq!(field.selection_color & 255, 128);
        Ok(())
    }

    #[test]
    fn invalid_numeric_options_use_rainmeter_defaults() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("focusbordercolor".into(), "0,0,0,255".into()),
            ("focusborderwidth".into(), "invalid".into()),
            ("maxlength".into(), "invalid".into()),
            ("placeholdertext".into(), "hint".into()),
            ("placeholderfontsize".into(), "invalid".into()),
        ]);
        let mut label = Label::parse(&opts, &values)?;
        let field = Field::parse(&opts, &values, &mut label)?;
        assert_eq!(field.border, 0.);
        assert_eq!(field.max_length, 0);
        assert_eq!(field.placeholder.as_ref().unwrap().1.size, 0.);
        Ok(())
    }

    #[test]
    fn empty_placeholder_color_uses_the_dimmed_font_color() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("fontcolor".into(), "112233CC".into()),
            ("placeholdertext".into(), "hint".into()),
            ("placeholderfontcolor".into(), String::new()),
        ]);
        let mut label = Label::parse(&opts, &values)?;
        let field = Field::parse(&opts, &values, &mut label)?;
        assert_eq!(field.placeholder.as_ref().unwrap().1.color, 0x11223351);
        Ok(())
    }

    #[test]
    fn focus_border_width_keeps_large_values_and_previous_state_for_transparent_colors()
    -> Result<()> {
        let values = Readings::new();
        let old_opts = Options::from([
            ("focusbordercolor".into(), "000000FF".into()),
            ("focusborderwidth".into(), "7".into()),
        ]);
        let mut old_label = Label::parse(&old_opts, &values)?;
        let mut old = Field::parse(&old_opts, &values, &mut old_label)?;
        assert_eq!(old.border, 7.);

        let large_opts = Options::from([
            ("focusbordercolor".into(), "000000FF".into()),
            ("focusborderwidth".into(), "20000".into()),
        ]);
        let mut large_label = Label::parse(&large_opts, &values)?;
        let large = Field::parse(&large_opts, &values, &mut large_label)?;
        assert_eq!(large.border, 20000.);

        let new_opts = Options::from([("focusbordercolor".into(), "00000000".into())]);
        let mut new_label = Label::parse(&new_opts, &values)?;
        let mut new = Field::parse(&new_opts, &values, &mut new_label)?;
        assert_eq!(new.border, 1.);
        new.inherit(&mut old);
        assert_eq!(new.border, 7.);
        Ok(())
    }

    #[test]
    fn textedit_case_uses_windows_mapping() -> Result<()> {
        let values = Readings::new();
        for (case, input, expected) in [
            ("Upper", "straße", "STRAßE"),
            ("Lower", "İSTANBUL", "İstanbul"),
            ("Proper", "hELLO-wORLD", "Hello-World"),
        ] {
            let opts = Options::from([
                ("initialtext".into(), input.into()),
                ("stringcase".into(), case.into()),
            ]);
            let mut label = Label::parse(&opts, &values)?;
            let field = Field::parse(&opts, &values, &mut label)?;
            assert_eq!(field.display(), expected);
        }
        Ok(())
    }

    #[test]
    fn invalid_textedit_enums_fall_back_and_log() -> Result<()> {
        let values = Readings::new();
        let opts = Options::from([
            ("stringstyle".into(), "Italic".into()),
            ("placeholdertext".into(), "hint".into()),
            ("placeholderstringstyle".into(), "Bogus".into()),
            ("inputfilter".into(), "Bogus".into()),
            ("inputcase".into(), "PROPER".into()),
        ]);
        let mut label = Label::parse_named(&opts, &values, "textedit-enum-fallback-test")?;
        let field = Field::parse_named(&opts, &values, &mut label, "textedit-enum-fallback-test")?;
        assert!(matches!(field.input_case, Case::Literal));
        assert!(field.pattern.is_empty());
        assert!(field.placeholder.as_ref().unwrap().1.italic);

        let opts = Options::from([("inputcase".into(), "Bogus".into())]);
        let mut label = Label::parse_named(&opts, &values, "textedit-inputcase-fallback-test")?;
        let field = Field::parse_named(
            &opts,
            &values,
            &mut label,
            "textedit-inputcase-fallback-test",
        )?;
        assert!(matches!(field.input_case, Case::Literal));

        let entries = crate::debug::test_log_entries();
        for message in [
            "PlaceholderStringStyle=Bogus is not valid",
            "InputFilter=Bogus is not valid",
            "InputCase=PROPER is not valid",
        ] {
            assert!(entries.iter().any(|(source, logged)| {
                source == "textedit-enum-fallback-test" && logged == message
            }));
        }
        assert!(entries.iter().any(|(source, message)| {
            source == "textedit-inputcase-fallback-test"
                && message == "InputCase=Bogus is not valid"
        }));
        Ok(())
    }
}
