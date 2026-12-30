use super::{Shadow, Slant, Style};
use crate::{
    formula::number_prefix,
    ini::Options,
    measure::{
        Readings,
        string::{double_to_i32, parse_float, parse_int, read_uint},
    },
    meter::{fill::color_value, gradient::Ramp},
};
use anyhow::Context;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Case {
    Upper,
    Lower,
    Proper,
    Sentence,
}

pub(super) enum Setting {
    None,
    Color(u32),
    Gradient(Ramp),
    Shadow(Shadow),
    Size(f32),
    Face(String),
    Weight(u16),
    Slant(Slant),
    Case(Case),
    Underline,
    Strike,
    Spacing([Option<f32>; 3]),
    Typography(String, u32),
    Stretch(u8),
}

impl Setting {
    pub fn parse(input: &str, opts: &Options, values: &Readings) -> Option<Self> {
        let mut cursor = Cursor::new(input);
        if cursor.consume("None") {
            return Some(Self::None);
        } else if cursor.consume("Case") {
            if !cursor.consume_separator() {
                return None;
            }
            let case = match cursor.consume_next_value() {
                value if value.eq_ignore_ascii_case("Lower") => Case::Lower,
                value if value.eq_ignore_ascii_case("Upper") => Case::Upper,
                value if value.eq_ignore_ascii_case("Proper") => Case::Proper,
                value if value.eq_ignore_ascii_case("Sentence") => Case::Sentence,
                _ => return None,
            };
            return Some(Self::Case(case));
        } else if cursor.consume("CharacterSpacing") {
            if !cursor.consume_separator() {
                return None;
            }
            let leading = cursor.consume_next_value();
            if leading.is_empty() {
                return None;
            }
            let leading = spacing_value(leading, opts, values);
            let trailing = spacing_value(cursor.consume_next_value(), opts, values);
            let advance = cursor.consume_next_value();
            let advance = if advance.is_empty() {
                None
            } else {
                let value = to_double(advance, opts, values);
                (value >= 0.).then(|| clamp_f32(value, 0., 16384.) * (4. / 3.))
            };
            return Some(Self::Spacing([leading, trailing, advance]));
        } else if cursor.consume("Color") {
            if !cursor.consume_separator() {
                return None;
            }
            let color = cursor.consume_next_value();
            if color.is_empty() {
                return None;
            }
            return Some(Self::Color(color_value(color)));
        } else if cursor.consume("Face") {
            if !cursor.consume_separator() {
                return None;
            }
            let face = cursor.consume_next_value();
            if face.is_empty() {
                return None;
            }
            return Some(Self::Face(face.to_owned()));
        } else if cursor.consume("GradientColor") {
            let alt_gamma = cursor.consume_until('|', false);
            let angle = cursor.consume_next_value();
            if angle.is_empty() {
                return None;
            }
            let alt_gamma = to_int(alt_gamma, opts, values) != 0;
            let angle = (360. + (to_double(angle, opts, values) % 360.)) % 360.;
            let mut stops = Vec::new();
            while !cursor.is_consumed() {
                let value = cursor.consume_next_value();
                if value.is_empty() {
                    break;
                }
                let mut stop = Cursor::new(value);
                let color = stop.consume_until(';', true);
                stop.skip_ws();
                let parsed = if stop.is_consumed() {
                    (0., 0)
                } else {
                    let position = stop.consume_until_or_rest(';', true);
                    stop.skip_ws();
                    if stop.is_consumed() {
                        (to_double(position, opts, values) as f32, color_value(color))
                    } else {
                        (0., 0)
                    }
                };
                stops.push(parsed);
            }
            if stops.is_empty() {
                return None;
            }
            if stops.len() == 1 {
                let position = if stops[0].0 < 0.5 { 1. } else { 0. };
                stops.push((position, 0));
            }
            return Some(Self::Gradient(Ramp::from_stops(
                angle as f32,
                stops,
                alt_gamma,
            )));
        } else if cursor.consume("Italic") {
            if !cursor.is_whole_value() {
                return None;
            }
            return Some(Self::Slant(Slant::Italic));
        } else if cursor.consume("Oblique") {
            if !cursor.is_whole_value() {
                return None;
            }
            return Some(Self::Slant(Slant::Oblique));
        } else if cursor.consume("Shadow") {
            if !cursor.consume_separator() {
                return None;
            }
            let x = cursor.consume_next_value();
            let y = cursor.consume_next_value();
            let blur = cursor.consume_next_value();
            let color = cursor.consume_next_value();
            if x.is_empty() || y.is_empty() || blur.is_empty() || color.is_empty() {
                return None;
            }
            return Some(Self::Shadow(Shadow {
                x: clamp_f32(to_double(x, opts, values), -16384., 16384.),
                y: clamp_f32(to_double(y, opts, values), -16384., 16384.),
                blur: clamp_f32(to_double(blur, opts, values), 0., 250.),
                color: color_value(color),
            }));
        } else if cursor.consume("Size") {
            if !cursor.consume_separator() {
                return None;
            }
            let size = cursor.consume_next_value();
            if size.is_empty() {
                return None;
            }
            let size = to_double(size, opts, values) as f32;
            let size = if size <= 0. || size.is_nan() {
                0.000001
            } else {
                size.min(12288.) * (4. / 3.)
            };
            return Some(Self::Size(size));
        } else if cursor.consume("Stretch") {
            if !cursor.consume_separator() {
                return None;
            }
            let stretch = cursor.consume_next_value();
            if stretch.is_empty() {
                return None;
            }
            return Some(Self::Stretch(
                to_int(stretch, opts, values).clamp(1, 9) as u8
            ));
        } else if cursor.consume("Strikethrough") {
            if !cursor.is_whole_value() {
                return None;
            }
            return Some(Self::Strike);
        } else if cursor.consume("Typography") {
            if !cursor.consume_separator() {
                return None;
            }
            let tag = cursor.consume_next_value();
            if tag.encode_utf16().count() != 4 {
                return None;
            }
            let parameter = cursor.consume_next_value();
            let parameter = if parameter.is_empty() {
                1
            } else {
                to_uint(parameter, opts, values)
            };
            return Some(Self::Typography(tag.to_owned(), parameter));
        } else if cursor.consume("Underline") {
            if !cursor.is_whole_value() {
                return None;
            }
            return Some(Self::Underline);
        } else if cursor.consume("Weight") {
            if !cursor.consume_separator() {
                return None;
            }
            let weight = cursor.consume_next_value();
            if weight.is_empty() {
                return None;
            }
            return Some(Self::Weight(
                to_int(weight, opts, values).clamp(1, 999) as u16
            ));
        }
        None
    }

    pub fn apply(&self, style: &mut Style, start: usize, rule: usize) {
        match self {
            Self::None => {}
            Self::Color(c) => {
                style.color = Some(*c);
                style.gradient = None;
            }
            Self::Gradient(_) => {
                style.gradient = Some((rule, start));
                style.color = None;
            }
            Self::Shadow(_) => {
                if style.shadows.last() != Some(&rule) {
                    style.shadows.push(rule);
                }
            }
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
                style.features.clear();
                style.features.push((tag.clone(), *index));
            }
            Self::Stretch(stretch) => style.stretch = Some(*stretch),
        }
    }
}

struct Cursor<'a> {
    rest: &'a str,
}

impl<'a> Cursor<'a> {
    fn new(input: &'a str) -> Self {
        Self { rest: input }
    }

    fn is_consumed(&self) -> bool {
        self.rest.is_empty()
    }

    fn skip_ws(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn consume(&mut self, literal: &str) -> bool {
        self.skip_ws();
        let Some(head) = self.rest.get(..literal.len()) else {
            return false;
        };
        if !head.eq_ignore_ascii_case(literal) {
            return false;
        }
        self.rest = &self.rest[literal.len()..];
        true
    }

    fn consume_separator(&mut self) -> bool {
        self.consume("|")
    }

    fn has_next_value(&mut self) -> bool {
        self.skip_ws();
        !self.rest.is_empty()
    }

    fn is_whole_value(&mut self) -> bool {
        !self.has_next_value() || self.consume_separator()
    }

    fn delimiter_index(&self, delimiter: char, nested: bool) -> Option<usize> {
        let mut depth = 0i32;
        for (index, ch) in self.rest.char_indices() {
            if nested && ch == '(' {
                depth += 1;
            } else if nested && ch == ')' {
                depth -= 1;
            } else if depth == 0 && ch == delimiter {
                return Some(index);
            }
        }
        None
    }

    fn consume_until(&mut self, delimiter: char, nested: bool) -> &'a str {
        self.skip_ws();
        let text = self.rest;
        let Some(index) = self.delimiter_index(delimiter, nested) else {
            self.rest = "";
            return "";
        };
        let value = trim_end_whitespace(&text[..index]);
        self.rest = &text[index + delimiter.len_utf8()..];
        value
    }

    fn consume_until_or_rest(&mut self, delimiter: char, nested: bool) -> &'a str {
        self.skip_ws();
        let text = self.rest;
        if let Some(index) = self.delimiter_index(delimiter, nested) {
            let value = trim_end_whitespace(&text[..index]);
            self.rest = &text[index + delimiter.len_utf8()..];
            value
        } else {
            self.rest = "";
            trim_end_whitespace(text)
        }
    }

    fn consume_next_value(&mut self) -> &'a str {
        while !self.rest.is_empty() {
            let value = self.consume_until_or_rest('|', false);
            if !value.is_empty() {
                return value;
            }
        }
        ""
    }
}

fn trim_end_whitespace(value: &str) -> &str {
    value.trim_end_matches(char::is_whitespace)
}

fn formula_number(value: &str, opts: &Options, values: &Readings) -> Option<f64> {
    number_prefix(value, |name| {
        if name.starts_with('$') {
            let raw = opts.get(name).context("unknown dollar variable")?;
            return crate::measure::string::whole_number(raw)
                .context("invalid dollar variable number");
        }
        values
            .get(name)
            .map(|reading| reading.value)
            .context("unknown numeric reference")
    })
    .ok()
}

fn to_double(value: &str, opts: &Options, values: &Readings) -> f64 {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    if value.starts_with('(') {
        formula_number(value, opts, values).unwrap_or(0.)
    } else {
        parse_float(value, 0.)
    }
}

fn to_int(value: &str, opts: &Options, values: &Readings) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    if value.starts_with('(') {
        formula_number(value, opts, values).map_or(0, double_to_i32)
    } else {
        parse_int(value, 0)
    }
}

fn to_uint(value: &str, opts: &Options, values: &Readings) -> u32 {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    if value.starts_with('(') {
        formula_number(value, opts, values)
            .map_or(0, |value| crate::formula::truncate_i64(value) as u32)
    } else {
        read_uint(value, 0)
    }
}

fn clamp_f32(value: f64, min: f32, max: f32) -> f32 {
    let value = value as f32;
    if value.is_nan() {
        0.
    } else {
        value.clamp(min, max)
    }
}

fn spacing_value(value: &str, opts: &Options, values: &Readings) -> Option<f32> {
    if value.is_empty() || value.starts_with('*') {
        return None;
    }
    Some(clamp_f32(to_double(value, opts, values), -16384., 16384.) * (4. / 3.))
}
