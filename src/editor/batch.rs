use crate::{ini::Options, skin::Skin};
use anyhow::{Context, Result, ensure};

pub struct Prompt {
    pub name: String,
    pub action: String,
    pub options: Options,
    pub remaining: Batch,
}

pub struct Batch {
    pub name: String,
    commands: std::vec::IntoIter<String>,
}

impl Batch {
    pub fn new(skin: &mut Skin, name: String, batch: &str) -> Result<Self> {
        let opts = options(skin, &name)?;
        let commands = batch_commands(batch, opts)?.into_iter();
        Ok(Self { name, commands })
    }

    pub fn next(&mut self) -> Result<Option<(String, Options)>> {
        self.commands
            .next()
            .map(|raw| {
                let (action, overrides) = split_overrides(&raw)?;
                Ok((action.into(), overrides))
            })
            .transpose()
    }

    pub fn prompt(self, action: String, overrides: Options, skin: &mut Skin) -> Result<Prompt> {
        let mut opts = options(skin, &self.name)?.clone();
        let commands = {
            let resolver = skin.measures.resolver(&skin.ini);
            for (key, value) in overrides {
                opts.insert(
                    key,
                    crate::section::expand_custom_in(
                        &self.name,
                        &value,
                        &skin.measures.values,
                        &skin.ini,
                        &resolver,
                    ),
                );
            }
            resolver.take_commands()
        };
        if !commands.is_empty() {
            skin.pending_commands.push((self.name.clone(), commands));
        }
        Ok(Prompt {
            name: self.name.clone(),
            action,
            options: opts,
            remaining: self,
        })
    }
}

fn options<'a>(skin: &'a mut Skin, name: &str) -> Result<&'a Options> {
    let section = skin
        .measures
        .sections()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .context("unknown InputText measure")?;
    Ok(&section.options)
}

fn split_overrides(raw: &str) -> Result<(&str, Options)> {
    let mut opts = Options::new();
    let mut quoted = false;
    let mut depth = 0usize;
    let mut start = 0;
    let mut action_end = raw.len();
    for (i, c) in raw.char_indices().chain(std::iter::once((raw.len(), ' '))) {
        match c {
            '"' => quoted = !quoted,
            '[' | '(' if !quoted => depth += 1,
            ']' | ')' if !quoted => depth = depth.saturating_sub(1),
            c if c.is_whitespace() && !quoted && depth == 0 => {
                let token = &raw[start..i];
                if let Some((key, value)) = token.split_once('=') {
                    let key = key.to_ascii_lowercase();
                    if matches!(
                        key.as_str(),
                        "x" | "y"
                            | "w"
                            | "h"
                            | "fontface"
                            | "fontsize"
                            | "fontcolor"
                            | "solidcolor"
                            | "stringstyle"
                            | "stringalign"
                            | "password"
                            | "defaultvalue"
                            | "inputnumber"
                            | "inputlimit"
                            | "focusdismiss"
                            | "topmost"
                    ) {
                        action_end = action_end.min(start);
                        let value = value
                            .strip_prefix('"')
                            .and_then(|v| v.strip_suffix('"'))
                            .unwrap_or(value);
                        opts.insert(key, value.into());
                        start = i + c.len_utf8();
                        continue;
                    }
                }
                ensure!(
                    action_end == raw.len() || token.is_empty(),
                    "invalid InputText override"
                );
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    ensure!(!quoted, "unterminated InputText quote");
    Ok((raw[..action_end].trim_end(), opts))
}

fn batch_commands(batch: &str, opts: &Options) -> Result<Vec<String>> {
    let mut args = batch.split_whitespace();
    ensure!(
        args.next()
            .is_some_and(|s| s.eq_ignore_ascii_case("executebatch")),
        "expected ExecuteBatch"
    );
    let range = args.next().unwrap_or("All");
    let (start, end) = if range.eq_ignore_ascii_case("all") {
        (1, usize::MAX)
    } else if let Some((a, b)) = range.split_once('-') {
        (a.parse()?, b.parse()?)
    } else {
        let index = range.parse()?;
        (index, index)
    };
    ensure!(
        start > 0 && start <= end && args.next().is_none(),
        "invalid batch"
    );
    let mut chosen: Vec<_> = opts
        .iter()
        .filter_map(|(k, v)| {
            let i = k.strip_prefix("command")?.parse::<usize>().ok()?;
            (start..=end).contains(&i).then_some((i, v.clone()))
        })
        .collect();
    chosen.sort_unstable_by_key(|(i, _)| *i);
    ensure!(!chosen.is_empty(), "no matching InputText command");
    Ok(chosen.into_iter().map(|(_, v)| v).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overrides_preserve_quoted_arguments_and_nested_bangs() -> Result<()> {
        let (action, opts) = split_overrides(
            r#"[!SetVariable A "X=50 $UserInput$"][!Redraw] Y=(20 + 1) DefaultValue="some words" Password=1"#,
        )?;
        assert_eq!(action, r#"[!SetVariable A "X=50 $UserInput$"][!Redraw]"#);
        assert_eq!(opts["y"], "(20 + 1)");
        assert_eq!(opts["defaultvalue"], "some words");
        assert_eq!(opts["password"], "1");
        assert!(
            split_overrides(r#"!SetVariable Name "$UserInput$" DefaultValue="unfinished"#).is_err()
        );
        Ok(())
    }
    #[test]
    fn batch_selects_numbered_commands_in_order() -> Result<()> {
        let opts = Options::from([
            ("command12".into(), "third".into()),
            ("command2".into(), "second".into()),
            ("command1".into(), "first".into()),
        ]);
        assert_eq!(
            batch_commands("ExecuteBatch 2-12", &opts)?,
            ["second", "third"]
        );
        assert!(batch_commands("ExecuteBatch 8", &opts).is_err());
        Ok(())
    }
}
