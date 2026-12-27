use crate::pattern::Pattern;
use anyhow::{Context, Result, ensure};
use std::sync::Arc;

const LIMIT: usize = 8 * 1024 * 1024;

struct Rule {
    from: String,
    to: String,
    regex: Option<Pattern>,
}

#[derive(Clone, Default)]
pub struct Substitutions(Arc<[Rule]>);

impl Substitutions {
    pub fn parse(raw: &str, regex: bool) -> Result<Self> {
        let restored;
        let mut rest = raw.trim();
        if !rest.is_empty() && quoted(rest, ':').is_err() && rest.contains("\":") {
            restored = format!("\"{raw}\"");
            rest = &restored;
        }
        let mut pairs = Vec::new();
        while !rest.trim().is_empty() {
            let (from, tail) = quoted(rest, ':')?;
            let tail = tail
                .trim_start()
                .strip_prefix(':')
                .context("expected ':' in Substitute")?;
            let (to, tail) = quoted(tail, ',')?;
            let pattern = if from.is_empty() { "^$" } else { from };
            let regex = regex
                .then(|| Pattern::new(pattern))
                .transpose()
                .context("RegExpSubstitute pattern")?;
            pairs.push(Rule {
                from: from.into(),
                to: to.into(),
                regex,
            });
            rest = tail.trim_start();
            if rest.is_empty() {
                break;
            }
            rest = rest
                .strip_prefix(',')
                .context("expected comma in Substitute")?;
        }
        Ok(Self(pairs.into()))
    }

    pub fn apply(&self, mut value: String) -> Result<String> {
        for Rule { from, to, regex } in self.0.iter() {
            if let Some(regex) = regex {
                value = replace(regex, &value, to)?;
            } else if from.is_empty() {
                if value.is_empty() {
                    value.clone_from(to)
                }
            } else if value.contains(from) {
                let growth = to
                    .len()
                    .saturating_sub(from.len())
                    .saturating_mul(value.matches(from).count());
                ensure!(
                    value.len().saturating_add(growth) <= LIMIT,
                    "Substitute expands beyond limit"
                );
                value = value.replace(from, to);
            }
        }
        Ok(value)
    }
}

fn append(out: &mut String, piece: &str) -> Result<()> {
    ensure!(
        out.len().saturating_add(piece.len()) <= LIMIT,
        "Substitute expands beyond limit"
    );
    out.push_str(piece);
    Ok(())
}

fn replace(regex: &Pattern, value: &str, replacement: &str) -> Result<String> {
    let mut out = String::new();
    let mut cursor = 0;
    regex.for_matches(value, |whole, captures| {
        if whole.is_empty() && !value.is_empty() {
            return Ok(true);
        }
        append(&mut out, &value[cursor..whole.start])?;
        let mut tail = replacement;
        while let Some((before, after)) = tail.split_once('\\') {
            append(&mut out, before)?;
            let digits = after.bytes().take_while(u8::is_ascii_digit).count();
            let index = after[..digits].parse::<usize>().ok();
            if let Some(index) = index
                && let Some(capture) = captures.get(index)?.filter(|v| !v.is_empty())
            {
                append(&mut out, capture)?;
                tail = &after[digits..];
            } else {
                append(&mut out, "\\")?;
                tail = after;
            }
        }
        append(&mut out, tail)?;
        cursor = whole.end;
        Ok(true)
    })?;
    append(&mut out, &value[cursor..])?;
    Ok(out)
}

fn quoted(input: &str, delimiter: char) -> Result<(&str, &str)> {
    let input = input.trim_start();
    let quote = input
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))
        .context("expected quoted text in Substitute")?;
    let body = &input[1..];
    for (offset, _) in body.match_indices(quote) {
        let tail = body[offset + 1..].trim_start();
        if tail.starts_with(delimiter) || (delimiter == ',' && tail.is_empty()) {
            return Ok((&body[..offset], tail));
        }
    }
    anyhow::bail!("unterminated Substitute")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regex_replacements_use_capture_numbers_and_preserve_dollar_signs() -> Result<()> {
        let swap = Substitutions::parse(r#""(\d+)([a-z]+)":"\2 $\1 (\0)","ms":"msec""#, true)?;
        assert_eq!(
            swap.apply("40ms 32db".into())?,
            "msec $40 (40msec) db $32 (32db)"
        );
        let fallback = Substitutions::parse(r#""":"empty""#, true)?;
        assert_eq!(fallback.apply(String::new())?, "empty");
        assert_eq!(fallback.apply("value".into())?, "value");
        assert!(Substitutions::parse(r#""(":"x""#, true).is_err());
        Ok(())
    }

    #[test]
    fn lookbehind_and_match_reset_work_with_multibyte_captures() -> Result<()> {
        let rules = Substitutions::parse(r#""(?<=気温:)(\d+)(?= C)":"\1度"," C\K!":"。""#, true)?;
        assert_eq!(rules.apply("気温:21 C!".into())?, "気温:21度 C。");
        let repeats = Substitutions::parse(r#""(\w+) \1":"\1""#, true)?;
        assert_eq!(repeats.apply("go go on".into())?, "go on");
        Ok(())
    }

    #[test]
    fn empty_pattern_is_only_an_empty_value_fallback() -> Result<()> {
        let substitutions = Substitutions::parse(r#""":"N/A"," ":"","MB":"MiB""#, false)?;
        assert_eq!(substitutions.apply(String::new())?, "N/A");
        assert_eq!(substitutions.apply("16 MB".into())?, "16MiB");
        Ok(())
    }
}
