mod api;
mod engine;
mod utf8;

use super::{Readings, string::NumberFormat};
use crate::{
    bang::Bang,
    formula::Formula,
    ini::{Ini, Options},
    section::CustomResolver,
};
use anyhow::{Context, Result, ensure};
pub(crate) use api::{Bindings, CommandSink};
use engine::Engine;
use mlua::{Function, MultiValue, Value};
use std::cell::{Cell, RefCell};

pub enum Command {
    Raw(String),
    Parsed(Box<Bang>),
}

pub(crate) trait ScriptRunner {
    fn command_measure(
        &self,
        target: &str,
        action: &str,
        view: View<'_>,
        state: &Bindings<'_>,
        sink: &CommandSink<'_>,
    ) -> Result<bool>;
}

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub ini: &'a Ini,
    pub values: &'a Readings,
    pub section: &'a str,
    pub caller: &'a str,
    pub custom: Option<&'a dyn CustomResolver>,
    pub allow_writes: bool,
    pub clock: Option<crate::measure::Clock>,
    pub counter: u64,
    pub measure: Option<&'a crate::meter::TextMeasure<'a>>,
    pub scripts: Option<&'a dyn ScriptRunner>,
    pub depth: u32,
}

pub struct Script {
    file: String,
    number: NumberFormat,
    engine: RefCell<Option<Engine>>,
    failed: Cell<bool>,
    pub value: RefCell<(f64, Option<String>)>,
}

fn is_limit_message(message: &str) -> bool {
    message.contains("Lua instruction or time limit exceeded")
        || message.contains("Lua include limit exceeded")
        || message.contains("Lua action limit exceeded")
}

fn is_limit_error(error: &mlua::Error) -> bool {
    match error {
        mlua::Error::MemoryError(_) => true,
        mlua::Error::RuntimeError(message) => is_limit_message(message),
        mlua::Error::CallbackError { cause, .. }
        | mlua::Error::BadArgument { cause, .. }
        | mlua::Error::WithContext { cause, .. } => is_limit_error(cause),
        other => is_limit_message(&other.to_string()),
    }
}

fn is_limit_anyhow(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<mlua::Error>()
            .is_some_and(is_limit_error)
            || is_limit_message(&cause.to_string())
    })
}

fn report_error(section: &str, context: &str, error: impl std::fmt::Display) {
    let message = format!("{context}: {error}");
    crate::debug::push_log("Error", section.to_owned(), message.clone());
    eprintln!("[{section}] {message}");
}

impl Script {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        Ok(Self {
            file: opts.get("scriptfile").cloned().unwrap_or_default(),
            number: NumberFormat::parse(opts, source)?,
            engine: RefCell::new(None),
            failed: Cell::new(false),
            value: RefCell::new(Default::default()),
        })
    }

    pub fn inherit(&mut self, old: &mut Self) {
        *self.value.get_mut() = std::mem::take(old.value.get_mut());
        if self.file == old.file {
            *self.engine.get_mut() = old.engine.get_mut().take();
            self.failed.set(old.failed.get());
        }
    }

    pub(crate) fn initialized(&self) -> bool {
        self.engine.borrow().is_some()
    }

    pub fn validate(&self, ini: &Ini) -> Result<()> {
        ensure!(!self.file.is_empty(), "missing ScriptFile");
        Engine::new()?.compile(ini, &self.file)?;
        Ok(())
    }

    pub fn initialize(
        &self,
        view: View<'_>,
        options: &Options,
        commands: &mut Vec<Command>,
    ) -> Result<()> {
        if self.engine.borrow().is_some() || self.failed.get() {
            return Ok(());
        }
        self.failed.set(true);
        if self.file.is_empty() {
            report_error(view.section, "Script: File not valid", "missing ScriptFile");
            return Ok(());
        }
        let mut engine = Engine::new()?;
        let chunk = match engine.compile(view.ini, &self.file) {
            Ok(chunk) => chunk,
            Err(error) if is_limit_anyhow(&error) => return Err(error),
            Err(error) => {
                report_error(
                    view.section,
                    "Script: File not valid",
                    format_args!("{error:#}"),
                );
                return Ok(());
            }
        };
        let result = engine.run(view, commands, |lua| {
            let section = engine::encode(lua, view.ini.spelling(view.section), engine.encoding)?;
            lua.load(include_str!("script/api.lua"))
                .set_name("Stellarmeter")
                .call::<()>((engine.api.clone(), section))?;
            chunk.call::<()>(())?;
            if engine.legacy
                && let Value::Table(properties) = lua.globals().raw_get("PROPERTIES")?
            {
                for pair in properties.pairs::<Value, Value>() {
                    if let (Value::String(key), _) = pair?
                        && let Some(value) = options.get(
                            &engine::decode(&key.as_bytes(), engine.encoding)?.to_ascii_lowercase(),
                        )
                        && !value.is_empty()
                    {
                        let value = engine::encode(lua, value, engine.encoding)?;
                        properties.raw_set(key, value)?;
                    }
                }
            }
            if let Some(init) = lua.globals().raw_get::<Option<Function>>("Initialize")?
                && let Err(error) = init.call::<()>(())
            {
                if is_limit_error(&error) {
                    return Err(error);
                }
                report_error(view.section, "Script Initialize() failed", error);
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                *self.engine.borrow_mut() = Some(engine);
                self.failed.set(false);
            }
            Err(error) if is_limit_anyhow(&error) => return Err(error),
            Err(error) => report_error(
                view.section,
                "Script: File not valid",
                format_args!("{error:#}"),
            ),
        }
        Ok(())
    }

    pub fn command(&self, view: View<'_>, raw: &str) -> Result<Vec<Command>> {
        let mut commands = Vec::new();
        let engine = self.engine.borrow();
        if let Some(engine) = engine.as_ref() {
            let source = engine::encode_bytes(raw, engine.encoding);
            let result = engine.run(view, &mut commands, |lua| {
                lua.load(source)
                    .set_mode(mlua::chunk::ChunkMode::Text)
                    .set_name("!CommandMeasure")
                    .exec()
            });
            if let Err(error) = result {
                if is_limit_anyhow(&error) {
                    return Err(error);
                }
                report_error(
                    view.section,
                    "!CommandMeasure failed",
                    format_args!("{error:#}"),
                );
            }
        }
        Ok(commands)
    }

    pub fn command_shared(
        &self,
        view: View<'_>,
        raw: &str,
        state: &Bindings<'_>,
        sink: &CommandSink<'_>,
    ) -> Result<()> {
        let engine = self.engine.borrow();
        if let Some(engine) = engine.as_ref() {
            let source = engine::encode_bytes(raw, engine.encoding);
            let result = engine.run_shared(view, state, sink, |lua| {
                lua.load(source)
                    .set_mode(mlua::chunk::ChunkMode::Text)
                    .set_name("!CommandMeasure")
                    .exec()
            });
            if let Err(error) = result {
                if is_limit_anyhow(&error) {
                    return Err(error);
                }
                report_error(
                    view.section,
                    "!CommandMeasure failed",
                    format_args!("{error:#}"),
                );
            }
        }
        Ok(())
    }

    pub fn inline_function(
        &self,
        view: View<'_>,
        function: &str,
        raw_args: &str,
        commands: &mut Vec<Command>,
    ) -> Result<String> {
        let engine = self.engine.borrow();
        let Some(engine) = engine.as_ref() else {
            return Ok("0".into());
        };
        let args = parse_inline_args(raw_args, view.values)?;
        engine.run(view, commands, |lua| {
            let globals = lua.globals();
            let function_key = engine::encode(lua, function, engine.encoding)?;
            let Value::Function(function_value) = globals.raw_get::<Value>(function_key)? else {
                return Err(mlua::Error::runtime(format!(
                    "Not a valid function name: \"{function}\""
                )));
            };
            let args = args
                .into_iter()
                .map(|arg| match arg {
                    InlineArg::String(value) => {
                        Ok(Value::String(engine::encode(lua, &value, engine.encoding)?))
                    }
                    InlineArg::Number(value) => Ok(Value::Number(value)),
                    InlineArg::Boolean(value) => Ok(Value::Boolean(value)),
                    InlineArg::Nil => Ok(Value::Nil),
                    InlineArg::Global(name) => {
                        let key = engine::encode(lua, &name, engine.encoding)?;
                        globals.raw_get::<Value>(key)
                    }
                })
                .collect::<mlua::Result<Vec<_>>>()?;
            let result = function_value.call::<MultiValue>(MultiValue::from_vec(args))?;
            inline_value(
                result.front().cloned().unwrap_or(Value::Nil),
                function,
                true,
                engine.encoding,
            )
        })
    }

    pub fn inline_variable(
        &self,
        view: View<'_>,
        name: &str,
        commands: &mut Vec<Command>,
    ) -> Result<String> {
        let engine = self.engine.borrow();
        let Some(engine) = engine.as_ref() else {
            return Ok("0".into());
        };
        engine.run(view, commands, |lua| {
            let key = engine::encode(lua, name, engine.encoding)?;
            let value = lua.globals().raw_get::<Value>(key)?;
            inline_value(value, name, false, engine.encoding)
        })
    }

    pub fn update(&self, view: View<'_>, commands: &mut Vec<Command>) -> Result<()> {
        let engine = self.engine.borrow();
        let Some(engine) = engine.as_ref() else {
            return Ok(());
        };
        let result = engine.run(view, commands, |lua| {
            let globals = lua.globals();
            let Some(update) = globals.raw_get::<Option<Function>>("Update")? else {
                return Ok(None);
            };
            let result = match update.call::<MultiValue>(()) {
                Ok(result) => result,
                Err(error) if is_limit_error(&error) => return Err(error),
                Err(error) => {
                    report_error(view.section, "Script Update() failed", error);
                    MultiValue::new()
                }
            };
            let has_value = result.iter().take(2).any(|value| {
                matches!(
                    value,
                    Value::Integer(_) | Value::Number(_) | Value::String(_)
                )
            });
            if engine.legacy
                && !has_value
                && let Some(legacy) = globals.raw_get::<Option<Function>>("GetStringValue")?
            {
                return match legacy.call::<MultiValue>(()) {
                    Ok(result) => Ok(Some(result)),
                    Err(error) if is_limit_error(&error) => Err(error),
                    Err(error) => {
                        report_error(view.section, "Script GetStringValue() failed", error);
                        Ok(Some(MultiValue::new()))
                    }
                };
            }
            Ok(Some(result))
        });
        let result = match result {
            Ok(None) => return Ok(()),
            Ok(Some(result)) => result,
            Err(error) if is_limit_anyhow(&error) => return Err(error),
            Err(error) => {
                report_error(
                    view.section,
                    "Script Update() failed",
                    format_args!("{error:#}"),
                );
                MultiValue::new()
            }
        };
        let value = self.reading(result, engine.encoding)?;
        *self.value.borrow_mut() = value;
        Ok(())
    }

    fn reading(
        &self,
        result: MultiValue,
        encoding: engine::Encoding,
    ) -> Result<(f64, Option<String>)> {
        let mut number = None;
        let mut text = None;
        let previous = self.value.borrow().0;
        for value in result.into_iter().take(2) {
            match value {
                Value::Integer(n) if number.is_none() => number = Some(n as f64),
                Value::Number(n) if number.is_none() => number = Some(n),
                Value::String(s) => {
                    let bytes = s.as_bytes();
                    text = Some(engine::decode(&bytes, encoding)?);
                }
                _ => {}
            }
        }
        let number =
            number.unwrap_or_else(|| text.as_deref().map_or(previous, |s| self.number.convert(s)));
        ensure!(number.is_finite(), "script returned a non-finite number");
        Ok((number, text))
    }
}

enum InlineArg {
    String(String),
    Number(f64),
    Boolean(bool),
    Nil,
    Global(String),
}

fn parse_inline_args(raw: &str, values: &Readings) -> Result<Vec<InlineArg>> {
    if raw.trim().is_empty() {
        return Ok(Vec::new());
    }
    split_inline_args(raw)
        .into_iter()
        .map(|token| parse_inline_arg(token.trim(), values))
        .collect()
}

fn split_inline_args(raw: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut escaped = false;
    let mut depth = 0usize;
    for (index, ch) in raw.char_indices() {
        if let Some(delimiter) = quote {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == delimiter {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                args.push(&raw[start..index]);
                start = index + ch.len_utf8();
            }
            _ => {}
        }
    }
    args.push(&raw[start..]);
    args
}

fn parse_inline_arg(token: &str, values: &Readings) -> Result<InlineArg> {
    if token.is_empty() {
        return Ok(InlineArg::Number(0.));
    }
    if let Some(quote) = token.chars().next().filter(|ch| matches!(ch, '\'' | '"')) {
        let inner = token
            .strip_prefix(quote)
            .and_then(|value| value.strip_suffix(quote))
            .context("unterminated string parameter")?;
        return Ok(InlineArg::String(inner.to_owned()));
    }
    if token.eq_ignore_ascii_case("true") {
        return Ok(InlineArg::Boolean(true));
    }
    if token.eq_ignore_ascii_case("false") {
        return Ok(InlineArg::Boolean(false));
    }
    if token.eq_ignore_ascii_case("nil") {
        return Ok(InlineArg::Nil);
    }
    if token.starts_with('(') {
        let value = Formula::parse(token)?
            .eval(&mut |name| Ok(values.get(name).context("missing measure")?.value))?;
        ensure!(value.is_finite(), "non-finite formula result");
        return Ok(InlineArg::Number(value));
    }
    if let Ok(value) = token.parse::<f64>() {
        ensure!(value.is_finite(), "non-finite number");
        return Ok(InlineArg::Number(value));
    }
    Ok(InlineArg::Global(token.to_owned()))
}

fn inline_value(
    value: Value,
    name: &str,
    function: bool,
    encoding: engine::Encoding,
) -> mlua::Result<String> {
    match value {
        Value::Integer(number) => Ok(format_inline_number(number as f64)),
        Value::Number(number) => Ok(format_inline_number(number)),
        Value::Boolean(value) => Ok(if value { "1" } else { "0" }.into()),
        Value::String(value) => {
            let bytes = value.as_bytes();
            engine::decode(&bytes, encoding)
        }
        Value::Nil if function => Err(mlua::Error::runtime(format!(
            "Return type in function \"{name}\" not found or is nil"
        ))),
        Value::Nil => Err(mlua::Error::runtime(format!(
            "Variable \"{name}\" not found or is nil"
        ))),
        value if function => Err(mlua::Error::runtime(format!(
            "Invalid return type in function \"{name}\" ({})",
            value.type_name()
        ))),
        value => Err(mlua::Error::runtime(format!(
            "Invalid variable type ({})",
            value.type_name()
        ))),
    }
}

fn format_inline_number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let mut text = format!("{value:.5}");
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    text
}
