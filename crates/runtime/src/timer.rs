use crate::Input;
use std::time::Duration;
use stellarmeter_core::ini::Options;

pub enum Request {
    After {
        section: String,
        delay: Duration,
        action: String,
        input: Input,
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
    pub name: String,
    pub index: u32,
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

#[derive(Debug, PartialEq, Eq)]
pub enum Event<'a> {
    Wait(Duration),
    Inline(&'a str),
    Lookup(&'a str),
}

pub fn events(steps: &[Step]) -> impl Iterator<Item = Event<'_>> {
    steps.iter().flat_map(|step| {
        let count = match step {
            Step::Run { count, .. } => *count,
            _ => 1,
        };
        (0..count).flat_map(move |index| {
            let (pause, event) = match step {
                Step::Wait(delay) => (None, Event::Wait(*delay)),
                Step::Inline(action) => (None, Event::Inline(action)),
                Step::Run { key, interval, .. } => (
                    (index > 0).then_some(Event::Wait(*interval)),
                    Event::Lookup(key),
                ),
            };
            pause.into_iter().chain([event])
        })
    })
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

fn list_count(options: &Options) -> u32 {
    let mut count = 0;
    loop {
        let key = format!("actionlist{}", count + 1);
        if options.get(&key).is_some_and(|value| !value.is_empty()) {
            count += 1;
        } else {
            return count;
        }
    }
}

pub fn steps(actions: &str, options: &Options) -> Vec<Step> {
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
            if options.contains_key(&key) {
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

#[derive(Debug, PartialEq, Eq)]
pub enum CommandError {
    Unknown,
    InvalidIndex(i32),
}

pub fn command(
    name: &str,
    options: &Options,
    quiet: bool,
    value: &str,
) -> Result<Request, CommandError> {
    let (execute, index) = if let Some(args) = prefix(value, "execute") {
        (true, parse_int(args))
    } else if let Some(args) = prefix(value, "stop") {
        (false, parse_int(args))
    } else {
        return Err(CommandError::Unknown);
    };
    if index <= 0 || index as u32 > list_count(options) {
        return Err(CommandError::InvalidIndex(index));
    }
    let list = List {
        name: name.to_owned(),
        index: index as u32,
    };
    if !execute {
        return Ok(Request::Stop(list));
    }
    let actions = &options[&format!("actionlist{index}")];
    Ok(Request::Execute {
        list,
        steps: steps(actions, options),
        quiet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_prefixes_match_windows_timer_options() {
        assert_eq!(parse_ulong("4+4"), 4);
        assert_eq!(parse_ulong("abc"), 0);
        assert_eq!(parse_ulong("-1"), u32::MAX);
        assert_eq!(parse_ulong("+5"), 5);
        assert_eq!(parse_int("2abc"), 2);
        assert_eq!(parse_int("x"), 0);
        assert_eq!(parse_int("-1"), -1);
    }

    #[test]
    fn waits_only_between_repetitions_and_preserves_zero_delay_yields() {
        let steps = [
            Step::Run {
                key: "add".into(),
                interval: Duration::ZERO,
                count: 2,
            },
            Step::Wait(Duration::from_millis(7)),
            Step::Inline("!Update".into()),
        ];
        assert_eq!(
            events(&steps).collect::<Vec<_>>(),
            [
                Event::Lookup("add"),
                Event::Wait(Duration::ZERO),
                Event::Lookup("add"),
                Event::Wait(Duration::from_millis(7)),
                Event::Inline("!Update"),
            ]
        );
    }

    #[test]
    fn lists_stop_at_the_first_gap_and_repeats_stay_lazy() {
        let options = Options::from([
            ("actionlist1".into(), "Repeat Add, 5, 2147483647".into()),
            ("actionlist3".into(), "Wait 10".into()),
        ]);
        assert!(matches!(
            command("timer", &options, false, "Stop 3"),
            Err(CommandError::InvalidIndex(3))
        ));
        let Ok(Request::Execute { steps, .. }) = command("timer", &options, false, "Execute 1")
        else {
            panic!("expected execute")
        };
        assert!(matches!(
            &steps[..],
            [Step::Run {
                count: 2147483647,
                ..
            }]
        ));
    }
}
