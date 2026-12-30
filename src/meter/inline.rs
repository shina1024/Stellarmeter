mod setting;
#[cfg(test)]
mod tests;

use crate::{ini::Options, measure::Readings, pattern::Pattern};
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
    matcher: Matcher,
    setting: Setting,
}

enum Matcher {
    All,
    Pattern(Pattern),
    Never,
}

pub struct Inline {
    rules: Vec<Rule>,
    pub spans: Vec<Span>,
}

impl Inline {
    pub fn parse(opts: &Options, values: &Readings) -> Result<Self> {
        let mut rules = Vec::new();
        for i in 1.. {
            let suffix = if i == 1 { String::new() } else { i.to_string() };
            let Some(value) = opts
                .get(&format!("inlinesetting{suffix}"))
                .filter(|value| !value.is_empty())
            else {
                break;
            };
            let Some(setting) = Setting::parse(value, opts, values) else {
                break;
            };
            let pattern = opts
                .get(&format!("inlinepattern{suffix}"))
                .map(String::as_str)
                .unwrap_or_default();
            let matcher = if pattern.is_empty() || pattern == ".*" {
                Matcher::All
            } else {
                Pattern::new(pattern).map_or(Matcher::Never, Matcher::Pattern)
            };
            rules.push(Rule { matcher, setting });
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
        let mut cases = Vec::new();
        for (i, rule) in self.rules.iter().enumerate() {
            rule.apply(&text, &mut styles, &mut cases, i)?;
        }
        let (output, offsets) = if cases.is_empty() {
            (text, None)
        } else {
            let (output, offsets) = apply_cases(&text, &cases);
            (output, Some(offsets))
        };
        let mut spans = Vec::<Span>::new();
        let mut parts = styles.into_iter().peekable();
        while let Some((start, style)) = parts.next() {
            let Some(&(end, _)) = parts.peek() else {
                break;
            };
            let (begin, end) = match &offsets {
                Some(offsets) => (boundary(offsets, start)?, boundary(offsets, end)?),
                None => (start, end),
            };
            if let Some(prev) = spans.last_mut().filter(|span| span.style == style) {
                prev.range.end = end;
            } else {
                spans.push(Span {
                    range: begin..end,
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
    fn apply(
        &self,
        text: &str,
        styles: &mut BTreeMap<usize, Style>,
        cases: &mut Vec<(Case, Range<usize>)>,
        rule: usize,
    ) -> Result<()> {
        let mut apply = |range: Range<usize>| -> Result<()> {
            if range.is_empty() {
                return Ok(());
            }
            if let Setting::Case(case) = &self.setting {
                cases.push((*case, range));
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
        let pattern = match &self.matcher {
            Matcher::All => return apply(0..text.len()),
            Matcher::Never => return Ok(()),
            Matcher::Pattern(pattern) => pattern,
        };
        pattern.for_matches_lenient(text, |whole, groups| {
            let mut highest = None;
            for index in (1..groups.len()).rev() {
                match groups.range(index) {
                    Ok(Some(_)) => {
                        highest = Some(index);
                        break;
                    }
                    Ok(None) => {}
                    Err(_) => return Ok(false),
                }
            }
            let Some(highest) = highest else {
                apply(whole)?;
                return Ok(true);
            };
            for index in (1..=highest).rev() {
                match groups.range(index) {
                    Ok(Some(range)) => apply(range)?,
                    Ok(None) => break,
                    Err(_) => return Ok(false),
                }
            }
            Ok(true)
        })
    }
}

pub fn feature_tag_bytes(tag: &str) -> [u8; 4] {
    let mut bytes = [0; 4];
    for (slot, unit) in bytes.iter_mut().zip(tag.encode_utf16()) {
        *slot = unit as u8;
    }
    bytes
}

fn boundary(offsets: &[(usize, usize)], byte: usize) -> Result<usize> {
    let index = offsets
        .binary_search_by_key(&byte, |&(original, _)| original)
        .ok()
        .with_context(|| format!("invalid inline boundary {byte}"))?;
    Ok(offsets[index].1)
}

fn apply_cases(text: &str, cases: &[(Case, Range<usize>)]) -> (String, Vec<(usize, usize)>) {
    let original: Vec<usize> = text
        .char_indices()
        .map(|(index, _)| index)
        .chain(std::iter::once(text.len()))
        .collect();
    let mut chars: Vec<char> = text.chars().collect();
    for (case, range) in cases {
        let Ok(start) = original.binary_search(&range.start) else {
            continue;
        };
        let Ok(end) = original.binary_search(&range.end) else {
            continue;
        };
        if start >= end {
            continue;
        }
        let source: String = chars[start..end].iter().collect();
        let mapped = match case {
            Case::Lower => crate::meter::lower_case(&source),
            Case::Upper => crate::meter::upper_case(&source),
            Case::Proper => crate::meter::proper_case(&source),
            Case::Sentence => crate::meter::sentence_case(&source),
        };
        let mapped: Vec<char> = mapped.chars().collect();
        if mapped.len() == end - start {
            chars[start..end].copy_from_slice(&mapped);
        }
    }
    let output: String = chars.iter().collect();
    let mut offsets = Vec::with_capacity(original.len());
    let mut offset = 0;
    offsets.push((0, 0));
    for (index, ch) in chars.iter().enumerate() {
        offset += ch.len_utf8();
        offsets.push((original[index + 1], offset));
    }
    (output, offsets)
}
