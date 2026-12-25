mod setting;
#[cfg(test)]
mod tests;

use crate::{ini::Options, pattern::Pattern};
use anyhow::{Context, Result, ensure};
use setting::{Case, Setting};
use std::{collections::BTreeMap, ops::Range};

pub struct Shadow {
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub color: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub color: Option<u32>,
    pub gradient: Option<(usize, usize)>,
    pub shadows: Vec<usize>,
    pub face: Option<String>,
    pub size: Option<f32>,
    pub weight: Option<u16>,
    pub slant: Option<Slant>,
    pub underline: bool,
    pub strike: bool,
    pub spacing: [Option<f32>; 3],
    pub features: Vec<(String, u32)>,
    pub stretch: Option<u8>,
    case: Option<(Case, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Slant {
    Italic,
    Oblique,
}

#[derive(Debug, PartialEq)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}

struct Rule {
    pattern: Option<Pattern>,
    setting: Setting,
}

pub struct Inline {
    rules: Vec<Rule>,
    pub spans: Vec<Span>,
}

impl Inline {
    pub fn parse(opts: &Options) -> Result<Self> {
        let mut rules = Vec::new();
        for i in 1.. {
            let suffix = if i == 1 { String::new() } else { i.to_string() };
            let Some(value) = opts.get(&format!("inlinesetting{suffix}")) else {
                break;
            };
            let Some(setting) =
                Setting::parse(value).with_context(|| format!("invalid InlineSetting{suffix}"))?
            else {
                continue;
            };
            if matches!(setting, Setting::Case(_))
                && opts
                    .get("meter")
                    .is_some_and(|v| v.eq_ignore_ascii_case("textedit"))
            {
                continue;
            }
            let pattern = opts
                .get(&format!("inlinepattern{suffix}"))
                .filter(|s| !s.is_empty() && *s != ".*")
                .map(|s| Pattern::new(s))
                .transpose()
                .with_context(|| format!("invalid InlinePattern{suffix}"))?;
            rules.push(Rule { pattern, setting });
        }
        Ok(Self {
            rules,
            spans: Vec::new(),
        })
    }

    pub fn at(&self, index: usize) -> Option<&Style> {
        self.spans
            .get(self.spans.partition_point(|span| span.range.end <= index))
            .map(|span| &span.style)
    }

    pub fn painted(&self) -> bool {
        self.spans.iter().any(|span| {
            span.style.gradient.is_some()
                || !span.style.shadows.is_empty()
                || span.style.stretch.is_some_and(|stretch| stretch != 5)
        })
    }

    pub fn gradient(&self, index: usize) -> Option<&crate::meter::gradient::Ramp> {
        if let Setting::Gradient(ramp) = &self.rules.get(index)?.setting {
            Some(ramp)
        } else {
            None
        }
    }

    pub fn shadows(&self) -> impl Iterator<Item = (usize, &Shadow)> {
        self.rules.iter().enumerate().filter_map(|(i, rule)| {
            if let Setting::Shadow(shadow) = &rule.setting {
                Some((i, shadow))
            } else {
                None
            }
        })
    }

    pub fn format(&mut self, text: String) -> Result<(String, bool)> {
        if self.rules.is_empty() || text.is_empty() {
            let changed = !self.spans.is_empty();
            self.spans.clear();
            return Ok((text, changed));
        }
        let mut styles = BTreeMap::from([(0, Style::default()), (text.len(), Style::default())]);
        for (i, rule) in self.rules.iter().enumerate() {
            rule.apply(&text, &mut styles, i)?;
        }
        let mut spans = Vec::<Span>::new();
        let mut output = String::with_capacity(text.len());
        let mut state = CaseState::default();
        let mut parts = styles.into_iter().peekable();
        while let Some((start, mut style)) = parts.next() {
            let Some(&(end, _)) = parts.peek() else {
                break;
            };
            let begin = output.len();
            state.write(&mut output, &text[start..end], style.case.take());
            if let Some(prev) = spans.last_mut().filter(|span| span.style == style) {
                prev.range.end = output.len();
            } else {
                spans.push(Span {
                    range: begin..output.len(),
                    style,
                });
            }
        }
        let changed = spans != self.spans;
        self.spans = spans;
        Ok((output, changed))
    }
}

pub fn stretch_scale(stretch: u8) -> f32 {
    match stretch.clamp(1, 9) {
        1 => 0.5,
        2 => 0.625,
        3 => 0.75,
        4 => 0.875,
        5 => 1.0,
        6 => 1.125,
        7 => 1.25,
        8 => 1.5,
        _ => 2.0,
    }
}

impl Rule {
    fn apply(&self, text: &str, styles: &mut BTreeMap<usize, Style>, rule: usize) -> Result<()> {
        let mut apply = |range: Range<usize>| -> Result<()> {
            if range.is_empty() {
                return Ok(());
            }
            for edge in [range.start, range.end] {
                if !styles.contains_key(&edge) {
                    ensure!(styles.len() < 65536, "too many inline formatting ranges");
                    let (_, style) = styles
                        .range(..edge)
                        .next_back()
                        .context("invalid inline range")?;
                    styles.insert(edge, style.clone());
                }
            }
            let start = range.start;
            for (_, style) in styles.range_mut(range) {
                self.setting.apply(style, start, rule);
            }
            Ok(())
        };
        let Some(pattern) = &self.pattern else {
            return apply(0..text.len());
        };
        pattern.for_matches(text, |whole, groups| {
            if groups.len() == 1 {
                apply(whole)?;
            } else {
                for i in 1..groups.len() {
                    if let Some(range) = groups.range(i)? {
                        apply(range)?;
                    }
                }
            }
            Ok(true)
        })
    }
}

#[derive(Default)]
struct CaseState {
    previous: Option<(Case, usize)>,
    capitalize: bool,
}

impl CaseState {
    fn write(&mut self, out: &mut String, text: &str, case: Option<(Case, usize)>) {
        if self.previous != case {
            self.previous = case;
            self.capitalize = true;
        }
        let Some((kind, _)) = case else {
            out.push_str(text);
            return;
        };
        for ch in text.chars() {
            if kind == Case::Upper || (kind != Case::Lower && self.capitalize) {
                out.extend(ch.to_uppercase());
            } else {
                out.extend(ch.to_lowercase());
            }
            if kind == Case::Proper {
                self.capitalize = ch.is_whitespace();
            } else if kind == Case::Sentence {
                if matches!(ch, '.' | '!' | '?' | '。' | '！' | '？') {
                    self.capitalize = true;
                } else if ch.is_alphanumeric() {
                    self.capitalize = false;
                }
            }
        }
    }
}
