use crate::{
    config::same_name,
    desktop::{ActiveConfig, active_configs},
    ini::{Ini, Options},
};

#[derive(Clone, Copy)]
enum Kind {
    Skin,
    Config,
    Count,
}

pub(super) struct ConfigActive {
    config_name: String,
    index: usize,
    kind: Kind,
}

fn normalize(name: &str) -> String {
    let mut name = name.to_owned();
    while name.contains(r"\\") {
        name = name.replace(r"\\", r"\");
    }
    name
}

fn find<'a>(configs: &'a [ActiveConfig], name: &str) -> Option<&'a ActiveConfig> {
    let name = normalize(name);
    configs.iter().find(|entry| same_name(&entry.name, &name))
}

impl ConfigActive {
    pub fn parse(opts: &Options) -> Self {
        let kind = match opts.get("type").map(String::as_str) {
            Some(kind) if kind.eq_ignore_ascii_case("Count") => Kind::Count,
            Some(kind) if kind.eq_ignore_ascii_case("Config") => Kind::Config,
            _ => Kind::Skin,
        };
        Self {
            config_name: opts.get("configname").cloned().unwrap_or_default(),
            index: opts
                .get("index")
                .and_then(|value| crate::formula::number(value).ok())
                .unwrap_or(1.) as usize,
            kind,
        }
    }

    pub fn read(&self, ini: &Ini, text: &mut Option<String>) -> (f64, f64) {
        let configs = active_configs(&ActiveConfig::current(ini));
        let target = if self.config_name.is_empty() {
            self.index.checked_sub(1).and_then(|i| configs.get(i))
        } else {
            find(&configs, &self.config_name)
        };
        let Some(target) = target else {
            *text = Some(String::new());
            return (-1., 1.);
        };
        match self.kind {
            Kind::Count => {
                *text = Some(String::new());
                (configs.len() as f64, 1.)
            }
            Kind::Skin => {
                *text = Some(target.file.clone());
                (1., 1.)
            }
            Kind::Config => {
                *text = Some(if self.config_name.is_empty() {
                    target.name.clone()
                } else {
                    self.config_name.clone()
                });
                (1., 1.)
            }
        }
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
