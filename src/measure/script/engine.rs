use super::{Command, View, api};
use crate::ini::{self, Ini};
use anyhow::{Context, Result, ensure};
use mlua::{Function, HookTriggers, Lua, LuaOptions, StdLib, Table, VmState, chunk::ChunkMode};
use std::{
    cell::Cell,
    fs::File,
    io::Read,
    path::Path,
    time::{Duration, Instant},
};

pub(super) struct Engine {
    lua: Lua,
    pub api: Table,
    pub legacy: bool,
}

const MAX_SOURCE: u64 = 1024 * 1024;

pub(super) fn source(ini: &Ini, name: &str) -> Result<String> {
    ini::decode(&read_file(ini, name)?)
}

fn read_file(ini: &Ini, name: &str) -> Result<Vec<u8>> {
    let dir = Path::new(
        ini.variable("currentpath")
            .context("missing #CURRENTPATH#")?,
    );
    let root = Path::new(
        ini.variable("rootconfigpath")
            .context("missing #ROOTCONFIGPATH#")?,
    );
    let path = dir.join(name);
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("lua")),
        "expected a .lua file"
    );
    ensure!(
        !path.to_string_lossy().starts_with(r"\\"),
        "network script paths are not supported"
    );
    let path = path
        .canonicalize()
        .with_context(|| format!("loading {name}"))?;
    ensure!(
        path.starts_with(root.canonicalize()?) && path.is_file(),
        "script outside #ROOTCONFIGPATH#: {name}"
    );
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SOURCE + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_SOURCE, "Lua script exceeds 1 MiB");
    Ok(bytes)
}

impl Engine {
    pub fn new() -> Result<Self> {
        let lua = Lua::new_with(
            StdLib::MATH | StdLib::STRING | StdLib::TABLE,
            LuaOptions::default(),
        )?;
        lua.set_memory_limit(16 * 1024 * 1024)?;
        let globals = lua.globals();
        for key in [
            "dofile",
            "loadfile",
            "load",
            "loadstring",
            "collectgarbage",
            "newproxy",
            "getfenv",
            "setfenv",
            "coroutine",
            "pcall",
            "xpcall",
            "print",
        ] {
            globals.raw_set(key, mlua::Nil)?;
        }
        let api = lua.create_table()?;
        Ok(Self {
            lua,
            api,
            legacy: false,
        })
    }

    pub fn compile(&mut self, ini: &Ini, name: &str) -> Result<Function> {
        let bytes = read_file(ini, name)?;
        self.legacy = !ini.syntax_v2
            && !bytes.starts_with(&[0xef, 0xbb, 0xbf])
            && !bytes.starts_with(&[0xff, 0xfe]);
        Ok(self
            .lua
            .load(ini::decode(&bytes)?)
            .set_name(name)
            .set_mode(ChunkMode::Text)
            .into_function()?)
    }

    pub fn run<T>(
        &self,
        view: View<'_>,
        commands: &mut Vec<Command>,
        run: impl FnOnce(&Lua) -> mlua::Result<T>,
    ) -> Result<T> {
        let start = Instant::now();
        let remaining = Cell::new(250_u32);
        self.lua.set_hook(
            HookTriggers::new().every_nth_instruction(4000),
            move |_, _| {
                let count = remaining.get();
                if count == 0 || start.elapsed() > Duration::from_millis(100) {
                    return Err(mlua::Error::runtime(
                        "Lua instruction or time limit exceeded",
                    ));
                }
                remaining.set(count - 1);
                Ok(VmState::Continue)
            },
        )?;
        let result = api::with_bindings(&self.lua, &self.api, view, commands, run);
        self.lua.remove_hook();
        result.with_context(|| format!("script [{}]", view.section.name))
    }
}
