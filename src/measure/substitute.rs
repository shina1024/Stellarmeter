use anyhow::{Context, Result, ensure};
use std::sync::Arc;

#[derive(Clone, Default, PartialEq)]
pub struct Substitutions(Arc<[(String, String)]>);

impl Substitutions {
    pub fn parse(mut rest: &str) -> Result<Self> {
        let mut pairs = Vec::new();
        while !rest.trim().is_empty() {
            let (from, tail) = quoted(rest)?;
            let tail = tail
                .trim_start()
                .strip_prefix(':')
                .context("expected ':' in Substitute")?;
            let (to, tail) = quoted(tail)?;
            pairs.push((from.into(), to.into()));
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
        for (from, to) in self.0.iter() {
            if from.is_empty() {
                if value.is_empty() {
                    value.clone_from(to)
                }
            } else if value.contains(from) {
                let growth = to
                    .len()
                    .saturating_sub(from.len())
                    .saturating_mul(value.matches(from).count());
                ensure!(
                    value.len().saturating_add(growth) <= 8 * 1024 * 1024,
                    "Substitute expands beyond limit"
                );
                value = value.replace(from, to);
            }
        }
        Ok(value)
    }
}

fn quoted(input: &str) -> Result<(&str, &str)> {
    let input = input.trim_start();
    let quote = input
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\''))
        .context("expected quoted text in Substitute")?;
    input[1..]
        .split_once(quote)
        .context("unterminated Substitute")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_pattern_is_only_an_empty_value_fallback() -> Result<()> {
        let substitutions = Substitutions::parse(r#""":"N/A"," ":"","MB":"MiB""#)?;
        assert_eq!(substitutions.apply(String::new())?, "N/A");
        assert_eq!(substitutions.apply("16 MB".into())?, "16MiB");
        Ok(())
    }
}
