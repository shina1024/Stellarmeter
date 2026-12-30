mod environment;
mod file;
pub(crate) use environment::lookup as environment_value;
pub(crate) use file::{decode, header, trim, utf16_le};

use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf, Prefix},
};

pub type Options = HashMap<String, String>;

const RAINMETER_VERSION: [u32; 4] = [5, 0, 3, 5430];

fn app_version_parts(raw: &str) -> Option<Vec<u32>> {
    if raw.is_empty()
        || !raw
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
    {
        return None;
    }
    Some(
        raw.split('.')
            .map(|part| part.parse::<u32>().unwrap_or(0))
            .collect(),
    )
}

fn app_version_string(raw: &str) -> String {
    if raw.contains('.') {
        return raw.to_owned();
    }
    let packed = if raw.starts_with('(') && raw.ends_with(')') {
        crate::formula::number(raw)
            .ok()
            .filter(|value| *value >= 0. && *value <= f64::from(u32::MAX))
            .map_or(0, |value| value as u32)
    } else {
        let digits: String = raw
            .bytes()
            .take_while(u8::is_ascii_digit)
            .map(char::from)
            .collect();
        digits.parse::<u32>().unwrap_or(0)
    };
    if packed % 1000 != 0 {
        format!(
            "{}.{}.{}",
            packed / 1_000_000,
            (packed / 1_000) % 1_000,
            packed % 1_000
        )
    } else {
        format!("{}.{}", packed / 1_000_000, (packed / 1_000) % 1_000)
    }
}

fn version_is_newer(required: &[u32], supported: &[u32]) -> bool {
    let len = required.len().max(supported.len());
    for index in 0..len {
        let left = required.get(index).copied().unwrap_or(0);
        let right = supported.get(index).copied().unwrap_or(0);
        if left != right {
            return left > right;
        }
    }
    false
}

fn folder(path: &Path) -> String {
    format!(
        "{}{}",
        path.display().to_string().trim_end_matches(['/', '\\']),
        std::path::MAIN_SEPARATOR
    )
}

fn program_drive(path: &Path) -> Option<String> {
    let Component::Prefix(prefix) = path.components().next()? else {
        return None;
    };
    Some(match prefix.kind() {
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => format!("{}:", letter as char),
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
            "\\\\{}\\{}\\",
            server.to_string_lossy(),
            share.to_string_lossy()
        ),
        _ => return None,
    })
}

fn program_paths(vars: &mut Options) {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    let Some(directory) = executable.parent() else {
        return;
    };
    vars.insert("programpath".into(), folder(directory));
    vars.insert("pluginspath".into(), folder(&directory.join("Plugins")));
    if let Some(drive) = program_drive(directory) {
        vars.insert("programdrive".into(), drive);
    }
    if let Some(settings) = crate::config::settings() {
        vars.insert("addonspath".into(), folder(&settings.join("Addons")));
    }
}

pub(crate) fn load_sections(path: &Path) -> Option<Vec<(String, Options)>> {
    let bytes = fs::read(path).ok()?;
    let sections = file::parse(&bytes).ok()?;
    Some(
        sections
            .into_iter()
            .map(file::Section::into_options)
            .collect(),
    )
}

pub(crate) fn expand_environment(input: &str) -> Result<String> {
    environment::expand(input, true)
}

#[derive(Default)]
struct WebParserSettings {
    user_agent: Option<String>,
    proxy_server: Option<String>,
}

fn load_webparser_settings(path: &Path) -> Option<WebParserSettings> {
    let sections = load_sections(path)?;
    let find = |name: &str| {
        sections
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, values)| values)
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
    pub anchors: HashMap<String, [i32; 2]>,
    pub meter_sizes: HashMap<String, [i32; 2]>,
    pub zoom: f32,
    pub window_settings: Option<crate::measure::WindowSettings>,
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
            anchors: HashMap::new(),
            meter_sizes: HashMap::new(),
            zoom: 1.0,
            window_settings: None,
        }
    }
}

pub(crate) fn zoom_factor_text(zoom: f32) -> String {
    significant_text(zoom)
}

pub(crate) fn significant_text(value: f32) -> String {
    if value == 0. || !value.is_finite() {
        return value.to_string();
    }
    let exponent = value.abs().log10().floor() as i32;
    let decimals = (4 - exponent).max(0) as usize;
    let text = format!("{value:.decimals$}");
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
        program_paths(&mut ini.builtins);
        ini.builtins
            .insert("configeditor".into(), crate::config::config_editor());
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
        ini.read_file(path, &mut Vec::new(), 0)?;
        ini.select_syntax()?;
        Ok(ini)
    }

    fn select_syntax(&mut self) -> Result<()> {
        if let Some((_, variables)) = self
            .sections
            .iter_mut()
            .find(|(name, _)| name == "variables")
        {
            for value in variables.values_mut() {
                if value.contains('%') {
                    *value = environment::expand(value, true)?;
                }
                if value.contains("[#*") {
                    *value = unescape_variable_references(value);
                }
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
        if let Some(raw) = self
            .section("rainmeter")
            .ok()
            .and_then(|s| s.get("appversion"))
        {
            let raw = self.expand(raw, "rainmeter")?;
            let raw = app_version_string(raw.trim());
            if let Some(required) = app_version_parts(&raw)
                && version_is_newer(&required, &RAINMETER_VERSION)
            {
                bail!("AppVersion {raw} requires a newer Rainmeter version");
            }
        }
        Ok(())
    }

    pub fn library(&self) -> Option<&Path> {
        self.builtins.get("skinspath").map(Path::new)
    }

    pub fn accurate_text(&self) -> bool {
        self.syntax_v2
            || self
                .resolve("rainmeter")
                .is_ok_and(|options| crate::section::enabled(&options, "accuratetext"))
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let mut ini = Self::default();
        for section in file::parse(bytes)? {
            ini.spellings
                .insert(section.name.clone(), section.spelling.clone());
            ini.sections.push(section.into_options());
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

    fn merged(&self, name: &str) -> Result<Options> {
        let options = self.section(name)?;
        let mut merged = Options::new();
        let inherit = options
            .get("@inherit")
            .map(|raw| self.expand(raw, name))
            .transpose()?
            .filter(|raw| !raw.trim().is_empty());
        let parents = match inherit {
            Some(parents) => Some(parents),
            None if options.contains_key("meter") => options
                .get("meterstyle")
                .map(|raw| self.expand(raw, name))
                .transpose()?,
            None => None,
        };
        if let Some(parents) = parents {
            for parent in parents.split('|').filter(|s| !s.trim().is_empty()) {
                let Ok(style) = self.section(parent.trim()) else {
                    continue;
                };
                merged.extend(
                    style
                        .iter()
                        .filter(|(key, _)| {
                            !matches!(key.as_str(), "meter" | "measure" | "@inherit")
                        })
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
            }
        }
        merged.extend(options.clone());
        Ok(merged)
    }

    pub(crate) fn resolve_raw(&self, name: &str, section_variables: bool) -> Result<Options> {
        let mut merged = self.merged(name)?;
        for value in merged.values_mut() {
            if value.contains(['#', '%']) {
                *value = self.expand_mode(value, name, section_variables)?;
            }
        }
        Ok(merged)
    }

    pub fn resolve(&self, name: &str) -> Result<Options> {
        let mut merged = self.resolve_raw(name, true)?;
        if crate::measure::measure_type(&merged).is_ok_and(|kind| kind == "webparser")
            && let Some(dir) = self.builtins.get("currentpath")
        {
            merged.insert("$skinpath".into(), dir.clone());
            for key in ["$webparseruseragent", "$webparserproxyserver"] {
                if let Some(value) = self.builtins.get(key) {
                    merged.insert(key.into(), value.clone());
                }
            }
            if self.syntax_v2 {
                merged.remove("forcereload");
            }
            if merged
                .get("downloadfile")
                .is_some_and(|value| !value.trim().is_empty())
            {
                let folder = Path::new(dir).join("DownloadFile");
                if crate::section::enabled(&merged, "download") {
                    let path = download_path(&folder, merged["downloadfile"].trim())?;
                    merged.insert("downloadfile".into(), path.to_string_lossy().into_owned());
                }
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
        if crate::measure::measure_type(&merged).is_ok_and(|kind| kind == "nowplaying")
            && let Some(dir) = self.builtins.get("currentpath")
            && let Some(path) = merged.get_mut("playerpath")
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
                if let Some(name) = merged.get_mut("svgimage")
                    && !name.is_empty()
                    && !name.starts_with("<svg")
                {
                    let path = Path::new(dir).join(name.as_str());
                    *name = path.to_string_lossy().into_owned();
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
        if merged
            .iter()
            .any(|(key, value)| key.starts_with("inlinesetting") && value.contains('$'))
        {
            for (key, value) in &self.builtins {
                if key.starts_with('$') {
                    merged.insert(key.clone(), value.clone());
                }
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

    pub fn set_config_editor(&mut self, editor: String) {
        self.builtins.insert("configeditor".into(), editor);
    }

    pub fn set_z_pos(&mut self, z: i8) {
        self.builtins
            .insert("currentconfigzpos".into(), z.to_string());
        self.builtins.insert("$skinzpos".into(), z.to_string());
    }

    pub fn set_window_position(&mut self, x: i32, y: i32) {
        for (key, value) in [("x", x), ("y", y)] {
            self.builtins
                .insert(format!("currentconfig{key}"), value.to_string());
            self.builtins
                .insert(format!("$skin{key}"), value.to_string());
        }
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
        self.expand_mode(input, section, true)
    }

    pub(crate) fn expand_variables(&self, input: &str, section: &str) -> Result<String> {
        self.expand_mode(input, section, false)
    }

    fn expand_mode(&self, input: &str, section: &str, section_variables: bool) -> Result<String> {
        let current =
            (!section_variables && !section.is_empty() && input.contains("[#CURRENTSECTION]"))
                .then(|| input.replace("[#CURRENTSECTION]", self.spelling(section)));
        let input = current.as_deref().unwrap_or(input);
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
            } else if key == "configeditor" {
                output.push_str(&crate::config::config_editor());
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
            if section_variables {
                return environment::expand(&output, !self.syntax_v2);
            }
            if !self.syntax_v2 {
                return environment::expand_legacy(&output);
            }
        }
        Ok(output)
    }
}

fn unescape_variable_references(mut raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    while let Some((before, tail)) = raw.split_once("[#*") {
        out.push_str(before);
        if let Some(end) = tail.find(['[', ']'])
            && tail[end..].starts_with(']')
            && let Some(name) = tail[..end].strip_suffix('*')
        {
            out.push_str("[#");
            out.push_str(name);
            out.push(']');
            raw = &tail[end + 1..];
        } else {
            out.push_str("[#*");
            raw = tail;
        }
    }
    out.push_str(raw);
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_dollar_builtins_are_exposed_to_formula_parsing() -> Result<()> {
        let mut ini = Ini::parse(
            b"[Rainmeter]\n[Label]\nMeter=String\nInlineSetting=Size | ($SkinW / 10)\n",
        )?;
        ini.builtins.insert("$skinw".into(), "200".into());
        let options = ini.resolve("label")?;
        assert_eq!(options.get("$skinw").map(String::as_str), Some("200"));

        let plain = Ini::parse(b"[Rainmeter]\n[Label]\nMeter=String\nText=Hello\n")?;
        assert!(!plain.resolve("label")?.contains_key("$skinw"));
        Ok(())
    }
}
