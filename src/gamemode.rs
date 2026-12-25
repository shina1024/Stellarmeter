use crate::{config, host, ini::Ini};
use anyhow::{Context, Result};
use gpui::App;
use std::{
    mem::size_of,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    },
    UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
};

const SECTION: &str = "GameMode_v1";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub on_start: String,
    pub on_stop: String,
    pub full_screen: bool,
    pub process_list_mode: bool,
    pub process_list: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Disabled,
    Enabled,
    LayoutEnabled,
}

#[derive(Default)]
struct Runtime {
    state: State,
    backup: Option<host::ActiveLayout>,
}

static RUNTIME: OnceLock<Mutex<Runtime>> = OnceLock::new();

fn runtime() -> &'static Mutex<Runtime> {
    RUNTIME.get_or_init(|| Mutex::new(Runtime::default()))
}

fn game_hash(value: &str) -> u64 {
    let mut hash = 14695981039346656037u64;
    for unit in value.encode_utf16() {
        for byte in unit.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(1099511628211);
        }
    }
    hash.wrapping_add(17 * 31)
}

impl Settings {
    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(ini) = Ini::parse(bytes) else {
            return Self::default();
        };
        let Some((_, section)) = ini
            .sections
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(SECTION))
        else {
            return Self::default();
        };
        let suffix = section.keys().find_map(|key| {
            if key.len() <= 4
                || !key
                    .get(..4)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("star"))
                || !key[4..].chars().all(|value| value.is_ascii_digit())
            {
                return None;
            }
            let suffix = &key[4..];
            ["star", "stop", "full", "mode", "list"]
                .iter()
                .all(|name| section.contains_key(&format!("{name}{suffix}")))
                .then(|| suffix.to_owned())
        });
        let Some(suffix) = suffix else {
            return Self::default();
        };
        let value = |key: &str| {
            section
                .get(&format!("{key}{suffix}"))
                .cloned()
                .unwrap_or_default()
        };
        let star = value("star");
        let stop = value("stop");
        let full = value("full");
        let mode = value("mode");
        let list = value("list");
        let star = if star == suffix { String::new() } else { star };
        let stop = if stop == suffix { String::new() } else { stop };
        let list = if list == suffix { String::new() } else { list };
        let combined = format!("{star}{stop}{full}{mode}{list}");
        if game_hash(&combined).to_string() != suffix {
            return Self::default();
        }
        Self {
            on_start: star,
            on_stop: stop,
            full_screen: full == "1",
            process_list_mode: mode == "1",
            process_list: list,
        }
    }

    pub fn load() -> Self {
        let Some(path) = config::data_file() else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        Self::parse(&bytes)
    }

    pub fn save(&self) -> Result<()> {
        let star = self.on_start.clone();
        let stop = self.on_stop.clone();
        let full = u8::from(self.full_screen).to_string();
        let mode = u8::from(self.process_list_mode).to_string();
        let list = self.process_list.clone();
        let hash = game_hash(&format!("{star}{stop}{full}{mode}{list}")).to_string();
        let entry = |value: String| {
            if value.is_empty() {
                hash.clone()
            } else {
                value
            }
        };
        let entries = vec![
            (format!("star{hash}"), entry(star)),
            (format!("stop{hash}"), entry(stop)),
            (format!("full{hash}"), full),
            (format!("mode{hash}"), mode),
            (format!("list{hash}"), entry(list)),
        ];
        let path = config::data_file().context("LOCALAPPDATA missing")?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::persist::replace_section(&path, SECTION, &entries)
    }

    pub fn process_names(&self) -> Vec<String> {
        self.process_list
            .split('|')
            .map(str::trim)
            .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("rainmeter.exe"))
            .map(str::to_lowercase)
            .collect()
    }

    pub fn validate(&mut self) -> bool {
        let layouts = crate::layout::list();
        let mut changed = false;
        for value in [&mut self.on_start, &mut self.on_stop] {
            if !value.is_empty()
                && !layouts
                    .iter()
                    .any(|layout| layout.eq_ignore_ascii_case(value))
            {
                value.clear();
                changed = true;
            }
        }
        changed
    }
}

pub fn install(cx: &App) {
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            cx.update(tick);
        }
    })
    .detach();
}

pub fn tick(cx: &mut App) {
    let settings = Settings::load();
    let state = runtime()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .state;
    if !settings.full_screen && !settings.process_list_mode {
        if state != State::Disabled {
            exit(&settings, cx);
        }
        return;
    }
    let active = (settings.full_screen && full_screen())
        || (settings.process_list_mode && process_running(&settings.process_names()));
    if active && state == State::Disabled {
        enter(&settings, cx);
    } else if !active && state != State::Disabled {
        exit(&settings, cx);
    }
}

pub fn update(mut settings: Settings, cx: &mut App) -> Result<()> {
    let old_stop = Settings::load().on_stop;
    settings.validate();
    settings.save()?;
    let active = runtime()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .state
        != State::Disabled;
    if active && !old_stop.eq_ignore_ascii_case(&settings.on_stop) {
        settings.full_screen = false;
        settings.process_list_mode = false;
        settings.save()?;
        exit(&settings, cx);
        return Ok(());
    }
    tick(cx);
    Ok(())
}

pub fn force_exit(cx: &mut App) {
    let mut state = runtime().lock().unwrap_or_else(|error| error.into_inner());
    if state.state != State::Disabled {
        state.state = State::Disabled;
        state.backup = None;
        drop(state);
        close_overlays(cx);
    }
}

pub fn blocks_quit() -> bool {
    runtime()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .state
        != State::Disabled
}

pub fn blocks_layout_load() -> bool {
    runtime()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .state
        == State::Enabled
}

fn enter(settings: &Settings, cx: &mut App) {
    let backup = host::active_layout(cx);
    {
        let mut runtime = runtime().lock().unwrap_or_else(|error| error.into_inner());
        runtime.backup = Some(backup_clone(&backup));
        runtime.state = if settings.on_start.is_empty() {
            State::Enabled
        } else {
            State::LayoutEnabled
        };
    }
    cx.defer(close_overlays);
    if settings.on_start.is_empty() {
        host::unload_all(cx);
    } else {
        if let Err(error) = host::load_layout(
            &settings.on_start,
            backup.flags,
            backup.library.as_deref(),
            cx,
        ) {
            eprintln!("GameMode on start: {error:#}");
        }
    }
}

fn backup_clone(backup: &host::ActiveLayout) -> host::ActiveLayout {
    host::ActiveLayout {
        library: backup.library.clone(),
        flags: backup.flags,
        skins: backup.skins.clone(),
    }
}

fn exit(settings: &Settings, cx: &mut App) {
    let backup = {
        let mut runtime = runtime().lock().unwrap_or_else(|error| error.into_inner());
        runtime.backup.take()
    };
    cx.defer(close_overlays);
    if !settings.on_stop.is_empty() {
        let flags = backup.as_ref().and_then(|backup| backup.flags);
        let library = backup.as_ref().and_then(|backup| backup.library.clone());
        if let Err(error) = host::load_layout(&settings.on_stop, flags, library.as_deref(), cx) {
            eprintln!("GameMode on stop: {error:#}");
        }
    } else if let Some(backup) = backup {
        if let Err(error) = host::restore_layout(&backup, backup.flags.unwrap_or_default(), cx) {
            eprintln!("GameMode restore: {error:#}");
        }
    } else {
        host::unload_all(cx);
    }
    runtime()
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .state = State::Disabled;
    host::quit_if_idle(cx);
}

fn close_overlays(cx: &mut App) {
    crate::manager::close_all(cx);
    crate::debug::close_all(cx);
}

fn full_screen() -> bool {
    // SAFETY: SHQueryUserNotificationState takes no pointers and returns a shell status value.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn process_running(names: &[String]) -> bool {
    if names.is_empty() {
        return false;
    }
    // SAFETY: TH32CS_SNAPPROCESS ignores the process id and returns a snapshot handle.
    let Ok(snapshot) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return false;
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: snapshot is live and entry is a valid writable PROCESSENTRY32W with dwSize set.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    let mut found = false;
    while more {
        let len = entry
            .szExeFile
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
        if names.iter().any(|candidate| candidate == &name) {
            found = true;
            break;
        }
        // SAFETY: snapshot remains live and entry is a valid PROCESSENTRY32W buffer.
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: snapshot was returned by CreateToolhelp32Snapshot and is closed exactly once.
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_uses_rainmeter_hash_and_empty_placeholders() {
        assert_eq!(game_hash("Quiet11Game.exe|Other.exe"), 353736518631761702);
        let settings = Settings {
            on_start: "Quiet".into(),
            on_stop: String::new(),
            full_screen: true,
            process_list_mode: true,
            process_list: "Game.exe|Other.exe".into(),
        };
        let full = "1";
        let mode = "1";
        let hash = game_hash(&format!(
            "{}{}{}{}{}",
            settings.on_start, "", full, mode, settings.process_list
        ))
        .to_string();
        let ini = format!(
            "[GameMode_v1]\r\nstar{hash}=Quiet\r\nstop{hash}={hash}\r\nfull{hash}=1\r\nmode{hash}=1\r\nlist{hash}=Game.exe|Other.exe\r\n"
        );
        assert_eq!(Settings::parse(ini.as_bytes()), settings);
        assert_eq!(
            settings.process_names(),
            vec!["game.exe".to_owned(), "other.exe".to_owned()]
        );
    }

    #[test]
    fn invalid_hash_and_rainmeter_self_reference_are_rejected() {
        let ini = b"[GameMode_v1]\r\nstar1=Quiet\r\nstop1=1\r\nfull1=1\r\nmode1=0\r\nlist1=1\r\n";
        assert_eq!(Settings::parse(ini), Settings::default());
        let settings = Settings {
            process_list: "Rainmeter.exe|Game.exe".into(),
            ..Default::default()
        };
        assert_eq!(settings.process_names(), vec!["game.exe".to_owned()]);
    }

    #[test]
    fn parses_empty_start_and_stop_placeholders_with_process_mode() {
        let ini = b"[GameMode_v1]\r\nstar14090076106317812772=14090076106317812772\r\nstop14090076106317812772=14090076106317812772\r\nfull14090076106317812772=0\r\nmode14090076106317812772=1\r\nlist14090076106317812772=stellarmeter-gamemode-qa.exe\r\n";
        let settings = Settings::parse(ini);
        assert_eq!(settings.on_start, "");
        assert_eq!(settings.on_stop, "");
        assert!(!settings.full_screen);
        assert!(settings.process_list_mode);
        assert_eq!(settings.process_list, "stellarmeter-gamemode-qa.exe");
    }

    #[test]
    fn process_snapshot_detects_the_current_executable() {
        let name = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_lowercase();
        assert!(process_running(&[name]));
        assert!(!process_running(&[
            "definitely-not-running-stellarmeter.exe".into()
        ]));
    }

    #[test]
    fn process_snapshot_detects_a_running_child() {
        let mut child = std::process::Command::new(r"C:\Windows\System32\ping.exe")
            .args(["-n", "10", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(250));
        let found = process_running(&["ping.exe".into()]);
        let _ = child.kill();
        let _ = child.wait();
        assert!(found);
    }
}
