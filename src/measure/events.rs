use crate::pattern::Pattern;
use crate::{
    formula::{Formula, number, truncate_i64},
    ini::{Ini, Options},
    measure::Readings,
    section::Section,
};
use anyhow::{Result, bail};

enum Test {
    Equal(i64),
    Above(f64),
    Below(f64),
    Formula(String, Result<Formula>),
    Match(String, String, Result<Pattern>),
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
    pub fn parse(options: &Options, section: &str) -> Result<Self> {
        let mut rules = Vec::new();
        for kind in ["equal", "above", "below"] {
            let action = format!("if{kind}action");
            if !options.get(&action).is_some_and(|value| !value.is_empty()) {
                continue;
            }
            let value = read_float(options, &format!("if{kind}value"), section);
            let test = match kind {
                "equal" => Test::Equal(truncate_i64(value)),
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
                let positive_key = format!("{positive}{suffix}");
                let negative_key = format!("{negative}{suffix}");
                let has_positive = options.get(&positive_key).is_some_and(|s| !s.is_empty());
                let has_negative = options.get(&negative_key).is_some_and(|s| !s.is_empty());
                if !has_positive && !has_negative {
                    break;
                }
                let test = if prefix == "ifcondition" {
                    Test::Formula(key, Formula::parse(expression))
                } else {
                    Test::Match(key.clone(), expression.clone(), Pattern::new(expression))
                };
                rules.push(Rule {
                    test,
                    positive: positive_key,
                    negative: Some(negative_key),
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

    pub fn reset_state(&mut self) {
        for rule in &mut self.rules {
            match rule.test {
                Test::Formula(..) | Test::Match(..) => rule.previous = None,
                Test::Equal(value) if value != 0 => rule.previous = Some(false),
                Test::Above(value) if value <= 0. => rule.previous = Some(false),
                Test::Below(value) if value >= 0. => rule.previous = Some(false),
                _ => {}
            }
        }
    }

    pub fn received(
        &mut self,
        section: &Section,
        values: &Readings,
        changed: bool,
        ini: &Ini,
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
                Test::Equal(x) => truncate_i64(reading.value) == *x,
                Test::Above(x) => reading.value > *x,
                Test::Below(x) => reading.value < *x,
                Test::Formula(key, formula) => {
                    let value = match formula {
                        Ok(formula) => formula.eval(&mut |name| {
                            if let Some(reading) = values.get(name) {
                                return Ok(reading.value);
                            }
                            if name.starts_with('$')
                                && let Some(text) = ini.variable(name)
                                && let Some(value) = super::string::whole_number(text)
                            {
                                return Ok(value);
                            }
                            bail!("unknown measure {name}")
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
                Test::Match(key, expression, pattern) => {
                    let regex = match pattern {
                        Ok(regex) => {
                            rule.failure = None;
                            regex
                        }
                        Err(error) => {
                            let message = format!("{key}={expression}: {error:#}");
                            if rule.failure.as_ref() != Some(&message) {
                                crate::debug::push_log("Error", &section.name, &message);
                                rule.failure = Some(message);
                            }
                            continue;
                        }
                    };
                    regex.is_match(reading.text.as_deref().unwrap_or(""))?
                }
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
        ini: &Ini,
    ) -> Result<Vec<String>> {
        let mut actions = self.received(section, values, changed, ini)?;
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

fn read_float(options: &Options, key: &str, section: &str) -> f64 {
    let Some(value) = options.get(key).filter(|value| !value.is_empty()) else {
        return 0.;
    };
    if value.starts_with('(') {
        return match number(value) {
            Ok(value) => value,
            Err(error) => {
                crate::debug::push_log(
                    "Error",
                    section,
                    format!("Formula: {error:#} in key \"{key}\" in [{section}]"),
                );
                0.
            }
        };
    }
    super::string::read_float(value, 0.)
}
