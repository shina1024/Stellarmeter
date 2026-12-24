mod environment;
mod file;
pub(crate) use environment::lookup as environment_value;
pub(crate) use file::decode;

use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
};

pub type Options = HashMap<String, String>;

pub(crate) fn load_sections(path: &Path) -> Option<Vec<(String, Options)>> {
    let bytes = fs::read(path).ok()?;
    let sections = file::parse(&bytes).ok()?;
    Some(
        sections
            .into_iter()
            .map(|section| (section.name, section.values))
            .collect(),
    )
}

#[derive(Default)]
struct WebParserSettings {
    user_agent: Option<String>,
    proxy_server: Option<String>,
}

fn load_webparser_settings(path: &Path) -> Option<WebParserSettings> {
    let sections = file::parse(&fs::read(path).ok()?).ok()?;
    let find = |name: &str| {
        sections
            .iter()
            .find(|section| section.name == name)
            .map(|section| &section.values)
    };
    let current = find("webparser");
    let legacy = find("webparser.dll");
    let value = |key: &str| {
        current
            .and_then(|values| values.get(key))
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                legacy
                    .and_then(|values| values.get(key))
                    .filter(|value| !value.trim().is_empty())
            })
            .map(|value| value.trim().to_owned())
    };
    Some(WebParserSettings {
        user_agent: value("useragent"),
        proxy_server: value("proxyserver"),
    })
}

#[derive(Clone)]
pub struct Ini {
    pub sections: Vec<(String, Options)>,
    spellings: Options,
    builtins: Options,
    pub syntax_v2: bool,
    pub displays: crate::displays::Displays,
    pub meters: HashMap<String, [i32; 4]>,
    pub zoom: f32,
}

impl Default for Ini {
    fn default() -> Self {
        Self {
            sections: Vec::new(),
            spellings: Options::new(),
            builtins: Options::new(),
            syntax_v2: false,
            displays: Default::default(),
            meters: HashMap::new(),
            zoom: 1.0,
        }
    }
}

pub(crate) fn zoom_factor_text(zoom: f32) -> String {
    let text = format!("{zoom:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Ini {
    pub fn load(path: &Path, library: Option<&Path>) -> Result<Self> {
        let dir = path.parent().context("missing skin directory")?;
        let skins = library.unwrap_or_else(|| crate::config::library(dir));
        let root = dir
            .ancestors()
            .find(|p| p.parent() == Some(skins))
            .unwrap_or(skins);
        let folder = |path: &Path| {
            format!(
                "{}{}",
                path.display().to_string().trim_end_matches(['/', '\\']),
                std::path::MAIN_SEPARATOR
            )
        };
        let mut ini = Self {
            builtins: Options::from([
                ("@".into(), folder(&root.join("@Resources"))),
                ("currentpath".into(), folder(dir)),
                (
                    "currentfile".into(),
                    path.file_name()
                        .context("missing skin file")?
                        .to_string_lossy()
                        .into_owned(),
                ),
                (
                    "currentconfig".into(),
                    dir.strip_prefix(skins)?.to_string_lossy().into_owned(),
                ),
                ("rootconfigpath".into(), folder(root)),
                (
                    "rootconfig".into(),
                    root.strip_prefix(skins)?.to_string_lossy().into_owned(),
                ),
                ("skinspath".into(), folder(skins)),
                ("crlf".into(), "\r\n".into()),
            ]),
            ..Self::default()
        };
        if let Some(settings) = crate::config::settings() {
            ini.builtins
                .insert("settingspath".into(), folder(&settings));
            if let Some(global) = load_webparser_settings(&settings.join("Rainmeter.data")) {
                if let Some(agent) = global.user_agent {
                    ini.builtins.insert("$webparseruseragent".into(), agent);
                }
                if let Some(proxy) = global.proxy_server {
                    ini.builtins.insert("$webparserproxyserver".into(), proxy);
                }
            }
        }
        ini.displays = crate::displays::Displays::load().unwrap_or_default();
        ini.displays.populate(&mut ini.builtins);
        ini.read_file(path, &mut Vec::new())?;
        ini.select_syntax()?;
        Ok(ini)
    }

    fn select_syntax(&mut self) -> Result<()> {
        if let Some((_, variables)) = self
            .sections
            .iter_mut()
            .find(|(name, _)| name == "variables")
        {
            for value in variables.values_mut().filter(|s| s.contains('%')) {
                *value = environment::expand(value, true)?;
            }
        }
        if let Some(raw) = self
            .section("rainmeter")
            .ok()
            .and_then(|s| s.get("syntaxversion"))
        {
            let version = self.expand(raw, "rainmeter")?.parse::<i32>().unwrap_or(1);
            ensure!(version <= 2, "unsupported SyntaxVersion={version}");
            self.syntax_v2 = version == 2;
        }
        Ok(())
    }

    pub fn library(&self) -> Option<&Path> {
        self.builtins.get("skinspath").map(Path::new)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut ini = Self::default();
        for section in file::parse(bytes)? {
            ini.spellings.insert(section.name.clone(), section.spelling);
            ini.sections.push((section.name, section.values));
        }
        ini.select_syntax()?;
        Ok(ini)
    }

    pub fn section(&self, name: &str) -> Result<&Options> {
        self.sections
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, s)| s)
            .with_context(|| format!("missing section [{name}]"))
    }

    pub fn section_mut(&mut self, name: &str) -> &mut Options {
        let index = self
            .sections
            .iter()
            .position(|(n, _)| n.eq_ignore_ascii_case(name))
            .unwrap_or_else(|| {
                self.sections
                    .push((name.to_ascii_lowercase(), Options::new()));
                self.sections.len() - 1
            });
        &mut self.sections[index].1
    }

    pub fn resolve(&self, name: &str) -> Result<Options> {
        let options = self.section(name)?;
        let mut merged = Options::new();
        if let Some(styles) = options.get("meterstyle") {
            for style in self
                .expand(styles, name)?
                .split('|')
                .filter(|s| !s.trim().is_empty())
            {
                merged.extend(self.section(style.trim())?.clone());
            }
        }
        merged.extend(options.clone());
        for value in merged.values_mut() {
            if value.contains(['#', '%']) {
                *value = self.expand(value, name)?;
            }
        }
        if crate::measure::measure_type(&merged).is_ok_and(|kind| kind == "webparser")
            && let Some(dir) = self.builtins.get("currentpath")
        {
            merged.insert("$skinpath".into(), dir.clone());
            for key in ["$webparseruseragent", "$webparserproxyserver"] {
                if let Some(value) = self.builtins.get(key) {
                    merged.insert(key.into(), value.clone());
                }
            }
            if merged
                .get("download")
                .is_some_and(|value| value.trim() == "1")
                && merged
                    .get("downloadfile")
                    .is_some_and(|value| !value.trim().is_empty())
            {
                let raw = merged["downloadfile"].trim();
                let folder = Path::new(dir).join("DownloadFile");
                let path = download_path(&folder, raw)?;
                merged.insert("downloadfile".into(), path.to_string_lossy().into_owned());
                merged.insert(
                    "$downloadfolder".into(),
                    folder.to_string_lossy().into_owned(),
                );
            }
        }
        if crate::measure::measure_type(&merged).is_ok_and(|kind| kind == "dragdrop")
            && let Some(dir) = self.builtins.get("currentpath")
            && let Some(path) = merged.get_mut("path")
            && !path.is_empty()
            && !Path::new(path.as_str()).is_absolute()
        {
            *path = Path::new(dir)
                .join(path.as_str())
                .to_string_lossy()
                .into_owned();
        }
        if merged.get("meter").is_some_and(|kind| {
            matches!(
                kind.to_ascii_lowercase().as_str(),
                "image" | "rotator" | "button" | "bitmap" | "histogram" | "bar" | "svg"
            )
        }) && let Some(dir) = self.builtins.get("currentpath")
        {
            if merged["meter"].eq_ignore_ascii_case("svg") {
                if let Some(name) = merged.get_mut("svgimage") {
                    let trimmed = name.trim();
                    if !trimmed.is_empty() && !trimmed.starts_with('<') {
                        *name = Path::new(dir).join(trimmed).to_string_lossy().into_owned();
                    }
                }
                return Ok(merged);
            }
            if !self.syntax_v2
                && merged["meter"].eq_ignore_ascii_case("image")
                && !merged.contains_key("imagepath")
                && let Some(legacy) = merged.get("path").cloned()
            {
                merged.insert("imagepath".into(), legacy);
            }
            let paths: &[&str] = if merged["meter"].eq_ignore_ascii_case("histogram") {
                &["primaryimagepath", "secondaryimagepath", "bothimagepath"]
            } else {
                &["imagepath", "maskimagepath"]
            };
            for &key in paths {
                let directory = Path::new(dir).join(merged.get(key).map_or("", String::as_str));
                merged.insert(key.into(), directory.to_string_lossy().into_owned());
            }
        }
        Ok(merged)
    }

    pub fn update_displays(
        &mut self,
        displays: &crate::displays::Displays,
        window: crate::displays::Area,
    ) -> bool {
        if &self.displays == displays {
            return false;
        }
        let mut previous = Options::new();
        self.displays.populate(&mut previous);
        self.builtins.retain(|name, _| !previous.contains_key(name));
        self.displays = displays.clone();
        self.displays.populate(&mut self.builtins);
        self.window_position(window);
        true
    }

    pub fn window_position(&mut self, area: crate::displays::Area) {
        let selected = self.displays.current_number(area);
        self.window_position_on(area, selected);
    }

    pub fn window_position_on(&mut self, area: crate::displays::Area, selected: Option<usize>) {
        self.displays
            .position_selected(&mut self.builtins, area, self.zoom, selected);
    }

    pub fn set_zoom_factor(&mut self, zoom: f32) {
        self.zoom = zoom;
        self.builtins
            .insert("$skinzoomfactor".into(), zoom_factor_text(zoom));
        let zoomed = |value: Option<&String>| {
            value
                .and_then(|value| value.parse::<f32>().ok())
                .map(|value| (value * zoom).round() as i32)
                .map(|value| value.to_string())
        };
        if let Some(width) = zoomed(self.builtins.get("$skinw")) {
            self.builtins.insert("$skinzoomedw".into(), width);
        }
        if let Some(height) = zoomed(self.builtins.get("$skinh")) {
            self.builtins.insert("$skinzoomedh".into(), height);
        }
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.builtins
            .insert("$skinvisible".into(), u8::from(visible).to_string());
    }

    pub fn extent(&mut self, width: f32, height: f32) {
        for (key, value) in [("width", width), ("height", height)] {
            self.builtins
                .insert(format!("currentconfig{key}"), (value as i32).to_string());
            self.builtins
                .insert(format!("$skin{}", &key[..1]), (value as i32).to_string());
        }
        self.builtins.insert(
            "$skinzoomedw".into(),
            (width * self.zoom).round().to_string(),
        );
        self.builtins.insert(
            "$skinzoomedh".into(),
            (height * self.zoom).round().to_string(),
        );
    }

    pub fn variable(&self, name: &str) -> Option<&str> {
        self.builtins
            .get(name)
            .or_else(|| self.section("variables").ok()?.get(name))
            .map(String::as_str)
    }

    pub fn spelling<'a>(&'a self, section: &'a str) -> &'a str {
        self.spellings.get(section).map_or(section, String::as_str)
    }

    pub(crate) fn expand(&self, input: &str, section: &str) -> Result<String> {
        let mut output = String::new();
        let variables = self.section("variables").ok();
        let mut stack = vec![input];
        let mut substitutions = 0;
        while let Some(part) = stack.pop() {
            ensure!(
                stack.len() < 32 && substitutions < 4096 && output.len() <= 1_048_576,
                "variable expansion limit in [{section}]"
            );
            let Some((before, tail)) = part.split_once('#') else {
                output.push_str(part);
                continue;
            };
            let Some((name, after)) = tail.split_once('#') else {
                output.push_str(part);
                continue;
            };
            output.push_str(before);
            stack.push(after);
            substitutions += 1;
            let key = name.to_ascii_lowercase();
            if let Some(literal) = name.strip_prefix('*').and_then(|s| s.strip_suffix('*')) {
                output.push('#');
                output.push_str(literal);
                output.push('#');
            } else if key == "currentsection" {
                output.push_str(self.spelling(section));
            } else if let Some(value) = self.builtins.get(&key) {
                output.push_str(value);
            } else if let Some(value) = variables.and_then(|v| v.get(&key)) {
                stack.push(value);
            } else {
                output.push('#');
                output.push_str(name);
                stack.pop();
                stack.push(&tail[name.len()..]);
            }
        }
        if output.contains('%') {
            return environment::expand(&output, !self.syntax_v2);
        }
        Ok(output)
    }
}

fn download_path(folder: &Path, raw: &str) -> Result<PathBuf> {
    let raw = raw.trim().trim_start_matches(['/', '\\']);
    ensure!(!raw.is_empty(), "DownloadFile cannot be empty");
    let relative = Path::new(raw);
    ensure!(!relative.is_absolute(), "DownloadFile must be relative");
    let mut clean = PathBuf::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => bail!("DownloadFile must stay within the skin folder"),
        }
    }
    ensure!(
        !clean.as_os_str().is_empty(),
        "DownloadFile cannot be empty"
    );
    Ok(folder.join(clean))
}
