use crate::pattern::Pattern;
use crate::{
    formula::{Formula, number},
    ini::Options,
    measure::Readings,
    section::Section,
};
use anyhow::{Context, Result};

enum Test {
    Equal(i64),
    Above(f64),
    Below(f64),
    Formula(String, Result<Formula>),
    Match(Pattern),
}

struct Rule {
    test: Test,
    positive: String,
    negative: Option<String>,
    repeat: bool,
    previous: Option<bool>,
    failure: Option<String>,
}

#[derive(Default)]
pub struct Events {
    seen: bool,
    rules: Vec<Rule>,
}

impl Events {
    pub fn parse(options: &Options) -> Result<Self> {
        let mut rules = Vec::new();
        for kind in ["equal", "above", "below"] {
            let action = format!("if{kind}action");
            if !options.contains_key(&action) {
                continue;
            }
            let value = options
                .get(&format!("if{kind}value"))
                .map_or(Ok(0.), |v| number(v))?;
            let test = match kind {
                "equal" => Test::Equal(value as i64),
                "above" => Test::Above(value),
                _ => Test::Below(value),
            };
            rules.push(Rule {
                test,
                positive: action,
                negative: None,
                repeat: false,
                previous: None,
                failure: None,
            });
        }
        for (prefix, positive, negative) in [
            ("ifcondition", "iftrueaction", "iffalseaction"),
            ("ifmatch", "ifmatchaction", "ifnotmatchaction"),
        ] {
            let repeat = crate::section::enabled(options, &format!("{prefix}mode"));
            for n in 1..=options.len() {
                let suffix = if n == 1 { String::new() } else { n.to_string() };
                let key = format!("{prefix}{suffix}");
                let Some(expression) = options.get(&key).filter(|s| !s.is_empty()) else {
                    break;
                };
                let test = if prefix == "ifcondition" {
                    let formula = Formula::parse(expression);
                    if !crate::section::enabled(options, "dynamicvariables")
                        && let Err(error) = formula
                    {
                        return Err(error).context(key);
                    }
                    Test::Formula(key, formula)
                } else {
                    Test::Match(Pattern::new(expression).with_context(|| key.clone())?)
                };
                rules.push(Rule {
                    test,
                    positive: format!("{positive}{suffix}"),
                    negative: Some(format!("{negative}{suffix}")),
                    repeat,
                    previous: None,
                    failure: None,
                });
            }
        }
        Ok(Self { seen: false, rules })
    }

    pub fn inherit(&mut self, old: &Self) {
        self.seen = old.seen;
        for rule in &mut self.rules {
            if let Some(previous) = old.rules.iter().find(|r| r.positive == rule.positive) {
                rule.previous = previous.previous;
                rule.failure.clone_from(&previous.failure);
            }
        }
    }

    pub fn received(
        &mut self,
        section: &Section,
        values: &Readings,
        changed: bool,
    ) -> Result<Vec<String>> {
        let reading = &values[&section.name];
        let mut actions = Vec::new();
        let mut emit = |key: &str| {
            if let Some(command) = section.options.get(key).filter(|s| !s.is_empty()) {
                actions.push(command.clone());
            }
        };
        for rule in &mut self.rules {
            let result = match &rule.test {
                Test::Equal(x) => reading.value as i64 == *x,
                Test::Above(x) => reading.value > *x,
                Test::Below(x) => reading.value < *x,
                Test::Formula(key, formula) => {
                    let value = match formula {
                        Ok(formula) => formula.eval(&mut |name| {
                            values
                                .get(name)
                                .map(|r| r.value)
                                .with_context(|| format!("unknown measure {name}"))
                        }),
                        Err(error) => Err(anyhow::anyhow!("{error:#}")),
                    };
                    let value = match value {
                        Ok(value) => {
                            rule.failure = None;
                            value
                        }
                        Err(error) => {
                            let expression = section.options.get(key).map_or("", String::as_str);
                            let message = format!("{key}={expression}: {error:#}");
                            if rule.failure.as_ref() != Some(&message) {
                                crate::debug::push_log("Error", &section.name, &message);
                                rule.failure = Some(message);
                            }
                            continue;
                        }
                    };
                    if value != 1. && value != 0. {
                        continue;
                    }
                    value == 1.
                }
                Test::Match(regex) => match &reading.text {
                    Some(text) => regex.is_match(text)?,
                    None => regex.is_match(&reading.value.to_string())?,
                },
            };
            let transition = rule.previous.replace(result) != Some(result);
            if transition || rule.repeat {
                if result {
                    emit(&rule.positive)
                } else if let Some(negative) = &rule.negative {
                    emit(negative)
                }
            }
        }
        if changed && self.seen {
            emit("onchangeaction");
        }
        self.seen = true;
        Ok(actions)
    }
    pub fn evaluate(
        &mut self,
        section: &Section,
        values: &Readings,
        changed: bool,
    ) -> Result<Vec<String>> {
        let mut actions = self.received(section, values, changed)?;
        if let Some(action) = section
            .options
            .get("onupdateaction")
            .filter(|s| !s.is_empty())
        {
            actions.push(action.clone());
        }
        Ok(actions)
    }
}
