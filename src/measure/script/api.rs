use super::{Command, View, engine};
use crate::{
    bang::Bang,
    formula::{Formula, number},
    ini::Ini,
    section::{Target, expand},
};
use anyhow::{Context, Result};
use mlua::{Lua, MultiValue, Table, Variadic, chunk::ChunkMode};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    path::Path,
};

fn command(args: &[String], view: View<'_>, ini: &mut Cow<'_, Ini>) -> Result<Command> {
    if let [raw] = args {
        return Ok(Command::Raw(raw.clone()));
    }
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let bang = Bang::from_tokens(&args, &view.section.name, view.values, ini)?;
    match &bang {
        Bang::Variable(key, value) => {
            let value = if value.starts_with('(') && value.ends_with(')') {
                number(value)?.to_string()
            } else {
                value.clone()
            };
            ini.to_mut()
                .section_mut("variables")
                .insert(key.clone(), value);
        }
        Bang::Option(Target::Name(name), key, value) => {
            let opts = ini.to_mut().section_mut(name);
            if value.is_empty() {
                opts.remove(key);
            } else {
                opts.insert(key.clone(), value.clone());
            }
        }
        Bang::Move(Target::Name(name), x, y) => {
            if let Some(bounds) = ini.to_mut().meters.get_mut(&name.to_ascii_lowercase()) {
                bounds[0] = number(x)? as i32;
                bounds[1] = number(y)? as i32;
            }
        }
        _ => {}
    }
    Ok(Command::Parsed(Box::new(bang)))
}

pub(super) fn with_bindings<T>(
    lua: &Lua,
    api: &Table,
    view: View<'_>,
    commands: &mut Vec<Command>,
    run: impl FnOnce(&Lua) -> mlua::Result<T>,
) -> mlua::Result<T> {
    let ini = RefCell::new(Cow::Borrowed(view.ini));
    let logged = Cell::new(0);
    let included = Cell::new(0);
    let mut bytes = 0;
    lua.scope(|scope| {
        api.raw_set(
            "find",
            scope.create_function(|_, (key, meter): (String, bool)| {
                let key = key.to_ascii_lowercase();
                let found = if meter {
                    view.ini.meters.contains_key(&key)
                } else {
                    view.values.contains_key(&key)
                };
                Ok(found.then(|| view.ini.spelling(&key).to_owned()))
            })?,
        )?;
        api.raw_set(
            "variable",
            scope.create_function(|_, key: String| {
                Ok(ini
                    .borrow()
                    .variable(&key.to_ascii_lowercase())
                    .map(str::to_owned))
            })?,
        )?;
        api.raw_set(
            "option",
            scope.create_function(|_, (name, key, replace): (String, String, bool)| {
                let ini = ini.borrow();
                let mut options = ini.resolve(&name.to_ascii_lowercase())?;
                Ok(options.remove(&key.to_ascii_lowercase()).map(|s| {
                    if replace {
                        expand(&s, view.values, &ini)
                    } else {
                        s
                    }
                }))
            })?,
        )?;
        api.raw_set(
            "replace",
            scope.create_function(|_, text: String| {
                let ini = ini.borrow();
                let resolved = ini.expand(&text, &view.section.name)?;
                Ok(expand(&resolved, view.values, &ini))
            })?,
        )?;
        api.raw_set(
            "formula",
            scope.create_function(|_, text: String| {
                let result = Formula::parse(&text).and_then(|formula| {
                    formula.eval(&mut |name| {
                        Ok(view.values.get(name).context("missing measure")?.value)
                    })
                });
                Ok(result.ok())
            })?,
        )?;
        api.raw_set(
            "number",
            scope.create_function(|_, (name, key): (String, String)| {
                let reading = view
                    .values
                    .get(&name.to_ascii_lowercase())
                    .context("missing measure")?;
                Ok(match key.as_str() {
                    "min" => reading.min,
                    "max" => reading.max,
                    "fraction" => reading.fraction,
                    _ => reading.value,
                })
            })?,
        )?;
        api.raw_set(
            "text",
            scope.create_function(|_, name: String| {
                let reading = view
                    .values
                    .get(&name.to_ascii_lowercase())
                    .context("missing measure")?;
                match &reading.text {
                    Some(text) => Ok(text.clone()),
                    None => Ok(reading.substitutions.apply(reading.value.to_string())?),
                }
            })?,
        )?;
        api.raw_set(
            "bounds",
            scope.create_function(|_, (key, i): (String, usize)| {
                Ok(ini
                    .borrow()
                    .meters
                    .get(&key.to_ascii_lowercase())
                    .and_then(|v| v.get(i))
                    .copied()
                    .unwrap_or(0))
            })?,
        )?;
        api.raw_set(
            "absolute",
            scope.create_function(|_, path: String| {
                let dir = view
                    .ini
                    .variable("currentpath")
                    .context("missing #CURRENTPATH#")?;
                Ok(Path::new(dir).join(path).to_string_lossy().into_owned())
            })?,
        )?;
        api.raw_set(
            "include",
            scope.create_function(|lua, path: String| {
                included.set(included.get() + 1);
                if included.get() > 32 {
                    return Err(mlua::Error::runtime("Lua include limit exceeded"));
                }
                lua.load(engine::source(view.ini, &path)?)
                    .set_name(path)
                    .set_mode(ChunkMode::Text)
                    .call::<MultiValue>(())
            })?,
        )?;
        api.raw_set(
            "log",
            scope.create_function(|_, text: String| {
                if logged.get() < 20 {
                    eprintln!(
                        "[{}] {}",
                        view.section.name,
                        text.chars().take(2048).collect::<String>()
                    );
                    logged.set(logged.get() + 1);
                }
                Ok(())
            })?,
        )?;
        api.raw_set(
            "bang",
            scope.create_function_mut(|_, args: Variadic<String>| {
                bytes += args.iter().map(String::len).sum::<usize>();
                if commands.len() >= 1024 || bytes > 1024 * 1024 {
                    return Err(mlua::Error::runtime("Lua action limit exceeded"));
                }
                commands.push(command(&args, view, &mut ini.borrow_mut())?);
                Ok(())
            })?,
        )?;
        run(lua)
    })
}
