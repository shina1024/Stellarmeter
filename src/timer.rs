mod runner;
#[cfg(test)]
mod tests;

use crate::section::Section;
pub use runner::Timers;
use std::time::Duration;

pub enum Request {
    After {
        section: String,
        delay: Duration,
        action: String,
        input: crate::bang::Input,
    },
    Execute {
        list: List,
        steps: Vec<Step>,
        quiet: bool,
    },
    Stop(List),
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
pub struct List {
    name: String,
    index: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Wait(Duration),
    Inline(String),
    Run {
        key: String,
        interval: Duration,
        count: u32,
    },
}

fn prefix<'a>(value: &'a str, prefix: &str) -> Option<&'a str> {
    value
        .get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &value[prefix.len()..])
}

fn parse_ulong(raw: &str) -> u32 {
    let raw = raw.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, raw) = if let Some(rest) = raw.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix('+') {
        (false, rest)
    } else {
        (false, raw)
    };
    let mut value = 0u64;
    let mut digits = false;
    for byte in raw.bytes().take_while(u8::is_ascii_digit) {
        digits = true;
        value = value
            .saturating_mul(10)
            .saturating_add(u64::from(byte - b'0'));
        if value > u64::from(u32::MAX) {
            return u32::MAX;
        }
    }
    if !digits {
        return 0;
    }
    if negative {
        0u32.wrapping_sub(value as u32)
    } else {
        value as u32
    }
}

fn parse_int(raw: &str) -> i32 {
    let raw = raw.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (negative, raw) = if let Some(rest) = raw.strip_prefix('-') {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix('+') {
        (false, rest)
    } else {
        (false, raw)
    };
    let mut value = 0i64;
    let mut digits = false;
    for byte in raw.bytes().take_while(u8::is_ascii_digit) {
        digits = true;
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
        if value > i64::from(i32::MAX) + 1 {
            return 0;
        }
    }
    if !digits {
        return 0;
    }
    let value = if negative { -value } else { value };
    i32::try_from(value).unwrap_or(0)
}

fn wait(raw: &str) -> Duration {
    Duration::from_millis(u64::from(parse_ulong(raw)))
}

fn list_count(section: &Section) -> u32 {
    let mut count = 0;
    loop {
        let key = format!("actionlist{}", count + 1);
        if section
            .options
            .get(&key)
            .is_some_and(|value| !value.is_empty())
        {
            count += 1;
        } else {
            return count;
        }
    }
}

fn steps(actions: &str, section: &Section) -> Vec<Step> {
    let tokens: Vec<_> = actions
        .split('|')
        .map(str::trim)
        .filter(|raw| !raw.is_empty())
        .collect();
    let mut result = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        if let Some(args) = prefix(token, "repeat ") {
            let mut parts = args.splitn(3, ',');
            let name = parts.next().unwrap_or("").trim();
            let pause = parts.next().unwrap_or("").trim();
            let count = parts.next().unwrap_or("").trim();
            if !name.is_empty() && !pause.is_empty() && !count.is_empty() {
                let count = parse_int(count);
                if i64::from(count) * 2 - 1 <= 0 {
                    index += 2;
                    continue;
                }
                result.push(Step::Run {
                    key: name.to_ascii_lowercase(),
                    interval: wait(pause),
                    count: count as u32,
                });
                index += 1;
                continue;
            }
        } else if let Some(args) = prefix(token, "wait ") {
            result.push(Step::Wait(wait(args)));
            index += 1;
            continue;
        } else {
            let key = token.to_ascii_lowercase();
            if section.options.contains_key(&key) {
                result.push(Step::Run {
                    key,
                    interval: Duration::ZERO,
                    count: 1,
                });
            }
        }
        index += 1;
    }
    result
}

pub fn command(section: &Section, value: &str) -> Option<Request> {
    let (execute, index) = if let Some(args) = prefix(value, "execute") {
        (true, parse_int(args))
    } else if let Some(args) = prefix(value, "stop") {
        (false, parse_int(args))
    } else {
        let message = format!("Unknown command: {value}");
        crate::debug::push_log("Error", section.name.clone(), message.clone());
        eprintln!("[{}] {message}", section.name);
        return None;
    };
    let quiet = section.enabled("ignorewarnings");
    if index <= 0 || index as u32 > list_count(section) {
        if !quiet {
            let message = format!("Invalid index '{index}'");
            crate::debug::push_log("Warning", section.name.clone(), message.clone());
            eprintln!("[{}] {message}", section.name);
        }
        return None;
    }
    let list = List {
        name: section.name.clone(),
        index: index as u32,
    };
    if !execute {
        return Some(Request::Stop(list));
    }
    let actions = section.options.get(&format!("actionlist{index}"))?;
    Some(Request::Execute {
        list,
        steps: steps(actions, section),
        quiet,
    })
}
