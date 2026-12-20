mod setting;
#[cfg(test)]
mod tests;

use crate::{ini::Options, pattern::Pattern};
use anyhow::{Context, Result, ensure};
use setting::{Case, Setting};
use std::{collections::BTreeMap, ops::Range};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub color: Option<u32>,
    pub face: Option<String>,
    pub size: Option<f32>,
    pub weight: Option<u16>,
    pub slant: Option<Slant>,
    pub underline: bool,
    pub strike: bool,
    pub spacing: [Option<f32>; 3],
    pub features: Vec<(String, u32)>,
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

    pub fn format(&mut self, text: String) -> Result<(String, bool)> {
        if self.rules.is_empty() || text.is_empty() {
            let changed = !self.spans.is_empty();
            self.spans.clear();
            return Ok((text, changed));
        }
        let mut styles = BTreeMap::from([(0, Style::default()), (text.len(), Style::default())]);
        for rule in &self.rules {
            rule.apply(&text, &mut styles)?;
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

impl Rule {
    fn apply(&self, text: &str, styles: &mut BTreeMap<usize, Style>) -> Result<()> {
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
                self.setting.apply(style, start);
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
