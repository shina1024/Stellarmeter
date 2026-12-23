mod routing;
mod textedit;
mod window;
pub use textedit::TextEdit;
pub type Input = Option<std::sync::Arc<[String]>>;
pub use routing::HostAction;
pub use window::WindowAction;

use crate::{ini::Ini, measure::Readings, section::Target};
use anyhow::{Context, Result, bail, ensure};

#[derive(Clone)]
pub enum Bang {
    Host(HostAction),
    Window(WindowAction),
    Variable(String, String),
    Write(crate::persist::Change),
    Option(Target, String, String),
    Visibility(Target, Switch),
    Move(Target, String, String),
    MeasureState(Target, &'static str, Switch),
    UpdateMeter(Target),
    UpdateMeasure(Target),
    Update,
    Delay(std::time::Duration),
    Redraw,
    Refresh,
    Close,
    Open(Vec<String>),
    Command(String, String),
    TextEdit(String, TextEdit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    On,
    Off,
    Toggle,
}

impl Switch {
    pub fn apply(&self, was: bool) -> bool {
        match self {
            Self::On => true,
            Self::Off => false,
            Self::Toggle => !was,
        }
    }
}

pub fn split(input: &str) -> Result<Vec<&str>> {
    let mut rest = input.trim();
    if !rest.starts_with('[') {
        return Ok(vec![rest]);
    }
    let mut actions = Vec::new();
    while !rest.is_empty() {
        ensure!(rest.starts_with('['), "expected '[' before {rest}");
        let mut depth = 0;
        let mut quoted = false;
        let end = rest
            .char_indices()
            .find_map(|(idx, ch)| {
                match ch {
                    '"' => quoted = !quoted,
                    '[' if !quoted => depth += 1,
                    ']' if !quoted => {
                        depth -= 1;
                        if depth == 0 {
                            return Some(idx);
                        }
                    }
                    _ => {}
                }
                None
            })
            .context("missing ']' or closing quote")?;
        actions.push(rest[1..end].trim());
        rest = rest[end + 1..].trim_start();
    }
    Ok(actions)
}

fn tokens(mut rest: &str) -> Result<Vec<&str>> {
    let mut args = Vec::new();
    while !rest.is_empty() {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        if rest.starts_with('"') {
            let quote = if rest.starts_with("\"\"\"") {
                "\"\"\""
            } else {
                "\""
            };
            let (arg, tail) = rest[quote.len()..]
                .split_once(quote)
                .context("missing closing quote")?;
            args.push(arg);
            rest = tail;
        } else {
            let mut depth = 0;
            let end = rest
                .find(|c: char| {
                    match c {
                        '(' | '[' => depth += 1,
                        ')' | ']' => depth -= 1,
                        _ => {}
                    }
                    c.is_whitespace() && depth == 0
                })
                .unwrap_or(rest.len());
            args.push(&rest[..end]);
            rest = &rest[end..];
        }
    }
    Ok(args)
}

impl Bang {
    pub fn parse(command: &str, current: &str, values: &Readings, ini: &Ini) -> Result<Self> {
        let tokens = tokens(command)?;
        Self::resolve(&tokens, current, values, ini, None)
    }

    pub fn parse_input(
        command: &str,
        current: &str,
        values: &Readings,
        ini: &Ini,
        input: Option<&[String]>,
    ) -> Result<Self> {
        match input {
            None => Self::parse(command, current, values, ini),
            Some(_) => Self::resolve(&tokens(command)?, current, values, ini, input),
        }
    }

    pub fn from_tokens(
        tokens: &[&str],
        current: &str,
        values: &Readings,
        ini: &Ini,
    ) -> Result<Self> {
        Self::resolve(tokens, current, values, ini, None)
    }

    fn resolve(
        tokens: &[&str],
        current: &str,
        values: &Readings,
        ini: &Ini,
        input: Option<&[String]>,
    ) -> Result<Self> {
        let (head, raw) = tokens.split_first().context("empty action")?;
        let user = values
            .get(&current.to_ascii_lowercase())
            .and_then(|r| r.text.as_deref());
        let resolve = |token: &str| {
            let value = crate::section::expand_input(token, values, ini, input);
            if let Some(input) = user
                && value.contains("$UserInput$")
            {
                if value.starts_with("https://") || value.starts_with("http://") {
                    let encoded: String =
                        url::form_urlencoded::byte_serialize(input.as_bytes()).collect();
                    return value.replace("$UserInput$", &encoded);
                }
                return value.replace("$UserInput$", input);
            }
            value
        };
        let Some(verb) = head.strip_prefix('!') else {
            return Ok(Self::Open(tokens.iter().map(|s| resolve(s)).collect()));
        };
        let command = verb.to_ascii_lowercase();
        let command = command.strip_prefix("rainmeter").unwrap_or(&command);
        let args: Vec<_> = raw.iter().map(|s| resolve(s)).collect();
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        routing::parse(command, &args, current)
    }

    fn local(command: &str, args: &[&str], current: &str) -> Result<Self> {
        if let Some(verb) = command.strip_prefix("textedit:") {
            return textedit::parse(verb, args, current);
        }
        if window::arity(command).is_some() {
            return Ok(Self::Window(window::parse(command, args)?));
        }
        let group = command.ends_with("group");
        let name = command.strip_suffix("group").unwrap_or(command);
        let target = |s: &str| {
            if s == "*" {
                Target::All
            } else if group {
                Target::Group(s.into())
            } else {
                Target::Name(s.into())
            }
        };
        let subject = || target(args.first().copied().unwrap_or(current));
        let result = match (name, args) {
            ("commandmeasure", [name, action]) => {
                Self::Command(name.to_ascii_lowercase(), (*action).into())
            }
            ("loop:reset", [name]) => Self::Command(name.to_ascii_lowercase(), "Reset".into()),
            ("webparser:refetch", [name]) => {
                Self::Command(name.to_ascii_lowercase(), "Update".into())
            }
            ("webparser:clearresults", [name]) => {
                Self::Command(name.to_ascii_lowercase(), "Reset".into())
            }
            ("setvariable", [k, v]) if !group => {
                Self::Variable(k.to_ascii_lowercase(), (*v).into())
            }
            ("writekeyvalue", [section, key, value, file @ ..]) if !group && file.len() <= 1 => {
                Self::Write(crate::persist::Change::new(
                    section,
                    key,
                    value,
                    file.first().copied(),
                )?)
            }
            ("setoption", [s, k, v]) => {
                Self::Option(target(s), k.to_ascii_lowercase(), (*v).into())
            }
            ("setoption", [k, v]) if !group => {
                Self::Option(target(current), k.to_ascii_lowercase(), (*v).into())
            }
            ("movemeter", [x, y, s]) => Self::Move(target(s), (*x).into(), (*y).into()),
            ("movemeter", [x, y]) => Self::Move(target(current), (*x).into(), (*y).into()),
            ("showmeter" | "hidemeter" | "togglemeter", [] | [_]) => {
                let switch = match name {
                    "showmeter" => Switch::Off,
                    "hidemeter" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::Visibility(subject(), switch)
            }
            ("enablemeasure" | "disablemeasure" | "togglemeasure", [] | [_]) => {
                let switch = match name {
                    "enablemeasure" => Switch::Off,
                    "disablemeasure" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::MeasureState(subject(), "disabled", switch)
            }
            ("pausemeasure" | "unpausemeasure" | "togglepausemeasure", [] | [_]) => {
                let switch = match name {
                    "unpausemeasure" => Switch::Off,
                    "pausemeasure" => Switch::On,
                    _ => Switch::Toggle,
                };
                Self::MeasureState(subject(), "paused", switch)
            }
            ("updatemeter", [] | [_]) => Self::UpdateMeter(subject()),
            ("updatemeasure", [] | [_]) => Self::UpdateMeasure(subject()),
            ("update", []) => Self::Update,
            ("delay", [value]) => {
                let millis = crate::formula::number(value)?;
                ensure!((0.0..=u32::MAX as f64).contains(&millis), "invalid Delay");
                Self::Delay(std::time::Duration::from_millis((millis as u64).max(16)))
            }
            ("redraw", []) => Self::Redraw,
            ("refresh", []) => Self::Refresh,
            ("deactivateconfig", []) => Self::Close,
            _ => bail!("unknown bang or invalid arguments: !{command}"),
        };
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_and_nested_references_are_not_command_boundaries() -> Result<()> {
        let commands = split(
            r#"[!SetOption Label Text "quoted ] [ value"][!SetVariable N ([Count] + 1)][!SetOption Label Text ""]"#,
        )?;
        assert_eq!(commands.len(), 3);
        let values = Readings::new();
        let Bang::Option(_, _, text) = Bang::parse(commands[0], "label", &values, &Ini::default())?
        else {
            bail!("expected option")
        };
        assert_eq!(text, "quoted ] [ value");
        let Bang::Variable(_, value) = Bang::parse(commands[1], "label", &values, &Ini::default())?
        else {
            bail!("expected variable")
        };
        assert_eq!(value, "([Count] + 1)");
        let Bang::Option(_, _, empty) =
            Bang::parse(commands[2], "label", &values, &Ini::default())?
        else {
            bail!("expected option")
        };
        assert!(empty.is_empty());
        assert!(split("[!Redraw][!SetVariable n 5").is_err());
        Ok(())
    }

    #[test]
    fn user_input_is_single_argument_and_url_encoded() -> Result<()> {
        let entry = r#"東京 & "][!DeactivateConfig][x"#;
        let values = Readings::from([(
            "input".into(),
            crate::measure::Reading {
                text: Some(entry.into()),
                ..Default::default()
            },
        )]);
        let actions = split(
            r#"[!SetVariable Title "$UserInput$"]["https://example.invalid/?q=$UserInput$"]"#,
        )?;
        assert_eq!(actions.len(), 2);
        let Bang::Variable(_, text) = Bang::parse(actions[0], "input", &values, &Ini::default())?
        else {
            bail!("expected variable")
        };
        assert_eq!(text, entry);
        let Bang::Open(args) = Bang::parse(actions[1], "input", &values, &Ini::default())? else {
            bail!("expected url")
        };
        let url = url::Url::parse(&args[0])?;
        let query: Vec<_> = url.query_pairs().collect();
        assert_eq!(query.len(), 1);
        assert_eq!(query[0].1, entry);
        Ok(())
    }
}
