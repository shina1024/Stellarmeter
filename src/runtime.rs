use crate::{
    bang::{self, Bang},
    formula::number,
    measure::Clock,
    skin::Skin,
};
use anyhow::{Context, Result, ensure};

#[derive(Default)]
pub struct Effects {
    pub redraw: bool,
    pub refresh: bool,
    pub close: bool,
    pub open: Vec<Vec<String>>,
    pub editor: Option<(String, String)>,
}

impl Skin {
    pub fn tick(&mut self, clock: Clock) -> Result<bool> {
        self.measures.update(&self.ini, clock, None)?;
        self.update_meters(None)
    }

    pub fn execute(&mut self, action: &str, current: &str, clock: Clock) -> Result<Effects> {
        let mut effects = Effects::default();
        for command in bang::split(action)? {
            let bang = Bang::parse(command, current, &self.measures.values)
                .with_context(|| format!("action in [{current}]"))?;
            match bang {
                Bang::Variable(key, value) => {
                    let value = if value.starts_with('(') && value.ends_with(')') {
                        number(&value)?.to_string()
                    } else {
                        value
                    };
                    self.ini.section_mut("variables").insert(key, value);
                }
                Bang::Option(target, key, value) => {
                    ensure!(
                        !matches!(key.as_str(), "measure" | "meter"),
                        "cannot change section type"
                    );
                    let sections = self
                        .layers
                        .iter_mut()
                        .map(|l| &mut l.section)
                        .chain(self.measures.sections());
                    for section in sections.filter(|s| s.matches(&target)) {
                        let options = self.ini.section_mut(&section.name);
                        if value.is_empty() {
                            options.remove(&key);
                        } else {
                            options.insert(key.clone(), value.clone());
                        }
                        section.dirty = true;
                    }
                }
                Bang::Visibility(target, switch) => {
                    for layer in self
                        .layers
                        .iter_mut()
                        .filter(|l| l.section.matches(&target))
                    {
                        layer.hidden = switch.apply(layer.hidden);
                        self.ini
                            .section_mut(&layer.section.name)
                            .insert("hidden".into(), u8::from(layer.hidden).to_string());
                    }
                }
                Bang::MeasureState(target, key, switch) => {
                    for section in self.measures.sections().filter(|s| s.matches(&target)) {
                        let state = switch.apply(section.enabled(key));
                        let value = u8::from(state).to_string();
                        self.ini
                            .section_mut(&section.name)
                            .insert(key.into(), value.clone());
                        section.options.insert(key.into(), value);
                    }
                }
                Bang::Move(target, x, y) => {
                    let x = number(&x)?.trunc().to_string();
                    let y = number(&y)?.trunc().to_string();
                    for layer in self
                        .layers
                        .iter_mut()
                        .filter(|l| l.section.matches(&target))
                    {
                        let options = self.ini.section_mut(&layer.section.name);
                        options.insert("x".into(), x.clone());
                        options.insert("y".into(), y.clone());
                        layer.section.dirty = true;
                    }
                    self.update_meters(Some(&target))?;
                }
                Bang::UpdateMeter(target) => {
                    self.update_meters(Some(&target))?;
                }
                Bang::UpdateMeasure(target) => {
                    self.measures.update(&self.ini, clock, Some(&target))?
                }
                Bang::Update => {
                    self.tick(clock)?;
                    effects.redraw = true;
                }
                Bang::Redraw => effects.redraw = true,
                Bang::Refresh => effects.refresh = true,
                Bang::Close => {
                    effects.close = true;
                    break;
                }
                Bang::Command(name, action) => {
                    if self.measures.is_input(&name) {
                        effects.editor = Some((name, action));
                    } else if self
                        .ini
                        .section(&name)?
                        .get("measure")
                        .is_some_and(|s| s.eq_ignore_ascii_case("recyclemanager"))
                        && action.eq_ignore_ascii_case("openbin")
                    {
                        effects
                            .open
                            .push(vec!["explorer.exe".into(), "shell:RecycleBinFolder".into()]);
                    } else {
                        anyhow::bail!("unsupported command on [{name}]")
                    }
                }
                Bang::Open(args) => effects.open.push(args),
            }
        }
        Ok(effects)
    }
}

#[cfg(test)]
mod tests;
