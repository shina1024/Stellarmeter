mod reference;
use crate::{
    ini::{Ini, Options},
    measure::Readings,
};
use anyhow::{Context, Result, ensure};
pub use reference::{expand, expand_input};
use std::path::PathBuf;

pub struct Section {
    pub name: String,
    pub options: Options,
    pub schedule: Schedule,
    default_divider: i32,
    pub dirty: bool,
    pub references_geometry: bool,
}

impl Section {
    pub fn new(ini: &Ini, name: &str, values: &Readings) -> Result<Self> {
        let (options, references_geometry) = resolved(ini, name, values)?;
        let default_divider = default_update_divider(ini)?;
        Ok(Self {
            name: name.into(),
            schedule: Schedule::parse_with_default(&options, default_divider)?,
            options,
            default_divider,
            dirty: false,
            references_geometry,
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
        let (options, references_geometry) = resolved(ini, &self.name, values)?;
        self.references_geometry = references_geometry;
        if self.options == options {
            self.dirty = false;
            return Ok(None);
        }
        let parsed = parse(&options).with_context(|| format!("[{}]", self.name))?;
        let mut schedule = Schedule::parse_with_default(&options, self.default_divider)?;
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
                .is_some_and(|groups| group_matches(groups, group)),
            Target::Path(_) => false,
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

    pub fn advance(&mut self, skipped: u64) {
        self.schedule.advance(skipped);
    }
}

pub fn group_matches(groups: &str, selector: &str) -> bool {
    let members = groups.split('|').map(str::trim).collect::<Vec<_>>();
    let selector = selector.trim();
    let mut mode = None;
    let mut matches = false;
    let mut first = true;
    let mut start = 0;
    for (index, delimiter) in selector
        .char_indices()
        .chain(std::iter::once((selector.len(), '\0')))
    {
        if delimiter != '&' && delimiter != '|' && delimiter != '\0' {
            continue;
        }
        if delimiter != '\0' {
            if mode.is_some_and(|mode| mode != delimiter) {
                return false;
            }
            mode = Some(delimiter);
        }
        let token = selector[start..index].trim();
        let belongs = !token.is_empty()
            && members
                .iter()
                .any(|member| member.eq_ignore_ascii_case(token));
        if first {
            matches = belongs;
            first = false;
        } else {
            matches = if mode == Some('&') {
                matches && belongs
            } else {
                matches || belongs
            };
        }
        if delimiter == '\0' {
            return matches;
        }
        start = index + delimiter.len_utf8();
    }
    false
}

#[derive(Clone)]
pub enum Target {
    All,
    Name(String),
    Group(String),
    Path(PathBuf),
}

pub struct Schedule {
    divider: i32,
    remaining: Option<u32>,
}

impl Schedule {
    pub fn parse_with_default(opts: &Options, default_divider: i32) -> Result<Self> {
        let divider = opts
            .get("updatedivider")
            .map_or(Ok(default_divider), |v| v.parse())?;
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

    pub fn advance(&mut self, skipped: u64) {
        if self.divider > 0
            && let Some(remaining) = self.remaining
        {
            let divider = self.divider as u64;
            self.remaining = Some(((remaining as u64 + skipped % divider) % divider) as u32);
        }
    }
}

fn default_update_divider(ini: &Ini) -> Result<i32> {
    let Some(raw) = ini
        .section("rainmeter")
        .ok()
        .and_then(|options| options.get("defaultupdatedivider"))
    else {
        return Ok(1);
    };
    let divider: i32 = ini
        .expand(raw, "rainmeter")?
        .parse()
        .context("DefaultUpdateDivider")?;
    ensure!(divider != 0, "DefaultUpdateDivider must be nonzero");
    Ok(divider)
}

fn resolved(ini: &Ini, name: &str, values: &Readings) -> Result<(Options, bool)> {
    let mut geometry = false;
    let mut options = ini.resolve(name)?;
    let kind = crate::measure::measure_type(&options).ok();
    let parent_key = if options.contains_key("folder") || options.contains_key("path") {
        match kind.as_deref() {
            Some("folderinfo") => "folder",
            Some("fileview") => "path",
            _ => "url",
        }
    } else {
        "url"
    };
    let nowplaying = kind.as_deref() == Some("nowplaying");
    for (key, value) in &mut options {
        if (key == parent_key || (nowplaying && key == "playername"))
            && value.starts_with('[')
            && !value.starts_with("[&")
        {
            continue;
        }
        if !key.starts_with("command")
            && key != "buttoncommand"
            && !key
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .ends_with("action")
            && value.contains('[')
        {
            *value = reference::expand_option(value, values, ini, &mut geometry);
        }
    }
    Ok((options, geometry))
}

#[cfg(test)]
mod tests {
    use super::group_matches;

    #[test]
    fn group_selectors_support_any_and_all_membership() {
        assert!(group_matches("First|Second", "second"));
        assert!(group_matches("First|Second", "First | Third"));
        assert!(!group_matches("First|Second", "First&Third"));
        assert!(group_matches("First|Second|Third", "First & third"));
        assert!(!group_matches("First|Second|Third", "First|Second&Third"));
        assert!(!group_matches("First|Second", "First&&Second"));
        assert!(group_matches("First|Second", "First|"));
        assert!(!group_matches("", "First"));
        assert!(!group_matches("First", ""));
    }
}
