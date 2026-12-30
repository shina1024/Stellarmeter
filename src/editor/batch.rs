use crate::{ini::Options, skin::Skin};
use anyhow::{Result, ensure};

pub struct Prompt {
    pub name: String,
    pub action: InputAction,
    pub options: Options,
    pub remaining: Batch,
}

pub enum InputAction {
    Variable(String),
    Command(String),
}

pub struct Batch {
    pub name: String,
    commands: std::vec::IntoIter<InputAction>,
}

impl Batch {
    pub fn new(skin: &mut Skin, name: String, batch: &str) -> Result<Self> {
        let batch = trim_space_tab(batch);
        let commands = if !batch.contains(' ') {
            vec![InputAction::Variable(batch.to_ascii_lowercase())]
        } else {
            batch_commands(batch, &skin.ini.resolve(&name)?, &name)
                .into_iter()
                .map(InputAction::Command)
                .collect()
        };
        Ok(Self {
            name,
            commands: commands.into_iter(),
        })
    }

    pub fn next(&mut self) -> Result<Option<(InputAction, Options)>> {
        self.commands
            .next()
            .map(|step| {
                let InputAction::Command(raw) = step else {
                    return Ok((step, Options::new()));
                };
                let (action, overrides) = split_overrides(&raw)?;
                let mut command = action.to_owned();
                for (offset, token) in action.to_ascii_lowercase().match_indices("$userinput$") {
                    command.replace_range(offset..offset + token.len(), "$UserInput$");
                }
                Ok((InputAction::Command(command), overrides))
            })
            .transpose()
    }

    pub fn prompt(
        self,
        action: InputAction,
        overrides: Options,
        skin: &mut Skin,
    ) -> Result<Prompt> {
        let (opts, commands) = {
            let resolver = skin.measures.resolver(&skin.ini);
            let mut opts = crate::section::resolve_with_custom(
                &skin.ini,
                &self.name,
                &skin.measures.values,
                Some(&resolver),
            )?;
            opts.retain(|_, value| !value.is_empty());
            for (key, value) in overrides {
                let resolved = crate::section::expand_custom_in(
                    &self.name,
                    &value,
                    &skin.measures.values,
                    &skin.ini,
                    &resolver,
                );
                if resolved.is_empty() {
                    continue;
                }
                if key == "fontsize" {
                    let size = crate::measure::string::parse_float(&resolved, 0.0);
                    if size.is_nan() || size <= 0.0 {
                        continue;
                    }
                }
                opts.insert(key, resolved);
            }
            (opts, resolver.take_commands())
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

fn trim_space_tab(value: &str) -> &str {
    value.trim_matches([' ', '\t'])
}

fn batch_commands(batch: &str, opts: &Options, name: &str) -> Vec<String> {
    let args = trim_space_tab(batch);
    let Some(space) = args.find(' ') else {
        return Vec::new();
    };
    let verb = &args[..space];
    if !verb.eq_ignore_ascii_case("ExecuteBatch") {
        crate::debug::push_log(
            "Warning",
            name.to_owned(),
            format!("!CommandMeasure: Unknown command: {verb}"),
        );
        return Vec::new();
    }
    let mut range = &args[space + 1..];
    if let Some(end) = range.find(' ') {
        range = &range[..end];
    }
    let range = trim_space_tab(range);
    let (start, end) = if range.is_empty() || range.eq_ignore_ascii_case("all") {
        (1, 1_000_000_000)
    } else {
        let (from, to) = if let Some(dash) = range.find('-') {
            (
                crate::measure::string::parse_int(&range[..dash], 0),
                crate::measure::string::parse_int(&range[dash + 1..], 0),
            )
        } else {
            let value = crate::measure::string::parse_int(range, 0);
            (value, value)
        };
        if from > 0 && to > 0 {
            (from, to)
        } else {
            (1, 1_000_000_000)
        }
    };
    let mut chosen = Vec::new();
    for i in start..=end {
        let name = format!("command{i}");
        let Some(value) = opts.get(&name) else {
            break;
        };
        if value.is_empty() {
            break;
        }
        chosen.push(value.clone());
    }
    chosen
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
    fn batch_selects_numbered_commands_in_order() {
        let opts = Options::from([
            ("command12".into(), "third".into()),
            ("command2".into(), "second".into()),
            ("command1".into(), "first".into()),
        ]);
        assert_eq!(
            batch_commands("ExecuteBatch 2-12", &opts, "input"),
            ["second"]
        );
        assert!(batch_commands("ExecuteBatch 8", &opts, "input").is_empty());
    }

    #[test]
    fn batch_ranges_match_rainmeter_fallbacks_and_boundaries() {
        let opts = Options::from([
            ("command1".into(), "first".into()),
            ("command2".into(), "second".into()),
            ("command3".into(), "third".into()),
        ]);
        assert_eq!(
            batch_commands("ExecuteBatch 2-3", &opts, "input"),
            ["second", "third"]
        );
        assert_eq!(
            batch_commands("ExecuteBatch (1+1)-3", &opts, "input"),
            ["second", "third"]
        );
        assert_eq!(
            batch_commands("ExecuteBatch 2-3 ignored", &opts, "input"),
            ["second", "third"]
        );
        assert!(batch_commands("ExecuteBatch 3-2", &opts, "input").is_empty());
        for range in ["0-2", "2-0", "abc", "(3-2)"] {
            assert_eq!(
                batch_commands(&format!("ExecuteBatch {range}"), &opts, "input"),
                ["first", "second", "third"],
                "{range}"
            );
        }
        assert_eq!(
            batch_commands("ExecuteBatch   2-3", &opts, "input"),
            ["first", "second", "third"]
        );
        assert!(batch_commands("Unknown 2-3", &opts, "input").is_empty());
        assert!(
            crate::debug::test_log_messages()
                .iter()
                .any(|message| message == "!CommandMeasure: Unknown command: Unknown")
        );
    }
}
