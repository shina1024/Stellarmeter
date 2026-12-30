mod reference;
use crate::{
    ini::{Ini, Options},
    measure::Readings,
};
use anyhow::{Context, Result};
#[cfg(test)]
pub use reference::expand;
pub use reference::{CustomResolver, expand_custom_in, expand_in, expand_input_with};
use std::path::PathBuf;

pub struct Section {
    pub name: String,
    pub options: Options,
    pub schedule: Schedule,
    default_divider: i32,
    pub dirty: bool,
    pub references_geometry: bool,
}

pub(crate) fn enabled(options: &Options, key: &str) -> bool {
    enabled_or(options, key, false)
}

pub(crate) fn enabled_or(options: &Options, key: &str, default: bool) -> bool {
    enabled_value(options.get(key).map(String::as_str), default)
}

pub(crate) fn enabled_value(raw: Option<&str>, default: bool) -> bool {
    raw.map_or(default, |raw| {
        crate::measure::string::read_int(raw, i32::from(u8::from(default))) != 0
    })
}

impl Section {
    #[cfg(test)]
    pub fn new(ini: &Ini, name: &str, values: &Readings) -> Result<Self> {
        Self::new_with_custom(ini, name, values, None)
    }

    pub fn new_with_custom(
        ini: &Ini,
        name: &str,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
    ) -> Result<Self> {
        let (options, references_geometry) = resolved(ini, name, values, custom, None)?;
        let default_divider = default_update_divider(ini)?;
        let pending_matrix = options
            .get("transformationmatrix")
            .is_some_and(|s| s == "0");
        Ok(Self {
            name: name.into(),
            schedule: Schedule::parse_with_default(&options, default_divider)?,
            options,
            default_divider,
            dirty: pending_matrix,
            references_geometry,
        })
    }

    pub fn update<T>(
        &mut self,
        ini: &Ini,
        values: &Readings,
        custom: Option<&dyn CustomResolver>,
        parse: impl FnOnce(&Options) -> Result<T>,
    ) -> Result<Option<T>> {
        if !self.dirty && !self.enabled("dynamicvariables") {
            return Ok(None);
        }
        let plugin = self
            .options
            .get("measure")
            .filter(|kind| kind.eq_ignore_ascii_case("plugin"))
            .and_then(|_| self.options.get("plugin").map(String::as_str));
        let (options, references_geometry) = resolved(ini, &self.name, values, custom, plugin)?;
        self.references_geometry = references_geometry;
        if self.options == options {
            self.dirty = false;
            return Ok(None);
        }
        let parsed = parse(&options).with_context(|| format!("[{}]", self.name))?;
        let mut schedule = Schedule::parse_with_default(&options, self.default_divider)?;
        if schedule.divider == self.schedule.divider {
            schedule.remaining = self.schedule.remaining;
        } else {
            schedule.force_ready();
        }
        self.schedule = schedule;
        self.options = options;
        self.dirty = false;
        Ok(Some(parsed))
    }

    pub fn enabled(&self, key: &str) -> bool {
        enabled(&self.options, key)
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

    pub fn ready(&self) -> bool {
        self.schedule.ready()
    }

    pub fn force_ready(&mut self) {
        self.schedule.force_ready();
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
            .map_or(default_divider, |v| update_divider(v, default_divider));
        Ok(Self {
            divider,
            remaining: Some(0),
        })
    }

    fn reset(&mut self) {
        self.remaining = u32::try_from(self.divider).ok().map(|n| n - 1);
    }

    pub fn ready(&self) -> bool {
        self.remaining == Some(0)
    }

    pub fn force_ready(&mut self) {
        if self.remaining.is_some() {
            self.remaining = Some(0);
        }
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
            self.remaining = Some(u64::from(remaining).saturating_sub(skipped) as u32);
        }
    }
}

fn update_divider(raw: &str, default: i32) -> i32 {
    let divider = crate::measure::string::read_int(raw, default);
    if divider == 0 { 1 } else { divider }
}

fn default_update_divider(ini: &Ini) -> Result<i32> {
    let Some(raw) = ini
        .section("rainmeter")
        .ok()
        .and_then(|options| options.get("defaultupdatedivider"))
    else {
        return Ok(1);
    };
    Ok(update_divider(&ini.expand(raw, "rainmeter")?, 1))
}

fn resolved(
    ini: &Ini,
    name: &str,
    values: &Readings,
    custom: Option<&dyn CustomResolver>,
    loaded_plugin: Option<&str>,
) -> Result<(Options, bool)> {
    let mut geometry = false;
    let mut options = ini.resolve(name)?;
    if let Some(plugin) = loaded_plugin {
        options.insert("plugin".into(), plugin.to_owned());
    }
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
    let chameleon = kind.as_deref() == Some("plugin")
        && options
            .get("plugin")
            .is_some_and(|p| crate::measure::plugin_name(p) == "chameleon");
    let shape = options
        .get("meter")
        .is_some_and(|v| v.eq_ignore_ascii_case("shape"));
    let dimensions = ["w", "h", "padding"];
    let size = if shape {
        for key in dimensions {
            if let Some(value) = options.get_mut(key).filter(|v| v.contains('[')) {
                *value = reference::expand_option_with(
                    name,
                    value,
                    values,
                    ini,
                    &mut geometry,
                    custom,
                    None,
                );
            }
        }
        let [left, top, right, bottom] = crate::meter::padding(&options)?;
        let dimension = |key: &str, inset: i32| -> i32 {
            options
                .get(key)
                .map_or(0, |raw| crate::measure::string::read_int(raw, 0))
                .saturating_add(inset)
        };
        Some([dimension("w", left + right), dimension("h", top + bottom)])
    } else {
        None
    };
    for (key, value) in &mut options {
        if (shape && dimensions.contains(&key.as_str()))
            || (chameleon && key == "path")
            || (loaded_plugin.is_some() && key == "plugin")
        {
            continue;
        }
        if kind.as_deref() == Some("webparser") && key == "url" {
            if reference::contains_keyed(value) {
                *value = reference::expand_keyed_option_with(
                    name,
                    value,
                    values,
                    ini,
                    &mut geometry,
                    custom,
                    size,
                );
            }
            continue;
        }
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
            *value = reference::expand_option_with(
                name,
                value,
                values,
                ini,
                &mut geometry,
                custom,
                size,
            );
        }
    }
    Ok((options, geometry))
}

pub(crate) fn resolve_with_custom(
    ini: &Ini,
    name: &str,
    values: &Readings,
    custom: Option<&dyn CustomResolver>,
) -> Result<Options> {
    Ok(resolved(ini, name, values, custom, None)?.0)
}

#[cfg(test)]
mod tests {
    use super::{Schedule, enabled_or, group_matches, update_divider};
    use crate::ini::Options;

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

    #[test]
    fn update_divider_fallbacks_match_rainmeter_read_int() -> anyhow::Result<()> {
        assert_eq!(update_divider("abc", 3), 1);
        assert_eq!(update_divider("2147483648", 3), 3);
        assert_eq!(update_divider("2.9", 3), 2);
        assert_eq!(update_divider("0", 3), 1);
        assert_eq!(update_divider("-1", 3), -1);
        let schedule = Schedule::parse_with_default(
            &Options::from([("updatedivider".into(), "2147483648".into())]),
            4,
        )?;
        assert_eq!(schedule.divider, 4);
        Ok(())
    }

    #[test]
    fn enabled_or_matches_rainmeter_read_bool() {
        let read = |raw: &str, default| {
            enabled_or(
                &Options::from([("flag".into(), raw.into())]),
                "flag",
                default,
            )
        };
        assert!(read("", true));
        assert!(!read("", false));
        assert!(!read("True", true));
        assert!(!read("abc", true));
        assert!(read("1", false));
        assert!(read("2abc", false));
        assert!(read("(1+1)", false));
        assert!(!read(" (1+1)", true));
        assert!(read("2147483648", true));
        assert!(!read("2147483648", false));
        assert!(read("(-1)", false));
    }
}
