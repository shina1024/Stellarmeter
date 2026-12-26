use super::{Command, View, api};
use crate::ini::Ini;
use anyhow::{Context, Result, ensure};
use mlua::{Function, HookTriggers, Lua, LuaOptions, StdLib, Table, VmState, chunk::ChunkMode};
use std::{
    cell::RefCell,
    fs::File,
    io::Read,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

mod libraries;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Encoding {
    Ansi,
    Utf8,
}

pub(super) type Encodings = Rc<RefCell<Vec<Encoding>>>;

pub(super) struct Engine {
    lua: Lua,
    pub api: Table,
    pub legacy: bool,
    pub encoding: Encoding,
    budgets: Rc<RefCell<Vec<Budget>>>,
    encodings: Encodings,
}

struct Budget {
    start: Instant,
    remaining: u32,
}

struct BudgetGuard<'a> {
    budgets: &'a Rc<RefCell<Vec<Budget>>>,
}

impl Drop for BudgetGuard<'_> {
    fn drop(&mut self) {
        self.budgets.borrow_mut().pop();
    }
}

pub(super) struct EncodingGuard<'a> {
    encodings: &'a Encodings,
}

impl<'a> EncodingGuard<'a> {
    pub(super) fn new(encodings: &'a Encodings, encoding: Encoding) -> Self {
        encodings.borrow_mut().push(encoding);
        Self { encodings }
    }
}

impl Drop for EncodingGuard<'_> {
    fn drop(&mut self) {
        self.encodings.borrow_mut().pop();
    }
}

pub(super) struct Source {
    pub bytes: Vec<u8>,
    pub encoding: Encoding,
}

pub(super) fn current(encodings: &Encodings) -> Encoding {
    encodings.borrow().last().copied().unwrap_or(Encoding::Utf8)
}

pub(super) fn decode(bytes: &[u8], encoding: Encoding) -> mlua::Result<String> {
    match encoding {
        Encoding::Utf8 => Ok(String::from_utf8_lossy(bytes).into_owned()),
        Encoding::Ansi => Ok(super::super::run::ansi_to_string(bytes)),
    }
}

pub(super) fn encode(lua: &Lua, text: &str, encoding: Encoding) -> mlua::Result<mlua::LuaString> {
    lua.create_string(encode_bytes(text, encoding))
}

pub(super) fn encode_bytes(text: &str, encoding: Encoding) -> Vec<u8> {
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Ansi => super::super::run::string_to_ansi(text),
    }
}

const MAX_SOURCE: u64 = 1024 * 1024;

pub(super) fn include(ini: &Ini, name: &str) -> Result<Source> {
    source(read_file(ini, name, false)?)
}

fn source(bytes: Vec<u8>) -> Result<Source> {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let data = &bytes[2..];
        let (pairs, _) = data.as_chunks::<2>();
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        Ok(Source {
            bytes: String::from_utf16_lossy(&units).into_bytes(),
            encoding: Encoding::Utf8,
        })
    } else if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
        Ok(Source {
            bytes: bytes[3..].to_vec(),
            encoding: Encoding::Utf8,
        })
    } else {
        Ok(Source {
            bytes,
            encoding: Encoding::Ansi,
        })
    }
}

fn read_file(ini: &Ini, name: &str, lua_extension: bool) -> Result<Vec<u8>> {
    let dir = Path::new(
        ini.variable("currentpath")
            .context("missing #CURRENTPATH#")?,
    );
    let root = Path::new(
        ini.variable("rootconfigpath")
            .context("missing #ROOTCONFIGPATH#")?,
    );
    let path = dir.join(name);
    if lua_extension {
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("lua")),
            "expected a .lua file"
        );
    }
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
            StdLib::MATH | StdLib::STRING | StdLib::TABLE | StdLib::OS,
            LuaOptions::default(),
        )?;
        lua.set_memory_limit(16 * 1024 * 1024)?;
        let budgets = Rc::new(RefCell::new(Vec::<Budget>::new()));
        let hook_budgets = Rc::clone(&budgets);
        lua.set_hook(
            HookTriggers::new().every_nth_instruction(4000),
            move |_, _| {
                let mut budgets = hook_budgets.borrow_mut();
                let Some(budget) = budgets.last_mut() else {
                    return Ok(VmState::Continue);
                };
                if budget.remaining == 0 || budget.start.elapsed() > Duration::from_millis(100) {
                    return Err(mlua::Error::runtime(
                        "Lua instruction or time limit exceeded",
                    ));
                }
                budget.remaining -= 1;
                Ok(VmState::Continue)
            },
        )?;
        let globals = lua.globals();
        for key in [
            "dofile",
            "loadfile",
            "load",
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
        let encodings = Rc::new(RefCell::new(Vec::new()));
        libraries::install(&lua, Rc::clone(&encodings))?;
        Ok(Self {
            lua,
            api,
            legacy: false,
            encoding: Encoding::Utf8,
            budgets,
            encodings,
        })
    }

    pub fn compile(&mut self, ini: &Ini, name: &str) -> Result<Function> {
        let source = source(read_file(ini, name, true)?)?;
        self.encoding = source.encoding;
        self.legacy = !ini.syntax_v2 && source.encoding == Encoding::Ansi;
        if source.encoding == Encoding::Utf8 {
            super::utf8::register(&self.lua)?;
        }
        Ok(self
            .lua
            .load(source.bytes)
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
        let state = api::Bindings::new(view);
        let sink = api::CommandSink::new(commands);
        self.run_shared(view, &state, &sink, run)
    }

    pub fn run_shared<T>(
        &self,
        view: View<'_>,
        state: &api::Bindings<'_>,
        sink: &api::CommandSink<'_>,
        run: impl FnOnce(&Lua) -> mlua::Result<T>,
    ) -> Result<T> {
        self.budgets.borrow_mut().push(Budget {
            start: Instant::now(),
            remaining: 250,
        });
        let _guard = BudgetGuard {
            budgets: &self.budgets,
        };
        let _encoding = EncodingGuard::new(&self.encodings, self.encoding);
        let result = api::with_bindings(
            &self.lua,
            &self.api,
            &self.encodings,
            view,
            state,
            sink,
            run,
        );
        result.with_context(|| format!("script [{}]", view.section))
    }
}
