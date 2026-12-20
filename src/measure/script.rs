mod api;
mod engine;

use super::{Readings, string::NumberFormat};
use crate::{
    bang::Bang,
    ini::{Ini, Options},
    section::Section,
};
use anyhow::{Context, Result, ensure};
use engine::Engine;
use mlua::{Function, MultiValue, Value};

pub enum Command {
    Raw(String),
    Parsed(Box<Bang>),
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub ini: &'a Ini,
    pub values: &'a Readings,
    pub section: &'a Section,
}

pub struct Script {
    file: String,
    number: NumberFormat,
    engine: Option<Engine>,
    failed: bool,
    pub value: (f64, Option<String>),
}

impl Script {
    pub fn parse(opts: &Options) -> Result<Self> {
        let file = opts
            .get("scriptfile")
            .filter(|s| !s.is_empty())
            .context("missing ScriptFile")?;
        Ok(Self {
            file: file.clone(),
            number: NumberFormat::parse(opts)?,
            engine: None,
            failed: false,
            value: Default::default(),
        })
    }

    pub fn inherit(&mut self, old: &mut Self) {
        if self.file == old.file {
            self.engine = old.engine.take();
            self.failed = old.failed;
            self.value = std::mem::take(&mut old.value);
        }
    }

    pub fn validate(&self, ini: &Ini) -> Result<()> {
        Engine::new()?.compile(ini, &self.file)?;
        Ok(())
    }

    pub fn initialize(&mut self, view: View<'_>, commands: &mut Vec<Command>) -> Result<()> {
        if self.engine.is_some() || self.failed {
            return Ok(());
        }
        self.failed = true;
        let mut engine = Engine::new()?;
        let chunk = engine.compile(view.ini, &self.file)?;
        engine.run(view, commands, |lua| {
            lua.load(include_str!("script/api.lua"))
                .set_name("Stellarmeter")
                .call::<()>((engine.api.clone(), view.ini.spelling(&view.section.name)))?;
            chunk.call::<()>(())?;
            if engine.legacy
                && let Value::Table(properties) = lua.globals().raw_get("PROPERTIES")?
            {
                for pair in properties.pairs::<Value, Value>() {
                    if let (Value::String(key), _) = pair?
                        && let Some(value) = view
                            .section
                            .options
                            .get(&key.to_str()?.to_ascii_lowercase())
                        && !value.is_empty()
                    {
                        properties.raw_set(key, value.as_str())?;
                    }
                }
            }
            if let Some(init) = lua.globals().raw_get::<Option<Function>>("Initialize")? {
                init.call::<()>(())?;
            }
            Ok(())
        })?;
        self.engine = Some(engine);
        self.failed = false;
        Ok(())
    }

    pub fn command(&self, view: View<'_>, raw: &str) -> Result<Vec<Command>> {
        let mut commands = Vec::new();
        if let Some(engine) = &self.engine {
            engine.run(view, &mut commands, |lua| {
                lua.load(raw)
                    .set_mode(mlua::chunk::ChunkMode::Text)
                    .set_name("!CommandMeasure")
                    .exec()
            })?;
        }
        Ok(commands)
    }

    pub fn update(&mut self, view: View<'_>, commands: &mut Vec<Command>) -> Result<()> {
        let Some(engine) = self.engine.as_ref() else {
            return Ok(());
        };
        let result = engine.run(view, commands, |lua| {
            let globals = lua.globals();
            let Some(update) = globals.raw_get::<Option<Function>>("Update")? else {
                return Ok(MultiValue::new());
            };
            let result = update.call::<MultiValue>(())?;
            if engine.legacy
                && matches!(result.front(), None | Some(Value::Nil))
                && let Some(legacy) = globals.raw_get::<Option<Function>>("GetStringValue")?
            {
                return legacy.call::<MultiValue>(());
            }
            Ok(result)
        })?;
        self.value = self.reading(result)?;
        Ok(())
    }

    fn reading(&self, result: MultiValue) -> Result<(f64, Option<String>)> {
        let mut number = None;
        let mut text = None;
        for value in result.into_iter().take(2) {
            match value {
                Value::Integer(n) => number = Some(n as f64),
                Value::Number(n) => number = Some(n),
                Value::String(s) => text = Some(s.to_str()?.to_owned()),
                _ => {}
            }
        }
        let number =
            number.unwrap_or_else(|| text.as_deref().map_or(0., |s| self.number.convert(s)));
        ensure!(number.is_finite(), "script returned a non-finite number");
        Ok((number, text))
    }
}
