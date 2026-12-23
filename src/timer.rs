mod runner;
#[cfg(test)]
mod tests;

use crate::section::Section;
use anyhow::{Context, Result, bail, ensure};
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

fn wait(raw: &str) -> Result<Duration> {
    let millis = raw
        .trim()
        .parse::<u32>()
        .context("invalid ActionTimer wait")?;
    Ok(Duration::from_millis(millis.into()))
}

fn step(raw: &str, section: &Section) -> Result<Step> {
    let raw = raw.trim();
    let (verb, args) = raw.split_once(char::is_whitespace).unwrap_or((raw, ""));
    if verb.eq_ignore_ascii_case("wait") {
        return Ok(Step::Wait(wait(args)?));
    }
    let (key, interval, count) = if verb.eq_ignore_ascii_case("repeat") {
        let parts: Vec<_> = args.split(',').map(str::trim).collect();
        let [name, pause, times] = parts.as_slice() else {
            bail!("expected Repeat action, delay, count")
        };
        (*name, wait(pause)?, times.parse::<u32>()?)
    } else {
        (raw, Duration::ZERO, 1)
    };
    let key = key.to_ascii_lowercase();
    ensure!(
        section.options.contains_key(&key),
        "unknown ActionTimer action {key}"
    );
    Ok(Step::Run {
        key,
        interval,
        count,
    })
}

pub fn command(section: &Section, value: &str) -> Result<Request> {
    let (verb, index) = value
        .trim()
        .split_once(char::is_whitespace)
        .context("expected Execute N or Stop N")?;
    let index: u32 = index.trim().parse()?;
    ensure!(index > 0, "ActionTimer lists start at 1");
    let list = List {
        name: section.name.clone(),
        index,
    };
    if verb.eq_ignore_ascii_case("stop") {
        return Ok(Request::Stop(list));
    }
    ensure!(
        verb.eq_ignore_ascii_case("execute"),
        "unknown ActionTimer command {verb}"
    );
    let actions = section
        .options
        .get(&format!("actionlist{index}"))
        .with_context(|| format!("missing ActionList{index}"))?;
    let steps = actions
        .split('|')
        .filter(|raw| !raw.trim().is_empty())
        .map(|raw| step(raw, section))
        .collect::<Result<Vec<_>>>()?;
    ensure!(!steps.is_empty(), "empty ActionList{index}");
    Ok(Request::Execute {
        list,
        steps,
        quiet: section.enabled("ignorewarnings"),
    })
}
