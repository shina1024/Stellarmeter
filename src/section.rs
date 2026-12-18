use crate::{
    ini::{Ini, Options},
    measure::Readings,
};
use anyhow::{Context, Result, ensure};

pub struct Section {
    pub name: String,
    pub options: Options,
    pub schedule: Schedule,
    pub dirty: bool,
}

impl Section {
    pub fn new(ini: &Ini, name: &str, values: &Readings) -> Result<Self> {
        let options = resolved(ini, name, values)?;
        Ok(Self {
            name: name.into(),
            schedule: Schedule::parse(&options)?,
            options,
            dirty: false,
        })
    }

    pub fn update<T>(
        &mut self,
        ini: &Ini,
        values: &Readings,
        parse: impl FnOnce(&Options) -> Result<T>,
    ) -> Result<Option<T>> {
        if !self.dirty && !self.enabled("dynamicvariables") {
            return Ok(None);
        }
        let options = resolved(ini, &self.name, values)?;
        if self.options == options {
            self.dirty = false;
            return Ok(None);
        }
        let parsed = parse(&options).with_context(|| format!("[{}]", self.name))?;
        let mut schedule = Schedule::parse(&options)?;
        schedule.reset();
        self.schedule = schedule;
        self.options = options;
        self.dirty = false;
        Ok(Some(parsed))
    }

    pub fn enabled(&self, key: &str) -> bool {
        self.options.get(key).is_some_and(|s| s == "1")
    }

    pub fn matches(&self, target: &Target) -> bool {
        match target {
            Target::All => true,
            Target::Name(name) => self.name.eq_ignore_ascii_case(name),
            Target::Group(group) => self
                .options
                .get("group")
                .is_some_and(|s| s.split('|').any(|n| group.eq_ignore_ascii_case(n.trim()))),
        }
    }

    pub fn due(&mut self, force: Option<&Target>) -> bool {
        if let Some(target) = force {
            if !self.matches(target) {
                return false;
            }
            self.schedule.reset();
            true
        } else {
            self.schedule.due()
        }
    }
}

pub enum Target {
    All,
    Name(String),
    Group(String),
}

pub struct Schedule {
    divider: i32,
    remaining: Option<u32>,
}

impl Schedule {
    pub fn parse(opts: &Options) -> Result<Self> {
        let divider = opts.get("updatedivider").map_or(Ok(1), |v| v.parse())?;
        ensure!(divider != 0, "UpdateDivider must be nonzero");
        Ok(Self {
            divider,
            remaining: Some(0),
        })
    }

    fn reset(&mut self) {
        self.remaining = u32::try_from(self.divider).ok().map(|n| n - 1);
    }

    pub fn due(&mut self) -> bool {
        match self.remaining {
            None => false,
            Some(0) => {
                self.reset();
                true
            }
            Some(n) => {
                self.remaining = Some(n - 1);
                false
            }
        }
    }
}

fn resolved(ini: &Ini, name: &str, values: &Readings) -> Result<Options> {
    let mut options = ini.resolve(name)?;
    for (key, value) in &mut options {
        if key == "url" && value.starts_with('[') && !value.starts_with("[&") {
            continue;
        }
        if !key.starts_with("command")
            && !key
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .ends_with("action")
            && value.contains('[')
        {
            *value = expand(value, values);
        }
    }
    Ok(options)
}

pub fn expand(input: &str, values: &Readings) -> String {
    let mut rest = input;
    let mut output = String::new();
    while let Some((before, tail)) = rest.split_once('[') {
        let Some((name, after)) = tail.split_once(']') else {
            break;
        };
        output.push_str(before);
        if let Some(literal) = name.strip_prefix('*').and_then(|n| n.strip_suffix('*')) {
            output.push('[');
            output.push_str(literal);
            output.push(']');
        } else {
            let (key, modifier) = name
                .trim_start_matches('&')
                .split_once(':')
                .unwrap_or((name.trim_start_matches('&'), ""));
            if let Some(reading) = values.get(&key.to_ascii_lowercase()) {
                if modifier.eq_ignore_ascii_case("timestamp")
                    && let Some(stamp) = reading.timestamp
                {
                    output.push_str(&stamp.to_string());
                } else if modifier == "%" || modifier.eq_ignore_ascii_case("percent") {
                    output.push_str(&format!("{:.0}", reading.fraction * 100.));
                } else if let Ok(decimals) = modifier.parse::<u8>() {
                    output.push_str(&format!(
                        "{:.*}",
                        usize::from(decimals.min(32)),
                        reading.value
                    ));
                } else if let Some(text) = &reading.text {
                    output.push_str(text);
                } else {
                    output.push_str(&reading.value.to_string());
                }
            } else {
                output.push('[');
                rest = tail;
                continue;
            }
        }
        rest = after;
    }
    output.push_str(rest);
    output
}
