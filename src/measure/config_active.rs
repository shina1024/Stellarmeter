use crate::{
    config::same_name,
    desktop::{ActiveConfig, active_configs},
    ini::{Ini, Options},
};

pub(super) enum ConfigActive {
    Named(String),
    Count,
    Indexed { index: usize, config: bool },
}

fn find<'a>(configs: &'a [ActiveConfig], name: &str) -> Option<&'a ActiveConfig> {
    let name = name.replace(r"\\", r"\");
    configs.iter().find(|entry| same_name(&entry.name, &name))
}

impl ConfigActive {
    pub fn parse(opts: &Options) -> Self {
        if let Some(name) = opts.get("configname").filter(|name| !name.is_empty()) {
            return Self::Named(name.clone());
        }
        let kind = opts.get("type").map_or("Skin", String::as_str);
        if kind.eq_ignore_ascii_case("Count") {
            return Self::Count;
        }
        Self::Indexed {
            index: opts
                .get("index")
                .and_then(|value| crate::formula::number(value).ok())
                .unwrap_or(1.) as usize,
            config: kind.eq_ignore_ascii_case("Config"),
        }
    }

    pub fn read(&self, ini: &Ini, text: &mut Option<String>) -> (f64, f64) {
        let configs = active_configs(&ActiveConfig::current(ini));
        let value = match self {
            Self::Named(name) => find(&configs, name).map(|c| &c.file),
            Self::Count => return (configs.len() as f64, 1.),
            Self::Indexed { index, config } => index
                .checked_sub(1)
                .and_then(|i| configs.get(i))
                .map(|c| if *config { &c.name } else { &c.file }),
        };
        *text = Some(value.cloned().unwrap_or_default());
        (if value.is_some() { 1. } else { -1. }, 1.)
    }
}

pub(super) fn custom_function(
    current: &ActiveConfig,
    function: &str,
    args: &[String],
) -> Option<String> {
    let configs = active_configs(current);
    if function.eq_ignore_ascii_case("LoadedCount") {
        return Some(configs.len().to_string());
    }
    let active = find(&configs, args.first()?);
    match function.to_ascii_lowercase().as_str() {
        "isactive" => Some(if active.is_some() { "1" } else { "-1" }.into()),
        "configvariantname" => Some(active.map(|c| c.file.clone()).unwrap_or_default()),
        "ishidden" => Some(
            match active {
                None => "0",
                Some(c) if c.hidden => "1",
                Some(_) => "-1",
            }
            .into(),
        ),
        _ => None,
    }
}
