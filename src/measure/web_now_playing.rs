mod server;
#[cfg(test)]
mod tests;
use crate::ini::{Ini, Options};
use anyhow::{Context, Result, bail};
use server::Hub;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const FIELDS: [&str; 26] = [
    "port",
    "name",
    "title",
    "artist",
    "album",
    "coversrc",
    "state",
    "position",
    "duration",
    "volume",
    "rating",
    "repeat",
    "shuffle",
    "ratingsystem",
    "availablerepeat",
    "cansetstate",
    "canskipprevious",
    "canskipnext",
    "cansetposition",
    "cansetvolume",
    "cansetrating",
    "cansetrepeat",
    "cansetshuffle",
    "createdat",
    "updatedat",
    "activeat",
];

struct Player {
    fields: [String; FIELDS.len()],
    cover: Option<Arc<tempfile::TempPath>>,
}

impl Default for Player {
    fn default() -> Self {
        let mut fields = std::array::from_fn(|_| String::new());
        for (index, value) in [(6, "2"), (9, "100"), (11, "1"), (14, "1")] {
            fields[index] = value.into();
        }
        Self {
            fields,
            cover: None,
        }
    }
}

impl Player {
    fn update(&mut self, data: &str, mut next_cover: impl FnMut() -> Option<tempfile::TempPath>) {
        let mut chars = data.chars().peekable();
        for (index, field) in self.fields.iter_mut().enumerate() {
            if chars.peek().is_none() {
                break;
            }
            let mut value = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '|' => break,
                    '\\' if chars.peek() == Some(&'|') => {
                        chars.next();
                        value.push('|');
                    }
                    _ => value.push(c),
                }
            }
            if !value.is_empty() {
                if value.starts_with('\u{1}') {
                    value.clear();
                }
                if index == 5 {
                    let image = next_cover();
                    if value.is_empty() {
                        self.cover = None;
                    } else if image.is_some() || *field != value {
                        self.cover = image.map(Arc::new);
                    }
                }
                *field = value;
            }
        }
    }

    fn number(&self, index: usize) -> i64 {
        self.fields[index]
            .split('.')
            .next()
            .unwrap_or_default()
            .parse::<i64>()
            .unwrap_or_default()
            .max(0)
    }

    fn priority(&self) -> (bool, bool, i64) {
        let playing = self.number(6) == 0;
        (playing && self.number(9) > 0, playing, self.number(25))
    }

    fn progress(&self) -> f64 {
        if self.number(8) == 0 {
            100.
        } else {
            100. * self.number(7) as f64 / self.number(8) as f64
        }
    }

    fn event(&self, action: &str) -> Result<(usize, i64)> {
        let action = action.trim().to_ascii_lowercase();
        let (verb, arg) = action.split_once(' ').unwrap_or((&action, ""));
        let arg = arg.trim();
        let adjust = |current: f64, max: f64| -> Result<i64> {
            let value = crate::formula::number(arg)?;
            let base = if arg.starts_with(['+', '-']) {
                current
            } else {
                0.
            };
            Ok((base + value).clamp(0., max) as i64)
        };
        Ok(match verb {
            "playpause" | "togglestate" => (0, i64::from(self.number(6) == 0)),
            "play" => (0, 0),
            "pause" => (0, 1),
            "stop" => (0, 2),
            "setstate" => (
                0,
                match arg {
                    "playing" => 0,
                    "paused" => 1,
                    "stopped" => 2,
                    _ => bail!("invalid WebNowPlaying state"),
                },
            ),
            "previous" | "skipprevious" => (1, 0),
            "next" | "skipnext" => (2, 0),
            "setposition" => (
                3,
                (self.number(8) as f64 * adjust(self.progress(), 100.)? as f64 / 100.).round()
                    as i64,
            ),
            "setvolume" => (4, adjust(self.number(9) as f64, 100.)?),
            "setrating" => (5, adjust(self.number(10) as f64, 5.)?),
            "togglethumbsup" => (5, if self.number(10) == 5 { 0 } else { 5 }),
            "togglethumbsdown" => (5, if self.number(10) == 1 { 0 } else { 1 }),
            "repeat" | "togglerepeat" | "togglerepeatmode" => {
                let mut mode = self.number(11);
                for _ in 0..3 {
                    mode = match mode {
                        1 => 2,
                        2 => 4,
                        _ => 1,
                    };
                    if mode & self.number(14) != 0 {
                        break;
                    }
                }
                (6, mode)
            }
            "setrepeat" => (
                6,
                match arg {
                    "none" => 1,
                    "all" => 2,
                    "one" => 4,
                    _ => bail!("invalid WebNowPlaying repeat mode"),
                },
            ),
            "shuffle" | "toggleshuffle" | "toggleshuffleactive" => {
                (7, i64::from(self.number(12) == 0))
            }
            "setshuffle" => (
                7,
                match arg {
                    "1" | "true" | "on" => 1,
                    "0" | "false" | "off" => 0,
                    _ => bail!("invalid WebNowPlaying shuffle"),
                },
            ),
            _ => bail!("unsupported WebNowPlaying command {verb}"),
        })
    }
}

#[derive(Clone, Default)]
pub(super) struct Access(Arc<std::sync::Mutex<Option<Arc<Hub>>>>);

impl Access {
    pub fn custom_function(&self, function: &str, args: &[String]) -> Option<String> {
        let hub = self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        let state = hub.as_ref().map(|hub| hub.lock());
        match function.to_ascii_lowercase().as_str() {
            "getplayerids" => Some(
                state
                    .iter()
                    .flat_map(|s| s.players.iter())
                    .map(|(id, session)| format!("{id} {}\n", session.player.fields[1]))
                    .collect(),
            ),
            "getnextplayerid" | "getpreviousplayerid" => {
                let next = function.eq_ignore_ascii_case("getnextplayerid");
                let id = state
                    .as_ref()
                    .and_then(|s| s.adjacent_id(args.first()?, next));
                Some(id.map_or_else(|| "active".into(), |id| id.to_string()))
            }
            _ => None,
        }
    }
}

pub(super) struct Measure {
    kind: &'static str,
    id: Option<usize>,
    default_cover: String,
    cover_path: Option<PathBuf>,
    last_export: Option<(PathBuf, bool)>,
    pub access: Access,
}

impl Measure {
    pub fn parse(opts: &Options) -> Option<Self> {
        let raw = opts
            .get("playertype")
            .map_or("status", String::as_str)
            .to_ascii_lowercase();
        let kind = match raw.as_str() {
            "player" => "name",
            "progress" | "positionpercent" => "positionpercent",
            "status" => "status",
            "playercount" => "playercount",
            "cover" => "cover",
            "remaining" => "remaining",
            "platform" => "platform",
            "iswebbrowser" => "iswebbrowser",
            "coverwebaddress" => "coversrc",
            "supportsplaypause" => "cansetstate",
            "supportsskipprevious" => "canskipprevious",
            "supportsskipnext" => "canskipnext",
            "supportssetposition" => "cansetposition",
            "supportssetvolume" => "cansetvolume",
            "supportstogglerepeatmode" => "cansetrepeat",
            "supportstoggleshuffleactive" => "cansetshuffle",
            "supportssetrating" => "cansetrating",
            "ratinfsystem" => "ratingsystem",
            _ => FIELDS.iter().skip(1).copied().find(|&field| field == raw)?,
        };
        Some(Self {
            kind,
            id: opts.get("playerid").and_then(|v| v.parse().ok()),
            default_cover: opts.get("defaultpath").cloned().unwrap_or_default(),
            cover_path: opts
                .get("coverpath")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from),
            last_export: None,
            access: Access::default(),
        })
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.access = previous.access.clone();
        if self.cover_path == previous.cover_path {
            self.last_export = previous.last_export.take();
        }
    }

    fn service(&self, allowed: bool) -> Option<Arc<Hub>> {
        let mut hub = self
            .access
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if !allowed {
            *hub = None;
            return None;
        }
        Some(hub.get_or_insert_with(Hub::shared).clone())
    }

    fn cover_name(&mut self, ini: &Ini, write: bool, source: Option<&Path>) -> String {
        let dir = Path::new(ini.variable("currentpath").unwrap_or_default());
        let Some(source) = source else {
            self.last_export = None;
            return if self.default_cover.is_empty() {
                String::new()
            } else {
                dir.join(&self.default_cover).display().to_string()
            };
        };
        if write && let Some(name) = &self.cover_path {
            let display = dir.join(name);
            if let Some((last, saved)) = &self.last_export
                && last == source
            {
                if !saved {
                    return source.display().to_string();
                }
                if display.is_file() {
                    return display.display().to_string();
                }
            }
            let result = export_cover(ini, source, name);
            self.last_export = Some((source.to_owned(), result.is_ok()));
            match result {
                Ok(()) => return display.display().to_string(),
                Err(error) => crate::debug::push_log(
                    "Warning",
                    "WebNowPlaying",
                    format!("CoverPath: {error:#}"),
                ),
            }
        }
        source.display().to_string()
    }

    pub fn read(
        &mut self,
        allowed: bool,
        ini: &Ini,
        write: bool,
        text: &mut Option<String>,
    ) -> (f64, f64) {
        let hub = self.service(allowed);
        let state = hub.as_ref().map(|hub| hub.lock());
        let selected = state.as_ref().and_then(|state| state.select(self.id));
        let empty = Player::default();
        let player = selected.map_or(&empty, |session| &session.player);
        let max = if matches!(self.kind, "positionpercent" | "volume") {
            100.
        } else {
            1.
        };
        let number = match self.kind {
            "status" | "iswebbrowser" => f64::from(selected.is_some()),
            "playercount" => state
                .as_ref()
                .map_or(0., |state| state.players.len() as f64),
            "positionpercent" => player.progress(),
            "state" => match player.number(6) {
                0 => 1.,
                1 => 2.,
                _ => 0.,
            },
            "repeat" => match player.number(11) {
                4 => 1.,
                2 => 2.,
                _ => 0.,
            },
            "platform" => {
                *text = Some(if selected.is_some() { "Web" } else { "None" }.into());
                f64::from(selected.is_some())
            }
            "cover" => {
                let cover = player.cover.clone();
                drop(state);
                *text =
                    Some(self.cover_name(ini, write, cover.as_deref().map(|path| path.as_ref())));
                0.
            }
            "position" | "duration" | "remaining" => {
                let seconds = match self.kind {
                    "position" => player.number(7),
                    "duration" => player.number(8),
                    _ => (player.number(8) - player.number(7)).max(0),
                };
                *text = Some(if seconds >= 3600 {
                    format!(
                        "{:02}:{:02}:{:02}",
                        seconds / 3600,
                        seconds / 60 % 60,
                        seconds % 60
                    )
                } else {
                    format!("{:02}:{:02}", seconds / 60, seconds % 60)
                });
                seconds as f64
            }
            kind => {
                let index = FIELDS.iter().position(|&field| field == kind).unwrap();
                if index <= 5 {
                    *text = Some(player.fields[index].clone());
                    0.
                } else {
                    player.number(index) as f64
                }
            }
        };
        (number, max)
    }

    pub fn command(&mut self, action: &str, allowed: bool) -> Result<()> {
        let Some(hub) = self.service(allowed) else {
            return Ok(());
        };
        let mut state = hub.lock();
        let Some(id) = self.id.or_else(|| state.active_id()) else {
            return Ok(());
        };
        let Some(session) = state.players.get_mut(&id) else {
            return Ok(());
        };
        let (event, value) = session.player.event(action)?;
        session.send(event, value).context("WebNowPlaying command")
    }
}

fn export_cover(ini: &Ini, source: &Path, name: &Path) -> Result<()> {
    let format = image::ImageFormat::from_path(name)?;
    anyhow::ensure!(
        matches!(
            format,
            image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::WebP
                | image::ImageFormat::Bmp
        ),
        "unsupported artwork format"
    );
    let path = crate::persist::destination(ini, name, false)?;
    crate::persist::replace(&path, &std::fs::read(source)?)
}
