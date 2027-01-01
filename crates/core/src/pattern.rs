mod input;
use anyhow::{Context, Result, ensure};
pub use input::InputMask;
use pcre2::bytes::{CaptureLocations, Regex, RegexBuilder};
use std::ops::Range;

const LIMITS: &str = "(*LIMIT_MATCH=1000000)(*LIMIT_DEPTH=1000)(*LIMIT_HEAP=8192)";

#[derive(Clone)]
pub struct Pattern(Regex);

pub struct Groups<'a, 's> {
    locations: &'a CaptureLocations,
    text: &'s str,
}

impl<'s> Groups<'_, 's> {
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn len(&self) -> usize {
        self.locations.len()
    }

    pub fn range(&self, index: usize) -> Result<Option<Range<usize>>> {
        self.locations
            .get(index)
            .map(|(start, end)| {
                self.text
                    .get(start..end)
                    .context("capture splits a UTF-8 character")?;
                Ok(start..end)
            })
            .transpose()
    }

    pub fn get(&self, index: usize) -> Result<Option<&'s str>> {
        Ok(self.range(index)?.map(|range| &self.text[range]))
    }
}

impl Pattern {
    pub fn new(source: &str) -> Result<Self> {
        let regex = RegexBuilder::new()
            .utf(true)
            .build(&format!("{LIMITS}{source}"))?;
        Ok(Self(regex))
    }

    pub fn as_str(&self) -> &str {
        &self.0.as_str()[LIMITS.len()..]
    }

    pub fn is_match(&self, text: &str) -> Result<bool> {
        Ok(self.0.is_match(text.as_bytes())?)
    }

    pub fn for_matches(
        &self,
        text: &str,
        visit: impl FnMut(Range<usize>, Groups<'_, '_>) -> Result<bool>,
    ) -> Result<()> {
        self.for_matches_with(text, false, visit)
    }

    pub fn for_matches_lenient(
        &self,
        text: &str,
        visit: impl FnMut(Range<usize>, Groups<'_, '_>) -> Result<bool>,
    ) -> Result<()> {
        self.for_matches_with(text, true, visit)
    }

    fn for_matches_with(
        &self,
        text: &str,
        ignore_match_errors: bool,
        mut visit: impl FnMut(Range<usize>, Groups<'_, '_>) -> Result<bool>,
    ) -> Result<()> {
        let mut locations = self.0.capture_locations();
        let mut start = 0;
        loop {
            let found = match self
                .0
                .captures_read_at(&mut locations, text.as_bytes(), start)
            {
                Ok(found) => found,
                Err(_) if ignore_match_errors => break,
                Err(error) => return Err(error.into()),
            };
            let Some(m) = found else {
                break;
            };
            let range = m.start()..m.end();
            ensure!(
                range.start >= start && text.get(range.clone()).is_some(),
                "invalid UTF-8 match range"
            );
            let empty = range.is_empty();
            if !visit(
                range,
                Groups {
                    locations: &locations,
                    text,
                },
            )? {
                break;
            }
            start = m.end();
            if empty {
                let Some(ch) = text[start..].chars().next() else {
                    break;
                };
                start += ch.len_utf8();
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_properties_are_explicit_and_empty_matches_advance_by_character() -> Result<()> {
        assert!(!Pattern::new(r"\w+")?.is_match("長野")?);
        assert!(Pattern::new(r"(*UCP)\w+")?.is_match("長野")?);
        let mut offsets = Vec::new();
        Pattern::new("(?=.)")?.for_matches("あ𠮷a", |range, _| {
            offsets.push(range.start);
            Ok(true)
        })?;
        assert_eq!(offsets, [0, 3, 7]);
        Ok(())
    }

    #[test]
    fn match_limits_abort_pathological_backtracking() -> Result<()> {
        let pattern = Pattern::new(r"(*NO_START_OPT)^(a+)+$")?;
        let input = format!("{}!", "a".repeat(96));
        assert!(pattern.is_match(&input).is_err());
        Ok(())
    }

    #[test]
    fn partial_utf8_capture_is_an_error_instead_of_an_invalid_slice() -> Result<()> {
        let result = Pattern::new(r"\C")?.for_matches("雪", |_, _| Ok(true));
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn ungreedy_flag_makes_capture_stop_at_markup() -> Result<()> {
        let pattern = Pattern::new("(?siU)image=(.*)<")?;
        let mut groups = Vec::new();
        pattern.for_matches(
            "<html><body>image=image.png</body></html>",
            |_, captures| {
                groups.push(captures.get(1)?.unwrap_or_default().to_owned());
                Ok(false)
            },
        )?;
        assert_eq!(groups, ["image.png"]);
        Ok(())
    }
}
