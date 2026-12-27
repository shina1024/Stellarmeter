use super::{Command, View, engine};
use crate::{
    bang::{Bang, TextEdit, WindowAction},
    formula::{Formula, format_result, number},
    ini::{Ini, Options},
    measure::Readings,
    meter::{Align, Vertical, alignment, padding},
    section::{Target, expand_custom_in, expand_in, group_matches},
};
use anyhow::{Context, Result};
use mlua::{FromLua, Lua, MultiValue, Table, Value, Variadic, chunk::ChunkMode};
use std::{
    borrow::Cow,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) struct Bindings<'a> {
    ini: RefCell<Cow<'a, Ini>>,
    values: RefCell<Cow<'a, Readings>>,
    texts: RefCell<HashMap<String, String>>,
}

impl<'a> Bindings<'a> {
    pub(crate) fn new(view: View<'a>) -> Self {
        Self {
            ini: RefCell::new(Cow::Borrowed(view.ini)),
            values: RefCell::new(Cow::Borrowed(view.values)),
            texts: RefCell::new(HashMap::new()),
        }
    }
}

pub(crate) struct CommandSink<'a> {
    commands: RefCell<&'a mut Vec<Command>>,
    bytes: Cell<usize>,
}

impl<'a> CommandSink<'a> {
    pub(crate) fn new(commands: &'a mut Vec<Command>) -> Self {
        Self {
            commands: RefCell::new(commands),
            bytes: Cell::new(0),
        }
    }

    pub(crate) fn push(&self, size: usize, command: Command) -> mlua::Result<()> {
        let mut commands = self.commands.borrow_mut();
        self.bytes.set(self.bytes.get().saturating_add(size));
        if commands.len() >= 1024 || self.bytes.get() > 1024 * 1024 {
            return Err(mlua::Error::runtime("Lua action limit exceeded"));
        }
        commands.push(command);
        Ok(())
    }
}

struct LuaText(mlua::LuaString);

impl FromLua for LuaText {
    fn from_lua(value: Value, lua: &Lua) -> mlua::Result<Self> {
        Ok(Self(mlua::LuaString::from_lua(value, lua)?))
    }
}

impl LuaText {
    fn decode(self, encodings: &engine::Encodings) -> mlua::Result<String> {
        let bytes = self.0.as_bytes();
        engine::decode(&bytes, engine::current(encodings))
    }
}

fn encode(lua: &Lua, text: &str, encodings: &engine::Encodings) -> mlua::Result<mlua::LuaString> {
    engine::encode(lua, text, engine::current(encodings))
}

fn meter_offset(opts: &Options, key: &str, size: i32) -> i32 {
    let kind = opts.get("meter").map(String::as_str).unwrap_or_default();
    if !kind.eq_ignore_ascii_case("string") && !kind.eq_ignore_ascii_case("textedit") {
        return 0;
    }
    let (align, vertical) = alignment(
        opts.get("stringalign")
            .map(String::as_str)
            .unwrap_or_default(),
    );
    match key {
        "w" => match align {
            Align::Left => 0,
            Align::Center => size / 2,
            Align::Right => size,
        },
        "h" => match vertical {
            Vertical::Top => 0,
            Vertical::Center => size / 2,
            Vertical::Bottom => size,
        },
        _ => 0,
    }
}

fn set_meter_size(ini: &mut Ini, name: &str, key: &str, value: i32) -> Result<String> {
    let opts = ini.resolve(name)?;
    let padding = padding(&opts)?;
    let padding = if key == "w" {
        padding[0] + padding[2]
    } else {
        padding[1] + padding[3]
    };
    let stored = value.saturating_sub(padding).to_string();
    let key_lower = name.to_ascii_lowercase();
    let anchor = ini.anchors.get(&key_lower).copied().unwrap_or([0, 0]);
    let old = ini.meters.get(&key_lower).copied().unwrap_or([0, 0, 0, 0]);
    let mut size = ini
        .meter_sizes
        .get(&key_lower)
        .copied()
        .unwrap_or([old[2], old[3]]);
    let hidden = old[2] == 0 && old[3] == 0;
    let offset = meter_offset(&opts, key, value);
    let mut bounds = old;
    if key == "w" {
        size[0] = value;
        bounds[0] = anchor[0].saturating_sub(offset);
        bounds[2] = if hidden { 0 } else { size[0] };
        bounds[3] = if hidden { 0 } else { size[1] };
    } else {
        size[1] = value;
        bounds[1] = anchor[1].saturating_sub(offset);
        bounds[2] = if hidden { 0 } else { size[0] };
        bounds[3] = if hidden { 0 } else { size[1] };
    }
    ini.meter_sizes.insert(key_lower.clone(), size);
    ini.meters.insert(key_lower, bounds);
    ini.section_mut(name).insert(key.to_owned(), stored.clone());
    Ok(stored)
}

fn set_meter_position(ini: &mut Ini, name: &str, key: &str, value: i32) -> Result<String> {
    let opts = ini.resolve(name)?;
    let origin = opts
        .get("container")
        .map(String::as_str)
        .map(str::trim)
        .filter(|container| !container.is_empty())
        .and_then(|container| ini.anchors.get(&container.to_ascii_lowercase()))
        .map_or(0, |anchor| if key == "x" { anchor[0] } else { anchor[1] });
    let anchor = origin.saturating_add(value);
    let axis = usize::from(key != "x");
    let key_lower = name.to_ascii_lowercase();
    let old_anchor = ini.anchors.get(&key_lower).copied().unwrap_or([0, 0]);
    let old = ini.meters.get(&key_lower).copied().unwrap_or([0, 0, 0, 0]);
    let offset = old[axis].saturating_sub(old_anchor[axis]);
    let mut bounds = old;
    bounds[axis] = anchor.saturating_add(offset);
    ini.anchors.entry(key_lower.clone()).or_insert([0, 0])[axis] = anchor;
    ini.meters.insert(key_lower, bounds);
    let stored = value.to_string();
    ini.section_mut(name).insert(key.to_owned(), stored.clone());
    Ok(stored)
}

fn target_matches(ini: &Ini, key: &str, target: &Target) -> bool {
    match target {
        Target::All => true,
        Target::Name(name) => key.eq_ignore_ascii_case(name),
        Target::Group(group) => {
            let Ok(options) = ini.section(key) else {
                return false;
            };
            if let Some(groups) = options.get("group") {
                if !groups.contains(['#', '%']) {
                    return group_matches(groups, group);
                }
                return ini
                    .expand(groups, key)
                    .is_ok_and(|groups| group_matches(&groups, group));
            }
            if !options.contains_key("@inherit") && !options.contains_key("meterstyle") {
                return false;
            }
            ini.resolve(key)
                .ok()
                .and_then(|options| options.get("group").cloned())
                .is_some_and(|groups| group_matches(&groups, group))
        }
        Target::Path(_) => false,
    }
}

fn matching_meters(ini: &Ini, target: &Target) -> Vec<String> {
    ini.meters
        .keys()
        .filter(|key| target_matches(ini, key, target))
        .cloned()
        .collect()
}

fn move_meters(ini: &mut Ini, target: &Target, x: i32, y: i32) -> Result<()> {
    let mut keys = matching_meters(ini, target);
    keys.sort_by_key(|key| {
        ini.resolve(key)
            .ok()
            .and_then(|options| options.get("container").cloned())
            .is_some_and(|container| !container.trim().is_empty())
    });
    let previous: Vec<_> = keys
        .iter()
        .map(|key| ini.anchors.get(key).copied().unwrap_or([0, 0]))
        .collect();
    for key in &keys {
        set_meter_position(ini, key, "x", x)?;
        set_meter_position(ini, key, "y", y)?;
    }
    let deltas: HashMap<_, _> = keys
        .into_iter()
        .zip(previous)
        .filter_map(|(key, old)| {
            let new = ini.anchors.get(&key).copied().unwrap_or([0, 0]);
            (new != old).then_some((key, (new[0] - old[0], new[1] - old[1])))
        })
        .collect();
    if deltas.is_empty() {
        return Ok(());
    }
    let children: Vec<_> = ini
        .meters
        .keys()
        .filter(|key| !deltas.contains_key(*key))
        .filter_map(|key| {
            let container = ini
                .resolve(key)
                .ok()?
                .remove("container")?
                .trim()
                .to_ascii_lowercase();
            deltas.get(&container).map(|delta| (key.clone(), *delta))
        })
        .collect();
    for (key, (dx, dy)) in children {
        if let Some(anchor) = ini.anchors.get_mut(&key) {
            anchor[0] = anchor[0].saturating_add(dx);
            anchor[1] = anchor[1].saturating_add(dy);
        }
        if let Some(bounds) = ini.meters.get_mut(&key) {
            bounds[0] = bounds[0].saturating_add(dx);
            bounds[1] = bounds[1].saturating_add(dy);
        }
    }
    Ok(())
}

fn matching_sections(ini: &Ini, target: &Target) -> Vec<String> {
    let mut names = matching_meters(ini, target);
    names.extend(
        ini.sections
            .iter()
            .filter(|(_, options)| options.contains_key("measure"))
            .map(|(name, _)| name.to_ascii_lowercase())
            .filter(|key| target_matches(ini, key, target)),
    );
    names
}

fn option_target(target: &str, group: bool) -> Target {
    if target == "*" {
        Target::All
    } else if let Some(group) = crate::bang::group_selector(target) {
        Target::Group(group.to_owned())
    } else if group {
        Target::Group(target.to_owned())
    } else {
        Target::Name(target.to_owned())
    }
}

fn meter_previous(
    ini: &Ini,
    order: &[String],
    name: &str,
    container: Option<&str>,
) -> Option<String> {
    let index = order.iter().position(|candidate| candidate == name)?;
    for candidate in order[..index].iter().rev() {
        let options = ini.section(candidate).ok()?;
        let current = options
            .get("container")
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        if current.as_deref() == container {
            return Some(candidate.clone());
        }
    }
    None
}

fn meter_coordinate(raw: &str, previous: i32, extent: i32, origin: i32) -> Result<i32> {
    let (offset, base) = if let Some(value) = raw.strip_suffix('r') {
        (value, previous)
    } else if let Some(value) = raw.strip_suffix('R') {
        (value, previous.saturating_add(extent))
    } else {
        (raw, origin)
    };
    Ok(crate::formula::integer(offset)?.saturating_add(base))
}

fn update_measures(
    ini: &Ini,
    values: &mut Cow<'_, Readings>,
    target: &Target,
    view: View<'_>,
) -> Result<()> {
    let names: Vec<_> = ini
        .sections
        .iter()
        .filter(|(_, options)| options.contains_key("measure"))
        .map(|(name, _)| name.to_ascii_lowercase())
        .filter(|name| values.contains_key(name) && target_matches(ini, name, target))
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let mut updates = Vec::new();
    for name in names {
        if let Ok(Some(update)) = crate::measure::preview_update(
            ini,
            values.as_ref(),
            &name,
            view.clock,
            view.counter,
            view.custom,
        ) {
            updates.push(update);
        }
    }
    if !updates.is_empty() {
        let values = values.to_mut();
        for (name, reading) in updates {
            values.insert(name, reading);
        }
    }
    Ok(())
}

fn update_meters(
    ini: &mut Cow<'_, Ini>,
    values: &Readings,
    target: &Target,
    view: View<'_>,
    texts: &HashMap<String, String>,
) -> Result<()> {
    let order: Vec<_> = ini
        .sections
        .iter()
        .filter(|(_, options)| options.contains_key("meter"))
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect();
    let matched: Vec<_> = order
        .iter()
        .filter(|name| target_matches(ini.as_ref(), name, target))
        .cloned()
        .collect();
    if matched.is_empty() {
        return Ok(());
    }
    let matched_set: HashSet<_> = matched.iter().cloned().collect();
    let ini = ini.to_mut();
    let mut deltas = Vec::new();
    for name in matched {
        let mut options = crate::section::resolve_with_custom(ini, &name, values, view.custom)?;
        if options
            .get("meter")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("string"))
            && let Some(text) = texts.get(&name)
        {
            options.insert("text".into(), text.clone());
        }
        let old_anchor = ini.anchors.get(&name).copied().unwrap_or([0, 0]);
        let old_bounds = ini.meters.get(&name).copied().unwrap_or([0, 0, 0, 0]);
        let old_size = ini
            .meter_sizes
            .get(&name)
            .copied()
            .unwrap_or([old_bounds[2], old_bounds[3]]);
        let [left, top, right, bottom] = padding(&options)?;
        let padding = [left + right, top + bottom];
        let mut size = old_size;
        let kind = options.get("meter").map(String::as_str).unwrap_or_default();
        if !kind.eq_ignore_ascii_case("string")
            && !kind.eq_ignore_ascii_case("textedit")
            && let Some((w, h)) = crate::meter::preview_size(&options, values)?
        {
            size = [w as i32, h as i32];
        } else {
            if (kind.eq_ignore_ascii_case("string") || kind.eq_ignore_ascii_case("textedit"))
                && let Some(measure) = view.measure
                && let Some(preview) = crate::meter::preview_string(
                    &options,
                    values,
                    old_size,
                    ini.accurate_text(),
                    measure,
                )?
            {
                size = preview;
            }
            if let Some(raw) = options.get("w") {
                size[0] = (crate::formula::number(raw)? as i32).saturating_add(padding[0]);
            }
            if let Some(raw) = options.get("h") {
                size[1] = (crate::formula::number(raw)? as i32).saturating_add(padding[1]);
            }
        }
        let hidden = options.get("hidden").is_some_and(|value| value == "1");
        let container = options
            .get("container")
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
        let origin = container
            .as_ref()
            .and_then(|container| ini.anchors.get(container))
            .copied()
            .unwrap_or([0, 0]);
        let previous = meter_previous(ini, &order, &name, container.as_deref());
        let (px, py, pw, ph) = previous.map_or((origin[0], origin[1], 0, 0), |previous| {
            let anchor = ini.anchors.get(&previous).copied().unwrap_or([0, 0]);
            let bounds = ini.meters.get(&previous).copied().unwrap_or([0, 0, 0, 0]);
            (anchor[0], anchor[1], bounds[2], bounds[3])
        });
        let mut anchor = old_anchor;
        if let Some(raw) = options.get("x") {
            anchor[0] = meter_coordinate(raw, px, pw, origin[0])?;
        }
        if let Some(raw) = options.get("y") {
            anchor[1] = meter_coordinate(raw, py, ph, origin[1])?;
        }
        let offset = meter_offset(&options, "w", size[0]);
        let offset_y = meter_offset(&options, "h", size[1]);
        let bounds = [
            anchor[0].saturating_sub(offset),
            anchor[1].saturating_sub(offset_y),
            if hidden { 0 } else { size[0] },
            if hidden { 0 } else { size[1] },
        ];
        ini.meter_sizes.insert(name.clone(), size);
        ini.anchors.insert(name.clone(), anchor);
        ini.meters.insert(name.clone(), bounds);
        let dx = anchor[0].saturating_sub(old_anchor[0]);
        let dy = anchor[1].saturating_sub(old_anchor[1]);
        if dx != 0 || dy != 0 {
            deltas.push((name, dx, dy));
        }
    }
    for (parent, dx, dy) in deltas {
        let children: Vec<_> = ini
            .sections
            .iter()
            .filter(|(_, options)| {
                options
                    .get("container")
                    .is_some_and(|container| container.trim().eq_ignore_ascii_case(&parent))
            })
            .map(|(name, _)| name.to_ascii_lowercase())
            .filter(|name| !matched_set.contains(name))
            .collect();
        for child in children {
            if let Some(anchor) = ini.anchors.get_mut(&child) {
                anchor[0] = anchor[0].saturating_add(dx);
                anchor[1] = anchor[1].saturating_add(dy);
            }
            if let Some(bounds) = ini.meters.get_mut(&child) {
                bounds[0] = bounds[0].saturating_add(dx);
                bounds[1] = bounds[1].saturating_add(dy);
            }
        }
    }
    Ok(())
}

fn apply_side_effects(
    bang: &Bang,
    view: View<'_>,
    state: &Bindings<'_>,
    sink: &CommandSink<'_>,
) -> Result<bool> {
    match bang {
        Bang::Variable(key, value) => {
            let value = if value.starts_with('(') && value.ends_with(')') {
                number(value)
                    .map(format_result)
                    .unwrap_or_else(|_| value.clone())
            } else {
                value.clone()
            };
            state
                .ini
                .borrow_mut()
                .to_mut()
                .section_mut("variables")
                .insert(key.clone(), value);
        }
        Bang::Option(target, key, value) => {
            let rainmeter = matches!(
                target,
                Target::Name(name) if name.eq_ignore_ascii_case("rainmeter")
            );
            if !rainmeter {
                let names = {
                    let ini = state.ini.borrow();
                    matching_sections(&ini, target)
                };
                let mut ini = state.ini.borrow_mut();
                let ini = ini.to_mut();
                for name in names {
                    let opts = ini.section_mut(&name);
                    if value.is_empty() {
                        opts.remove(key);
                    } else {
                        opts.insert(key.clone(), value.clone());
                    }
                }
            } else if key.starts_with("context") {
                let mut ini = state.ini.borrow_mut();
                let opts = ini.to_mut().section_mut("rainmeter");
                if value.is_empty() {
                    opts.remove(key);
                } else {
                    opts.insert(key.clone(), value.clone());
                }
            }
        }
        Bang::Move(target, x, y) => {
            let x = number(x)? as i32;
            let y = number(y)? as i32;
            let mut ini = state.ini.borrow_mut();
            move_meters(ini.to_mut(), target, x, y)?;
        }
        Bang::Visibility(target, switch) => {
            let keys = {
                let ini = state.ini.borrow();
                matching_meters(&ini, target)
            };
            let mut ini = state.ini.borrow_mut();
            let ini = ini.to_mut();
            for key in keys {
                let hidden = switch.apply(
                    ini.section(&key)
                        .ok()
                        .and_then(|options| options.get("hidden"))
                        .is_some_and(|value| value == "1"),
                );
                ini.section_mut(&key)
                    .insert("hidden".into(), u8::from(hidden).to_string());
                if let Some(bounds) = ini.meters.get_mut(&key) {
                    if hidden {
                        bounds[2] = 0;
                        bounds[3] = 0;
                    } else if let Some(size) = ini.meter_sizes.get(&key).copied() {
                        bounds[2] = size[0];
                        bounds[3] = size[1];
                    }
                }
            }
        }
        Bang::MeasureState(target, key, switch) => {
            let names: Vec<_> = {
                let ini = state.ini.borrow();
                let values = state.values.borrow();
                values
                    .keys()
                    .filter(|name| target_matches(&ini, name, target))
                    .cloned()
                    .collect()
            };
            let mut ini = state.ini.borrow_mut();
            let ini = ini.to_mut();
            for name in names {
                let current = ini
                    .section(&name)
                    .ok()
                    .and_then(|options| options.get(*key))
                    .is_some_and(|value| value == "1");
                ini.section_mut(&name).insert(
                    (*key).to_owned(),
                    u8::from(switch.apply(current)).to_string(),
                );
            }
        }
        Bang::Window(WindowAction::Move(x, y)) => {
            state.ini.borrow_mut().to_mut().set_window_position(*x, *y);
        }
        Bang::Write(change) => {
            if view.allow_writes {
                let ini = state.ini.borrow();
                if let Err(error) = crate::persist::write(ini.as_ref(), change) {
                    let message = format!("WriteKeyValue: {error:#}");
                    crate::debug::push_log("Error", view.section.to_owned(), message.clone());
                    eprintln!("[{}] {message}", view.section);
                }
            }
        }
        Bang::MeterText(target, text) => {
            let keys = {
                let ini = state.ini.borrow();
                matching_meters(&ini, target)
            };
            let mut texts = state.texts.borrow_mut();
            for key in keys {
                texts.insert(key, text.clone());
            }
        }
        Bang::UpdateMeasure(target) => {
            let ini = state.ini.borrow();
            let mut values = state.values.borrow_mut();
            update_measures(&ini, &mut values, target, view)?;
        }
        Bang::UpdateMeter(target) => {
            let mut ini = state.ini.borrow_mut();
            let values = state.values.borrow();
            let texts = state.texts.borrow();
            update_meters(&mut ini, values.as_ref(), target, view, &texts)?;
        }
        Bang::Command(name, action) => {
            if let Some(runner) = view.scripts
                && runner.command_measure(name, action, view, state, sink)?
            {
                return Ok(true);
            }
        }
        Bang::CommandGroup(group, action) => {
            let Some(runner) = view.scripts else {
                return Ok(false);
            };
            let names: Vec<_> = {
                let ini = state.ini.borrow();
                let target = Target::Group(group.clone());
                ini.sections
                    .iter()
                    .filter(|(_, options)| options.contains_key("measure"))
                    .map(|(name, _)| name.clone())
                    .filter(|name| target_matches(&ini, name, &target))
                    .collect()
            };
            for name in names {
                if runner.command_measure(&name, action, view, state, sink)? {
                    continue;
                }
                sink.push(
                    name.len().saturating_add(action.len()),
                    Command::Parsed(Box::new(Bang::CommandGroupMember(name, action.clone()))),
                )?;
            }
            return Ok(true);
        }
        _ => {}
    }
    Ok(false)
}

fn command(
    args: &[String],
    view: View<'_>,
    state: &Bindings<'_>,
    sink: &CommandSink<'_>,
) -> Result<()> {
    if let [raw] = args {
        let expanded = {
            let ini = state.ini.borrow();
            ini.expand(raw, view.caller)?
        };
        if expanded.contains("[&") {
            sink.push(expanded.len(), Command::Raw(expanded))?;
            return Ok(());
        }
        match crate::bang::split(&expanded) {
            Ok(commands) if !commands.is_empty() => {
                for raw in commands {
                    if raw.contains("[&") {
                        sink.push(raw.len(), Command::Raw(raw.to_owned()))?;
                        continue;
                    }
                    let parsed = {
                        let ini = state.ini.borrow();
                        let values = state.values.borrow();
                        Bang::parse_input_with_custom(
                            raw,
                            view.caller,
                            values.as_ref(),
                            ini.as_ref(),
                            None,
                            None,
                        )
                    };
                    match parsed {
                        Ok(bang) => {
                            if !apply_side_effects(&bang, view, state, sink)? {
                                sink.push(raw.len(), Command::Raw(raw.to_owned()))?;
                            }
                        }
                        Err(_) => sink.push(raw.len(), Command::Raw(raw.to_owned()))?,
                    }
                }
            }
            _ => {
                sink.push(expanded.len(), Command::Raw(expanded))?;
            }
        }
        return Ok(());
    }
    if !args.first().is_some_and(|arg| arg.starts_with('!')) {
        sink.push(0, Command::Raw(String::new()))?;
        return Ok(());
    }
    let mut expanded = Vec::with_capacity(args.len());
    expanded.push(args[0].clone());
    {
        let ini = state.ini.borrow();
        for arg in &args[1..] {
            expanded.push(ini.expand_variables(arg, "")?);
        }
    }
    let args: Vec<_> = expanded.iter().map(String::as_str).collect();
    let bang = Bang::from_resolved_tokens(&args, view.caller)?;
    if !apply_side_effects(&bang, view, state, sink)? {
        sink.push(
            expanded.iter().map(String::len).sum(),
            Command::Parsed(Box::new(bang)),
        )?;
    }
    Ok(())
}

fn fixed(value: f64, decimals: i32) -> String {
    let precision = decimals.clamp(0, 100) as usize;
    format!("{value:.precision$}")
}

fn formatted_value(
    reading: &crate::measure::Reading,
    auto_scale: i32,
    scale: f64,
    decimals: i32,
    percentual: bool,
) -> String {
    if percentual {
        return fixed(100.0 * reading.fraction, decimals);
    }
    if auto_scale != 0 {
        let (base, minimum_kilo): (f64, bool) = match auto_scale {
            2 | 102 => (1000.0, auto_scale == 102),
            101 => (1024.0, true),
            _ => (1024.0, false),
        };
        let table = [base.powi(4), base.powi(3), base.powi(2), base];
        let (value, suffix) = if reading.value >= table[0] {
            (reading.value / table[0], " T")
        } else if reading.value >= table[1] {
            (reading.value / table[1], " G")
        } else if reading.value >= table[2] {
            (reading.value / table[2], " M")
        } else if minimum_kilo || reading.value >= table[3] {
            (reading.value / table[3], " k")
        } else {
            (reading.value, " ")
        };
        return format!("{}{suffix}", fixed(value, decimals));
    }
    let value = reading.value / scale;
    if decimals == -1 {
        let text = fixed(value, 5);
        return text.trim_end_matches('0').trim_end_matches('.').to_owned();
    }
    fixed(value, decimals)
}

fn evaluate_formula(text: &str, values: &Readings) -> Option<f64> {
    if !(text.starts_with('(') && text.ends_with(')')) {
        return None;
    }
    Formula::parse(text)
        .ok()?
        .eval(&mut |name| Ok(values.get(name).context("missing measure")?.value))
        .ok()
}

fn hex_digit(byte: u8) -> u8 {
    match byte {
        b'0'..=b'9' => byte - b'0',
        b'a'..=b'f' => byte - b'a' + 10,
        _ => byte - b'A' + 10,
    }
}

fn parse_float_prefix(raw: &str) -> Option<f64> {
    let text = raw.trim_start_matches(|c: char| c.is_ascii_whitespace());
    if text.is_empty() {
        return None;
    }
    let bytes = text.as_bytes();
    let mut index = 0;
    let negative = match bytes[0] {
        b'-' => {
            index = 1;
            true
        }
        b'+' => {
            index = 1;
            false
        }
        _ => false,
    };
    let rest = &text[index..];
    let lower = rest.to_ascii_lowercase();
    if lower.starts_with("infinity") || lower.starts_with("inf") {
        let value = f64::INFINITY;
        return Some(if negative { -value } else { value });
    }
    if lower.starts_with("nan") {
        return Some(f64::NAN);
    }
    if rest.starts_with("0x") || rest.starts_with("0X") {
        let mut i = index + 2;
        let mut digits_before = 0usize;
        let mut digits_after = 0usize;
        let mut mantissa = 0.0f64;
        while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
            mantissa = mantissa * 16.0 + f64::from(hex_digit(bytes[i]));
            digits_before += 1;
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                mantissa = mantissa * 16.0 + f64::from(hex_digit(bytes[i]));
                digits_after += 1;
                i += 1;
            }
        }
        if digits_before + digits_after > 0 {
            let mut exponent = 0i32;
            if i < bytes.len() && matches!(bytes[i], b'p' | b'P') {
                let mut j = i + 1;
                if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
                    j += 1;
                }
                let exponent_start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > exponent_start {
                    exponent = text[i + 1..j]
                        .parse::<i32>()
                        .unwrap_or(if bytes[i + 1] == b'-' {
                            i32::MIN / 2
                        } else {
                            i32::MAX / 2
                        });
                }
            }
            let value = mantissa * 16f64.powi(-(digits_after as i32)) * 2f64.powi(exponent);
            if !value.is_finite() {
                return None;
            }
            return Some(if negative { -value } else { value });
        }
    }
    let mut i = index;
    let mut digits_before = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
        digits_before += 1;
    }
    let mut digits_after = 0usize;
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
            digits_after += 1;
        }
    }
    if digits_before + digits_after == 0 {
        return Some(0.0);
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let mut j = i + 1;
        if j < bytes.len() && matches!(bytes[j], b'+' | b'-') {
            j += 1;
        }
        let exponent_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exponent_start {
            i = j;
        }
    }
    let value = text[..i].parse::<f64>().ok()?;
    value.is_finite().then_some(value)
}

fn read_float(raw: &str, fallback: f64, values: &Readings) -> f64 {
    if raw.starts_with('(') {
        if let Some(value) = evaluate_formula(raw, values) {
            return value;
        }
    } else if !raw.is_empty()
        && let Some(value) = parse_float_prefix(raw)
    {
        return value;
    }
    fallback
}

fn decode_text_file(bytes: &[u8], fallback: engine::Encoding) -> (String, Option<&'static str>) {
    let (text, encoding) = if let Some(data) = bytes.strip_prefix(&[0xff, 0xfe]) {
        let (pairs, _) = data.as_chunks::<2>();
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        (String::from_utf16_lossy(&units), Some("UTF-16"))
    } else if let Some(data) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        (String::from_utf8_lossy(data).into_owned(), Some("UTF-8"))
    } else if fallback == engine::Encoding::Ansi {
        (super::super::run::ansi_to_string(bytes), None)
    } else {
        (String::from_utf8_lossy(bytes).into_owned(), None)
    };
    let text = text.split('\u{1a}').next().unwrap_or("");
    (text.replace("\r\n", "\n"), encoding)
}

fn resolved_path(view: View<'_>, raw: &str) -> Option<(PathBuf, String)> {
    if raw.is_empty() {
        return Some((PathBuf::new(), String::new()));
    }
    let dir = view.ini.variable("currentpath")?;
    let path = Path::new(dir).join(raw);
    let display = path.to_string_lossy().into_owned();
    Some((path, display))
}

fn rename(view: View<'_>, from: &str, to: &str) -> Result<(), i32> {
    use std::os::windows::fs::MetadataExt;
    use windows::{
        Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, MoveFileW},
        core::HSTRING,
    };
    let resolve = |raw: &str| {
        let (path, _) = resolved_path(view, raw).ok_or(2)?;
        let stream = path.components().any(|part| {
            matches!(part, std::path::Component::Normal(s) if s.to_string_lossy().contains(':'))
        });
        if !crate::config::local_path(&path) || raw.contains('\0') || stream {
            return Err(13);
        }
        Ok(path)
    };
    let source = resolve(from)?;
    let destination = resolve(to)?;
    let root = Path::new(view.ini.variable("rootconfigpath").ok_or(2)?)
        .canonicalize()
        .map_err(|_| 2)?;
    let original = source.canonicalize().map_err(|_| 2)?;
    if !original.starts_with(&root) {
        return Err(2);
    }
    if source == destination {
        return Ok(());
    }
    if !view.allow_writes
        || original == root
        || source.symlink_metadata().map_err(|_| 2)?.file_attributes()
            & FILE_ATTRIBUTE_REPARSE_POINT.0
            != 0
    {
        return Err(13);
    }
    let parent = destination
        .parent()
        .ok_or(13)?
        .canonicalize()
        .map_err(|_| 2)?;
    if !parent.starts_with(&root) {
        return Err(13);
    }
    let target = parent.join(destination.file_name().ok_or(13)?);
    let old = HSTRING::from(original.as_os_str());
    let new = HSTRING::from(target.as_os_str());
    // SAFETY: both canonical path buffers remain live through the synchronous, non-replacing move.
    unsafe { MoveFileW(&old, &new) }.map_err(|error| match error.code().0 as u32 & 0xffff {
        2 | 3 => 2,
        80 | 183 => 17,
        _ => 13,
    })
}

fn read_file(view: View<'_>, raw: &str) -> Result<Vec<u8>, String> {
    let (path, display) = resolved_path(view, raw).ok_or_else(|| raw.to_owned())?;
    let root = view
        .ini
        .variable("rootconfigpath")
        .and_then(|root| Path::new(root).canonicalize().ok())
        .ok_or_else(|| display.clone())?;
    let target = path.canonicalize().map_err(|_| display.clone())?;
    if !target.starts_with(&root) || !target.is_file() {
        return Err(display);
    }
    fs::read(target).map_err(|_| display)
}

fn encode_text_file(text: &str, encoding: Option<&str>, append: bool) -> Result<Vec<u8>, String> {
    enum Encoding {
        Utf8,
        Utf8Raw,
        Ansi,
        Utf16,
    }
    let encoding = match encoding {
        None => Encoding::Utf8,
        Some(name) if name.eq_ignore_ascii_case("UTF-8") => Encoding::Utf8,
        Some("UTF-8-RAW") => Encoding::Utf8Raw,
        Some(name) if name.eq_ignore_ascii_case("ANSI") => Encoding::Ansi,
        Some(name) if name.eq_ignore_ascii_case("UTF-16") => Encoding::Utf16,
        Some(name) => return Err(format!("Unknown encoding: {name}")),
    };
    let normalized = text.replace("\r\n", "\n").replace('\n', "\r\n");
    Ok(match encoding {
        Encoding::Utf8 if !append => {
            let mut bytes = vec![0xef, 0xbb, 0xbf];
            bytes.extend_from_slice(normalized.as_bytes());
            bytes
        }
        Encoding::Utf8 | Encoding::Utf8Raw => normalized.into_bytes(),
        Encoding::Ansi => super::super::run::string_to_ansi(&normalized),
        Encoding::Utf16 => {
            let mut bytes = if append { Vec::new() } else { vec![0xff, 0xfe] };
            for unit in normalized.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
    })
}

fn write_file(view: View<'_>, raw: &str, bytes: &[u8], append: bool) -> Result<(), String> {
    let (path, display) =
        resolved_path(view, raw).ok_or_else(|| format!("Unable to write file: {raw}"))?;
    let fail = || format!("Unable to write file: {display}");
    if !view.allow_writes {
        return Err(fail());
    }
    let root = view
        .ini
        .variable("rootconfigpath")
        .and_then(|root| Path::new(root).canonicalize().ok())
        .ok_or_else(fail)?;
    let target = if fs::symlink_metadata(&path).is_ok() {
        let target = path.canonicalize().map_err(|_| fail())?;
        if !target.starts_with(&root) {
            return Err(fail());
        }
        target
    } else {
        let parent = path
            .parent()
            .ok_or_else(fail)?
            .canonicalize()
            .map_err(|_| fail())?;
        if !parent.starts_with(&root) {
            return Err(fail());
        }
        parent.join(path.file_name().ok_or_else(fail)?)
    };
    if append {
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(target)
            .and_then(|mut file| file.write_all(bytes))
            .map_err(|_| fail())
    } else {
        fs::write(target, bytes).map_err(|_| fail())
    }
}

fn lua_argument(
    lua: &Lua,
    value: Option<&Value>,
    encodings: &engine::Encodings,
) -> mlua::Result<String> {
    let Some(value) = value else {
        return Ok(String::new());
    };
    let Some(value) = lua.coerce_string(value.clone())? else {
        return Ok(String::new());
    };
    let bytes = value.as_bytes();
    engine::decode(&bytes, engine::current(encodings))
}

fn lua_optional_argument(
    lua: &Lua,
    value: Option<&Value>,
    encodings: &engine::Encodings,
) -> mlua::Result<Option<String>> {
    let Some(value) = value else {
        return Ok(None);
    };
    if matches!(value, Value::Nil) {
        return Ok(None);
    }
    let Some(value) = lua.coerce_string(value.clone())? else {
        return Ok(None);
    };
    let bytes = value.as_bytes();
    Ok(Some(engine::decode(&bytes, engine::current(encodings))?))
}

pub(super) fn with_bindings<T>(
    lua: &Lua,
    api: &Table,
    encodings: &engine::Encodings,
    view: View<'_>,
    state: &Bindings<'_>,
    sink: &CommandSink<'_>,
    run: impl FnOnce(&Lua) -> mlua::Result<T>,
) -> mlua::Result<T> {
    let ini = &state.ini;
    let values = &state.values;
    let texts = &state.texts;
    let logged = Cell::new(0);
    let included = Cell::new(0);
    lua.scope(|scope| {
        let call_api = lua.create_table()?;
        {
            let api = &call_api;
            api.raw_set(
                "find",
                scope.create_function(|lua, (key, meter): (LuaText, bool)| {
                    let key = key.decode(encodings)?;
                    let key = key.to_ascii_lowercase();
                    let found = if meter {
                        view.ini.meters.contains_key(&key)
                    } else {
                        values.borrow().contains_key(&key)
                    };
                    found
                        .then(|| encode(lua, view.ini.spelling(&key), encodings))
                        .transpose()
                })?,
            )?;
            api.raw_set(
                "variable",
                scope.create_function(|lua, key: LuaText| {
                    let key = key.decode(encodings)?;
                    if key.eq_ignore_ascii_case("CURRENTSECTION") {
                        return Ok(Some(encode(
                            lua,
                            view.ini.spelling(view.caller),
                            encodings,
                        )?));
                    }
                    let value = ini
                        .borrow()
                        .variable(&key.to_ascii_lowercase())
                        .map(str::to_owned);
                    value
                        .map(|value| encode(lua, &value, encodings))
                        .transpose()
                })?,
            )?;
            api.raw_set(
                "option",
                scope.create_function(|lua, (name, key, replace): (LuaText, LuaText, bool)| {
                    let name = name.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let result = {
                        let ini = ini.borrow();
                        let values = values.borrow();
                        let section = name.to_ascii_lowercase();
                        let caller = ini.spelling(&section).to_owned();
                        let mut options = ini.resolve_raw(&section, replace)?;
                        options.remove(&key.to_ascii_lowercase()).map(|s| {
                            if replace {
                                match view.custom {
                                    Some(custom) => {
                                        expand_custom_in(&caller, &s, &values, &ini, custom)
                                    }
                                    None => expand_in(&caller, &s, &values, &ini),
                                }
                            } else {
                                s
                            }
                        })
                    };
                    result
                        .map(|value| encode(lua, &value, encodings))
                        .transpose()
                })?,
            )?;
            api.raw_set(
                "replace",
                scope.create_function(|lua, text: LuaText| {
                    let text = text.decode(encodings)?;
                    let resolved = {
                        let ini = ini.borrow();
                        let values = values.borrow();
                        let resolved = ini.expand(&text, view.caller)?;
                        match view.custom {
                            Some(custom) => {
                                expand_custom_in(view.caller, &resolved, &values, &ini, custom)
                            }
                            None => expand_in(view.caller, &resolved, &values, &ini),
                        }
                    };
                    encode(lua, &resolved, encodings)
                })?,
            )?;
            api.raw_set(
                "formula",
                scope.create_function(|_, text: LuaText| {
                    let text = text.decode(encodings)?;
                    Ok(evaluate_formula(&text, &values.borrow()))
                })?,
            )?;
            api.raw_set(
                "float",
                scope.create_function(|_, (raw, fallback): (LuaText, f64)| {
                    let raw = raw.decode(encodings)?;
                    Ok(read_float(&raw, fallback, &values.borrow()))
                })?,
            )?;
            api.raw_set(
                "number",
                scope.create_function(|_, (name, key): (LuaText, LuaText)| {
                    let name = name.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let values = values.borrow();
                    let reading = values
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
                scope.create_function(
                    |lua,
                     (name, auto_scale, scale, decimals, percentual): (
                        LuaText,
                        f64,
                        f64,
                        f64,
                        bool,
                    )| {
                        let name = name.decode(encodings)?;
                        let values = values.borrow();
                        let reading = values
                            .get(&name.to_ascii_lowercase())
                            .context("missing measure")?;
                        let text = match &reading.text {
                            Some(text) => text.clone(),
                            None => reading.substitutions.apply(formatted_value(
                                reading,
                                auto_scale as i32,
                                scale,
                                decimals as i32,
                                percentual,
                            ))?,
                        };
                        encode(lua, &text, encodings)
                    },
                )?,
            )?;
            api.raw_set(
                "bounds",
                scope.create_function(|_, (key, i, absolute): (LuaText, usize, bool)| {
                    let key = key.decode(encodings)?;
                    let ini = ini.borrow();
                    let key = key.to_ascii_lowercase();
                    let value = if absolute && i < 2 {
                        ini.anchors
                            .get(&key)
                            .and_then(|v| v.get(i))
                            .or_else(|| ini.meters.get(&key).and_then(|v| v.get(i)))
                    } else {
                        ini.meters.get(&key).and_then(|v| v.get(i))
                    };
                    Ok(value.copied().unwrap_or(0))
                })?,
            )?;
            api.raw_set(
                "absolute",
                scope.create_function(|lua, path: LuaText| {
                    let path = path.decode(encodings)?;
                    let resolved = resolved_path(view, &path)
                        .map(|(_, display)| display)
                        .unwrap_or(path);
                    encode(lua, &resolved, encodings)
                })?,
            )?;
            api.raw_set(
                "rename",
                scope.create_function(|lua, (from, to): (LuaText, LuaText)| {
                    let from = from.decode(encodings)?;
                    let to = to.decode(encodings)?;
                    let values = match rename(view, &from, &to) {
                        Ok(()) => vec![Value::Boolean(true)],
                        Err(code) => {
                            let reason = match code {
                                2 => "No such file or directory",
                                17 => "File exists",
                                _ => "Permission denied",
                            };
                            vec![
                                Value::Nil,
                                Value::String(encode(
                                    lua,
                                    &format!("{from}: {reason}"),
                                    encodings,
                                )?),
                                Value::Integer(code.into()),
                            ]
                        }
                    };
                    Ok(MultiValue::from_vec(values))
                })?,
            )?;
            api.raw_set(
                "read_text_file",
                scope.create_function(|lua, args: Variadic<Value>| {
                    let raw = lua_argument(lua, args.first(), encodings)?;
                    let handle = matches!(args.get(1), Some(Value::Boolean(true)));
                    let fallback = if handle {
                        engine::current(encodings)
                    } else {
                        engine::Encoding::Utf8
                    };
                    let binary = matches!(args.get(2), Some(Value::Boolean(true)));
                    let values = match read_file(view, &raw) {
                        Ok(bytes) if binary => vec![Value::String(lua.create_string(&bytes)?)],
                        Ok(bytes) => {
                            let (text, encoding) = decode_text_file(&bytes, fallback);
                            let mut result = vec![Value::String(encode(lua, &text, encodings)?)];
                            if handle && let Some(encoding) = encoding {
                                result.push(Value::String(lua.create_string(encoding)?));
                            }
                            result
                        }
                        Err(path) => vec![
                            Value::Nil,
                            Value::String(encode(
                                lua,
                                &format!("Unable to read file: {path}"),
                                encodings,
                            )?),
                        ],
                    };
                    Ok(MultiValue::from_vec(values))
                })?,
            )?;
            api.raw_set(
                "write_text_file",
                scope.create_function(|lua, args: Variadic<Value>| {
                    let path = lua_argument(lua, args.first(), encodings)?;
                    let append = matches!(args.get(3), Some(Value::Boolean(true)));
                    let result = if matches!(args.get(4), Some(Value::Boolean(true))) {
                        let Value::String(data) = &args[1] else {
                            return Err(mlua::Error::runtime("expected binary string"));
                        };
                        write_file(view, &path, &data.as_bytes(), append)
                    } else {
                        let text = lua_argument(lua, args.get(1), encodings)?;
                        let encoding = lua_optional_argument(lua, args.get(2), encodings)?;
                        encode_text_file(&text, encoding.as_deref(), append)
                            .and_then(|bytes| write_file(view, &path, &bytes, append))
                    };
                    let (ok, message) = match result {
                        Ok(()) => (true, None),
                        Err(message) => (false, Some(message)),
                    };
                    let mut values = vec![Value::Boolean(ok)];
                    if let Some(message) = message {
                        values.push(Value::String(encode(lua, &message, encodings)?));
                    }
                    Ok(MultiValue::from_vec(values))
                })?,
            )?;
            api.raw_set(
                "include",
                scope.create_function(|lua, path: LuaText| {
                    let path = path.decode(encodings)?;
                    included.set(included.get() + 1);
                    if included.get() > 32 {
                        return Err(mlua::Error::runtime("Lua include limit exceeded"));
                    }
                    let source = match engine::include(view.ini, &path) {
                        Ok(source) => source,
                        Err(_) => {
                            let message = format!("Unable to open the file: {path}");
                            eprintln!("[{}] {message}", view.section);
                            crate::debug::push_log("Error", view.section.to_owned(), message);
                            return Ok(MultiValue::new());
                        }
                    };
                    let engine::Source { bytes, encoding } = source;
                    let chunk = match lua
                        .load(bytes)
                        .set_name(path.as_str())
                        .set_mode(ChunkMode::Text)
                        .into_function()
                    {
                        Ok(chunk) => chunk,
                        Err(error) => {
                            let message = format!("{error:#}");
                            eprintln!("[{}] {message}", view.section);
                            crate::debug::push_log("Error", view.section.to_owned(), message);
                            return Ok(MultiValue::new());
                        }
                    };
                    let _encoding = engine::EncodingGuard::new(encodings, encoding);
                    chunk.call::<MultiValue>(())
                })?,
            )?;
            api.raw_set(
                "log",
                scope.create_function(|_, text: LuaText| {
                    let text = text.decode(encodings)?;
                    if logged.get() < 20 {
                        let text = text.chars().take(2048).collect::<String>();
                        eprintln!("[{}] {}", view.section, text);
                        crate::debug::push_log("Debug", view.section.to_owned(), text);
                        logged.set(logged.get() + 1);
                    }
                    Ok(())
                })?,
            )?;
            api.raw_set(
                "bang",
                scope.create_function(|lua, args: Variadic<Value>| {
                    let args = args
                        .iter()
                        .map(|value| lua_argument(lua, Some(value), encodings))
                        .collect::<mlua::Result<Vec<_>>>()?;
                    match command(&args, view, state, sink) {
                        Ok(()) => Ok(()),
                        Err(error) => {
                            if super::is_limit_anyhow(&error) {
                                let limit = error
                                    .chain()
                                    .find_map(|cause| cause.downcast_ref::<mlua::Error>())
                                    .filter(|cause| super::is_limit_error(cause))
                                    .cloned();
                                return Err(limit.unwrap_or_else(|| {
                                    mlua::Error::runtime(format!("{error:#}"))
                                }));
                            }
                            let message = format!("{error:#}");
                            if logged.get() < 20 {
                                eprintln!(
                                    "[{}] {}",
                                    view.section,
                                    message.chars().take(2048).collect::<String>()
                                );
                                logged.set(logged.get() + 1);
                            }
                            crate::debug::push_log("Error", view.section.to_owned(), message);
                            Ok(())
                        }
                    }
                })?,
            )?;
            api.raw_set(
                "set_variable",
                scope.create_function(|_, (key, value): (LuaText, LuaText)| {
                    let key = key.decode(encodings)?;
                    let value = value.decode(encodings)?;
                    let key = key.to_ascii_lowercase();
                    let size = key.len() + value.len();
                    let bang = Bang::Variable(key, value);
                    apply_side_effects(&bang, view, state, sink)?;
                    sink.push(size, Command::Parsed(Box::new(bang)))
                })?,
            )?;
            api.raw_set(
                "set_option",
                scope.create_function(|_, (target, key, value): (LuaText, LuaText, LuaText)| {
                    let target = target.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let value = value.decode(encodings)?;
                    let target = option_target(&target, false);
                    let key = key.to_ascii_lowercase();
                    let size = key.len() + value.len();
                    let bang = Bang::Option(target, key, value);
                    apply_side_effects(&bang, view, state, sink)?;
                    sink.push(size, Command::Parsed(Box::new(bang)))
                })?,
            )?;
            api.raw_set(
                "set_option_group",
                scope.create_function(|_, (target, key, value): (LuaText, LuaText, LuaText)| {
                    let target = target.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let value = value.decode(encodings)?;
                    let target = option_target(&target, true);
                    let key = key.to_ascii_lowercase();
                    let size = key.len() + value.len();
                    let bang = Bang::Option(target, key, value);
                    apply_side_effects(&bang, view, state, sink)?;
                    sink.push(size, Command::Parsed(Box::new(bang)))
                })?,
            )?;
            api.raw_set(
                "set_meter_size",
                scope.create_function(|_, (name, key, value): (LuaText, LuaText, f64)| {
                    let name = name.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let key = key.to_ascii_lowercase();
                    let stored = {
                        let mut ini = ini.borrow_mut();
                        set_meter_size(ini.to_mut(), &name, &key, value.trunc() as i32)?
                    };
                    sink.push(
                        stored.len(),
                        Command::Parsed(Box::new(Bang::MeterOption(
                            Target::Name(name),
                            key,
                            stored,
                        ))),
                    )
                })?,
            )?;
            api.raw_set(
                "set_meter_position",
                scope.create_function(|_, (name, key, value): (LuaText, LuaText, f64)| {
                    let name = name.decode(encodings)?;
                    let key = key.decode(encodings)?;
                    let key = key.to_ascii_lowercase();
                    let stored = {
                        let mut ini = ini.borrow_mut();
                        set_meter_position(ini.to_mut(), &name, &key, value.trunc() as i32)?
                    };
                    sink.push(
                        stored.len(),
                        Command::Parsed(Box::new(Bang::MeterOption(
                            Target::Name(name),
                            key,
                            stored,
                        ))),
                    )
                })?,
            )?;
            api.raw_set(
                "fade",
                scope.create_function(|_, (from, to): (f64, f64)| {
                    let from = from.clamp(0.0, 255.0) as u8;
                    let to = to.clamp(0.0, 255.0) as u8;
                    sink.push(
                        8,
                        Command::Parsed(Box::new(Bang::Window(WindowAction::Fade(from, to)))),
                    )
                })?,
            )?;
            api.raw_set(
                "set_text",
                scope.create_function(|_, (name, text): (LuaText, LuaText)| {
                    let name = name.decode(encodings)?;
                    let text = text.decode(encodings)?;
                    let key = name.to_ascii_lowercase();
                    let kind = {
                        let ini = ini.borrow();
                        let Ok(mut options) = ini.resolve(&key) else {
                            return Ok(());
                        };
                        options.remove("meter").unwrap_or_default()
                    };
                    if kind.eq_ignore_ascii_case("string") {
                        texts.borrow_mut().insert(key, text.clone());
                        sink.push(
                            text.len(),
                            Command::Parsed(Box::new(Bang::MeterText(Target::Name(name), text))),
                        )?;
                    } else if kind.eq_ignore_ascii_case("textedit") {
                        sink.push(
                            text.len(),
                            Command::Parsed(Box::new(Bang::TextEdit(
                                name,
                                TextEdit::SetText(text),
                            ))),
                        )?;
                    }
                    Ok(())
                })?,
            )?;
        }
        let dispatch = lua.create_table()?;
        dispatch.raw_set("__index", &call_api)?;
        let previous = api.metatable();
        api.set_metatable(Some(dispatch))?;
        let result = run(lua);
        let restored = api.set_metatable(previous);
        match (result, restored) {
            (Ok(value), Ok(())) => Ok(value),
            (Err(error), _) => Err(error),
            (Ok(_), Err(error)) => Err(error),
        }
    })
}
