mod reference;
use crate::{
    ini::{Ini, Options},
    measure::Readings,
};
use anyhow::{Context, Result, ensure};
pub use reference::{expand, expand_input};

pub struct Section {
    pub name: String,
    pub options: Options,
    pub schedule: Schedule,
    pub dirty: bool,
    pub references_geometry: bool,
}

impl Section {
    pub fn new(ini: &Ini, name: &str, values: &Readings) -> Result<Self> {
        let (options, references_geometry) = resolved(ini, name, values)?;
        Ok(Self {
            name: name.into(),
            schedule: Schedule::parse(&options)?,
            options,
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

#[derive(Clone)]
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
