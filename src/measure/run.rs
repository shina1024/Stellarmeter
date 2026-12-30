use crate::ini::Options;
use anyhow::Result;
use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, HANDLE_FLAG_INHERIT,
            HANDLE_FLAGS, HWND, LPARAM, SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
        },
        Globalization::{
            CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar, WideCharToMultiByte,
        },
        Security::SECURITY_ATTRIBUTES,
        Storage::FileSystem::{ReadFile, WriteFile},
        System::{
            JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject},
            Pipes::{CreatePipe, PeekNamedPipe},
            Threading::{
                CREATE_NEW_PROCESS_GROUP, CREATE_SUSPENDED, CreateProcessW, GetCurrentProcess,
                PROCESS_INFORMATION, ResumeThread, STARTF_USESHOWWINDOW, STARTF_USESTDHANDLES,
                STARTUPINFOW, TerminateProcess, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::{
            EnumWindows, GetWindowThreadProcessId, PostMessageW, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE,
            SW_SHOW, WM_CLOSE,
        },
    },
    core::{BOOL, PCSTR, PCWSTR, PWSTR},
};

const OUTPUT_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowState {
    Hide,
    Show,
    Minimize,
    Maximize,
}

impl WindowState {
    fn show_window(self) -> i32 {
        match self {
            Self::Hide => SW_HIDE.0,
            Self::Show => SW_SHOW.0,
            Self::Minimize => SW_MINIMIZE.0,
            Self::Maximize => SW_MAXIMIZE.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputType {
    Utf16,
    Utf8,
    Ansi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    None = 0,
    Close = 1,
    Kill = 2,
}

struct RunControl {
    request: AtomicU8,
    started: AtomicBool,
}

impl RunControl {
    fn new() -> Self {
        Self {
            request: AtomicU8::new(0),
            started: AtomicBool::new(false),
        }
    }

    fn stop(&self, stop: Stop) {
        let value = stop as u8;
        let mut current = self.request.load(Ordering::Acquire);
        while current < value {
            match self.request.compare_exchange_weak(
                current,
                value,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(actual) => current = actual,
            }
        }
    }

    fn take(&self) -> Stop {
        match self.request.swap(0, Ordering::AcqRel) {
            1 => Stop::Close,
            2 => Stop::Kill,
            _ => Stop::None,
        }
    }

    #[cfg(test)]
    fn started(&self) -> bool {
        self.started.load(Ordering::Acquire)
    }
}

pub struct RunJob {
    name: String,
    program: String,
    parameter: String,
    finish_action: String,
    output_file: Option<PathBuf>,
    folder: Option<PathBuf>,
    timeout: i32,
    state: WindowState,
    output_type: OutputType,
    control: Arc<RunControl>,
}

pub struct RunResult {
    pub value: f64,
    pub output: String,
    pub finish: bool,
}

impl RunJob {
    fn command(&self) -> String {
        format!("{} {}", self.program, self.parameter)
    }

    pub fn finish_action(&self) -> &str {
        &self.finish_action
    }

    pub fn close(&self) {
        self.control.stop(Stop::Close);
    }

    pub fn kill(&self) {
        self.control.stop(Stop::Kill);
    }

    #[cfg(test)]
    pub(crate) fn started(&self) -> bool {
        self.control.started()
    }

    pub fn run(&self) -> RunResult {
        if self.control.take() != Stop::None {
            return RunResult {
                value: 102.,
                output: String::new(),
                finish: false,
            };
        }
        let command = self.command();
        let mut spawned = match self.spawn(&command) {
            Ok(spawned) => spawned,
            Err(SpawnError::Pipe(error)) => {
                let message = "Error 106: Cannot create pipe";
                crate::debug::push_log("Error", self.name.clone(), message.to_owned());
                eprintln!("[{}] {message}: {error:#}", self.name);
                return RunResult {
                    value: 106.,
                    output: String::new(),
                    finish: true,
                };
            }
            Err(SpawnError::Process(error)) => {
                let message = format!("Error 103: Cannot start program: {}", self.program);
                crate::debug::push_log("Error", self.name.clone(), message.clone());
                eprintln!("[{}] {message}: {error:#}", self.name);
                return RunResult {
                    value: 103.,
                    output: String::new(),
                    finish: true,
                };
            }
        };
        self.control.started.store(true, Ordering::Release);

        if let Some(input) = spawned.input.take() {
            let mut bytes: Vec<u8> = command
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .take(4096)
                .collect();
            if !bytes.len().is_multiple_of(2) {
                bytes.pop();
            }
            // SAFETY: input is an open pipe handle and bytes is a valid buffer.
            let _ = unsafe { WriteFile(input.raw(), Some(&bytes), None, None) };
        }

        let mut bytes = Vec::new();
        let mut limited = false;
        let mut value = 1.;
        let start = Instant::now();
        let timeout = (self.timeout >= 0).then(|| Duration::from_millis(self.timeout as u64));
        loop {
            let _ = drain_output(&spawned.output, &mut bytes, &mut limited);
            let request = self.control.take();
            if request != Stop::None {
                let force = request == Stop::Kill;
                if let Err(error) =
                    terminate(&spawned.process, spawned.job.as_ref(), spawned.pid, force)
                {
                    let message = format!("Error 105: Cannot terminate process: {}", self.program);
                    crate::debug::push_log("Error", self.name.clone(), message.clone());
                    eprintln!("[{}] {message}: {error:#}", self.name);
                    value = 105.;
                    if force {
                        break;
                    }
                }
                if force {
                    break;
                }
            }
            if timeout.is_some_and(|limit| start.elapsed() > limit) {
                let force = self.state == WindowState::Hide;
                if let Err(error) =
                    terminate(&spawned.process, spawned.job.as_ref(), spawned.pid, force)
                {
                    let message = format!("Error 105: Cannot terminate process: {}", self.program);
                    crate::debug::push_log("Error", self.name.clone(), message.clone());
                    eprintln!("[{}] {message}: {error:#}", self.name);
                    value = 105.;
                }
                break;
            }
            // SAFETY: process is a valid process handle owned by this task.
            let wait = unsafe { WaitForSingleObject(spawned.process.raw(), 1) };
            if wait == WAIT_OBJECT_0 {
                break;
            }
            if wait != WAIT_TIMEOUT {
                break;
            }
        }
        let _ = drain_output(&spawned.output, &mut bytes, &mut limited);
        drop(spawned);

        let mut output = decode_output(&bytes, self.output_type);
        output.retain(|c| c != '\r');
        if let Some(path) = &self.output_file
            && let Err(error) = write_output(path, &output, self.output_type)
        {
            let message = format!("Error 104: Cannot save file: {}", path.display());
            crate::debug::push_log("Error", self.name.clone(), message.clone());
            eprintln!("[{}] {message}: {error:#}", self.name);
            value = 104.;
        }
        RunResult {
            value,
            output,
            finish: true,
        }
    }

    fn spawn(&self, command: &str) -> std::result::Result<Spawned, SpawnError> {
        let security = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: BOOL(1),
        };
        let mut output_read = HANDLE::default();
        let mut output_write = HANDLE::default();
        // SAFETY: both handles are writable outputs and security is initialized.
        unsafe {
            CreatePipe(
                &mut output_read,
                &mut output_write,
                Some(std::ptr::from_ref(&security)),
                4096,
            )
        }
        .map_err(|error| SpawnError::Pipe(error.into()))?;
        let output_read = Handle(output_read);
        let output_write = Handle(output_write);
        // SAFETY: output_read is a valid handle created by CreatePipe.
        unsafe { SetHandleInformation(output_read.raw(), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) }
            .map_err(|error| SpawnError::Pipe(error.into()))?;

        let mut error_write = HANDLE::default();
        // SAFETY: output_write is valid and error_write is a writable output handle.
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                output_write.raw(),
                GetCurrentProcess(),
                &mut error_write,
                0,
                true,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(|error| SpawnError::Pipe(error.into()))?;
        let error_write = Handle(error_write);

        let mut input_read = HANDLE::default();
        let mut input_write = HANDLE::default();
        // SAFETY: both handles are writable outputs and security is initialized.
        unsafe {
            CreatePipe(
                &mut input_read,
                &mut input_write,
                Some(std::ptr::from_ref(&security)),
                4096,
            )
        }
        .map_err(|error| SpawnError::Pipe(error.into()))?;
        let input_read = Handle(input_read);
        let input_write = Handle(input_write);
        // SAFETY: input_write is a valid handle created by CreatePipe.
        unsafe { SetHandleInformation(input_write.raw(), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) }
            .map_err(|error| SpawnError::Pipe(error.into()))?;

        let mut command_wide: Vec<u16> = command.encode_utf16().chain([0]).collect();
        let cwd_wide: Option<Vec<u16>> = self
            .folder
            .as_ref()
            .map(|path| path.as_os_str().encode_wide().chain([0]).collect());
        let cwd = cwd_wide
            .as_ref()
            .map_or(PCWSTR::null(), |path| PCWSTR(path.as_ptr()));
        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
            wShowWindow: self.state.show_window() as u16,
            hStdInput: input_read.raw(),
            hStdOutput: output_write.raw(),
            hStdError: error_write.raw(),
            ..Default::default()
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: command_wide is NUL-terminated and mutable for the call; handles are inheritable.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(command_wide.as_mut_ptr())),
                None,
                None,
                true,
                CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED,
                None,
                cwd,
                &startup,
                &mut info,
            )
        }
        .map_err(|error| SpawnError::Process(error.into()))?;
        let process = Handle(info.hProcess);
        let thread = Handle(info.hThread);
        drop(output_write);
        drop(error_write);
        drop(input_read);

        let job = {
            // SAFETY: CreateJobObjectW returns a new handle when successful.
            unsafe { CreateJobObjectW(None, PCWSTR::null()) }
                .ok()
                .and_then(|raw| {
                    let job = Handle(raw);
                    // SAFETY: both handles are valid and the process is suspended.
                    if unsafe { AssignProcessToJobObject(job.raw(), process.raw()) }.is_ok() {
                        Some(job)
                    } else {
                        None
                    }
                })
        };
        // SAFETY: thread is the primary thread handle of the suspended process.
        if unsafe { ResumeThread(thread.raw()) } == u32::MAX {
            // SAFETY: process is still suspended and owned by this function.
            let _ = unsafe { TerminateProcess(process.raw(), 0) };
            return Err(SpawnError::Process(anyhow::anyhow!(
                "failed to resume process"
            )));
        }
        drop(thread);
        Ok(Spawned {
            process,
            job,
            pid: info.dwProcessId,
            output: output_read,
            input: Some(input_write),
        })
    }
}

enum SpawnError {
    Pipe(anyhow::Error),
    Process(anyhow::Error),
}

struct Spawned {
    process: Handle,
    job: Option<Handle>,
    pid: u32,
    output: Handle,
    input: Option<Handle>,
}

struct Handle(HANDLE);

impl Handle {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: this wrapper uniquely owns the handle and closes it once.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

pub(super) struct RunCommand {
    program: String,
    parameter: String,
    finish_action: String,
    output_file: String,
    start_in_folder: Option<String>,
    timeout: i32,
    state: WindowState,
    output_type: OutputType,
    pub(super) value: f64,
    pub(super) result: String,
    job: Option<Arc<RunJob>>,
}

impl RunCommand {
    pub(super) fn parse(opts: &Options, source: &str) -> Result<Self> {
        let program = match opts.get("program") {
            Some(value) if value.is_empty() => "cmd.exe /U /C".to_owned(),
            Some(value) => value.clone(),
            None => default_program(),
        };
        let parameter = opts.get("parameter").cloned().unwrap_or_default();
        let finish_action = opts.get("finishaction").cloned().unwrap_or_default();
        let output_file = opts.get("outputfile").cloned().unwrap_or_default();
        let start_in_folder = opts.get("startinfolder").cloned();
        let timeout = opts
            .get("timeout")
            .map_or(-1, |value| crate::measure::string::read_int(value, -1));
        let state_raw = opts.get("state").map(String::as_str).unwrap_or("");
        let state = match state_raw.to_ascii_lowercase().as_str() {
            "" | "hide" => WindowState::Hide,
            "show" => WindowState::Show,
            "minimize" => WindowState::Minimize,
            "maximize" => WindowState::Maximize,
            _ => {
                crate::measure::invalid_enum(source, "State", state_raw);
                WindowState::Hide
            }
        };
        let output_raw = opts.get("outputtype").map(String::as_str).unwrap_or("");
        let output_type = match output_raw.to_ascii_lowercase().as_str() {
            "" | "utf16" | "utf-16" => OutputType::Utf16,
            "utf8" | "utf-8" => OutputType::Utf8,
            "ansi" => OutputType::Ansi,
            _ => {
                crate::measure::invalid_enum(source, "OutputType", output_raw);
                OutputType::Utf16
            }
        };
        Ok(Self {
            program,
            parameter,
            finish_action,
            output_file,
            start_in_folder,
            timeout,
            state,
            output_type,
            value: -1.,
            result: String::new(),
            job: None,
        })
    }

    pub(super) fn inherit(&mut self, previous: &mut Self) {
        self.value = previous.value;
        self.result = std::mem::take(&mut previous.result);
        self.job = previous.job.take();
    }

    pub(super) fn program(&self) -> &str {
        &self.program
    }

    pub(super) fn job(&self) -> Option<Arc<RunJob>> {
        self.job.clone()
    }

    pub(super) fn owns(&self, job: &Arc<RunJob>) -> bool {
        self.job
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, job))
    }

    pub(super) fn start(&mut self, root: &Path, name: &str) -> Arc<RunJob> {
        let output_file =
            (!self.output_file.is_empty()).then(|| resolve_path(&self.output_file, root));
        let folder = match &self.start_in_folder {
            None => Some(root.to_owned()),
            Some(path) if path.is_empty() => None,
            Some(path) => Some(resolve_path(path, root)),
        };
        let job = Arc::new(RunJob {
            name: name.to_owned(),
            program: self.program.clone(),
            parameter: self.parameter.clone(),
            finish_action: self.finish_action.clone(),
            output_file,
            folder,
            timeout: self.timeout,
            state: self.state,
            output_type: self.output_type,
            control: Arc::new(RunControl::new()),
        });
        self.job = Some(job.clone());
        job
    }

    pub(super) fn receive(&mut self, job: &Arc<RunJob>, result: RunResult) -> Option<bool> {
        if !self.owns(job) {
            return None;
        }
        self.job = None;
        self.value = result.value;
        self.result = result.output;
        Some(result.finish)
    }

    pub(super) fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            if self.state == WindowState::Hide {
                job.kill();
            } else {
                job.close();
            }
        }
    }
}

impl Drop for RunCommand {
    fn drop(&mut self) {
        self.stop();
    }
}

fn default_program() -> String {
    match std::env::var("COMSPEC") {
        Ok(path) if !path.is_empty() => format!("\"{path}\" /U /C"),
        _ => "\"%COMSPEC%\" /U /C".to_owned(),
    }
}

fn resolve_path(raw: &str, root: &Path) -> PathBuf {
    let path = Path::new(raw);
    if path.is_absolute() {
        path.to_owned()
    } else {
        root.join(path)
    }
}

fn drain_output(pipe: &Handle, output: &mut Vec<u8>, limited: &mut bool) -> bool {
    loop {
        let mut available = 0u32;
        // SAFETY: pipe is an open read handle and available is writable.
        if unsafe {
            PeekNamedPipe(
                pipe.raw(),
                None,
                0,
                None,
                Some(std::ptr::from_mut(&mut available)),
                None,
            )
        }
        .is_err()
        {
            return false;
        }
        if available == 0 {
            return true;
        }
        let mut chunk = [0u8; 4096];
        let len = (available as usize).min(chunk.len());
        let mut read = 0u32;
        // SAFETY: pipe is open and chunk/read are valid for the duration of the call.
        if unsafe {
            ReadFile(
                pipe.raw(),
                Some(&mut chunk[..len]),
                Some(std::ptr::from_mut(&mut read)),
                None,
            )
        }
        .is_err()
            || read == 0
        {
            return false;
        }
        let slice = &chunk[..read as usize];
        let remaining = OUTPUT_LIMIT.saturating_sub(output.len());
        if remaining > 0 {
            output.extend_from_slice(&slice[..slice.len().min(remaining)]);
        }
        if slice.len() > remaining && !*limited {
            *limited = true;
            eprintln!("RunCommand: output truncated at {OUTPUT_LIMIT} bytes");
        }
    }
}

fn decode_output(bytes: &[u8], kind: OutputType) -> String {
    match kind {
        OutputType::Utf16 => {
            let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
            let (pairs, _) = bytes.as_chunks::<2>();
            let mut units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
            while units.last() == Some(&0) {
                units.pop();
            }
            String::from_utf16_lossy(&units)
        }
        OutputType::Utf8 => {
            let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
            String::from_utf8_lossy(bytes).into_owned()
        }
        OutputType::Ansi => ansi_to_string(bytes),
    }
}

pub(super) fn ansi_to_string(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // SAFETY: bytes is valid for the duration of the call.
    let len = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if len <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; len as usize];
    // SAFETY: wide has capacity len and bytes remains valid.
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        )
    };
    if written <= 0 {
        return String::new();
    }
    wide.truncate(written as usize);
    String::from_utf16_lossy(&wide)
}

fn write_output(path: &Path, output: &str, kind: OutputType) -> Result<()> {
    let normalized = output.replace('\r', "").replace('\n', "\r\n");
    let bytes = match kind {
        OutputType::Utf16 => {
            let mut bytes = vec![0xff, 0xfe];
            for unit in normalized.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
            bytes
        }
        OutputType::Utf8 => {
            let mut bytes = vec![0xef, 0xbb, 0xbf];
            bytes.extend_from_slice(normalized.as_bytes());
            bytes
        }
        OutputType::Ansi => string_to_ansi(&normalized),
    };
    fs::write(path, bytes)?;
    Ok(())
}

pub(super) fn string_to_ansi(text: &str) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let wide: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: wide is valid for the duration of the call.
    let len = unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, None, PCSTR::null(), None) };
    if len <= 0 {
        return Vec::new();
    }
    let mut bytes = vec![0u8; len as usize];
    // SAFETY: bytes has capacity len and wide remains valid.
    let written =
        unsafe { WideCharToMultiByte(CP_ACP, 0, &wide, Some(&mut bytes), PCSTR::null(), None) };
    if written <= 0 {
        return Vec::new();
    }
    bytes.truncate(written as usize);
    bytes
}

fn terminate(process: &Handle, job: Option<&Handle>, pid: u32, force: bool) -> Result<()> {
    if force {
        if let Some(job) = job {
            // SAFETY: job is a valid job handle owned by this task.
            unsafe { TerminateJobObject(job.raw(), 0) }?;
            return Ok(());
        }
        // SAFETY: process is a valid process handle owned by this task.
        unsafe { TerminateProcess(process.raw(), 0) }?;
        return Ok(());
    }
    // SAFETY: EnumWindows invokes the callback synchronously and lparam is a plain pid.
    Ok(unsafe { EnumWindows(Some(close_window), LPARAM(pid as isize)) }?)
}

unsafe extern "system" fn close_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let pid = lparam.0 as u32;
    let mut owner = 0u32;
    // SAFETY: hwnd is supplied by EnumWindows and owner is writable.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(std::ptr::from_mut(&mut owner)));
    }
    if owner == pid {
        // SAFETY: hwnd is a live window and the message arguments are plain values.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_aliases_and_rainmeter_fallbacks() -> Result<()> {
        let run = RunCommand::parse(
            &Options::from([("measure".into(), "RunCommand".into())]),
            "RunCommand",
        )?;
        assert!(run.program.contains("cmd") || run.program.contains("COMSPEC"));
        assert_eq!(run.timeout, -1);
        assert_eq!(run.state, WindowState::Hide);
        assert_eq!(run.output_type, OutputType::Utf16);

        let run = RunCommand::parse(
            &Options::from([
                ("program".into(), String::new()),
                ("timeout".into(), "500".into()),
                ("state".into(), "MINIMIZE".into()),
                ("outputtype".into(), "UTF-8".into()),
            ]),
            "RunCommand",
        )?;
        assert_eq!(run.program, "cmd.exe /U /C");
        assert_eq!(run.timeout, 500);
        assert_eq!(run.state, WindowState::Minimize);
        assert_eq!(run.output_type, OutputType::Utf8);

        let fallback = RunCommand::parse(
            &Options::from([
                ("state".into(), "invalid".into()),
                ("outputtype".into(), "invalid".into()),
                ("timeout".into(), "soon".into()),
            ]),
            "runcommand-fallback-test",
        )?;
        assert_eq!(fallback.state, WindowState::Hide);
        assert_eq!(fallback.output_type, OutputType::Utf16);
        assert_eq!(fallback.timeout, 0);
        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "runcommand-fallback-test" && message == "State=invalid is not valid"
        }));
        assert!(entries.iter().any(|(source, message)| {
            source == "runcommand-fallback-test" && message == "OutputType=invalid is not valid"
        }));
        let overflow = RunCommand::parse(
            &Options::from([("timeout".into(), "2147483648".into())]),
            "RunCommand",
        )?;
        assert_eq!(overflow.timeout, -1);
        Ok(())
    }

    #[test]
    fn decodes_output_types_and_writes_rainmeter_compatible_files() -> Result<()> {
        assert_eq!(
            decode_output(&[b'h', 0, b'i', 0, b'\r', 0, b'\n', 0], OutputType::Utf16),
            "hi\r\n"
        );
        assert_eq!(
            decode_output("hi\r\n".as_bytes(), OutputType::Utf8),
            "hi\r\n"
        );
        assert_eq!(decode_output(b"hi\r\n", OutputType::Ansi), "hi\r\n");

        let dir = tempfile::tempdir()?;
        let utf16 = dir.path().join("utf16.txt");
        write_output(&utf16, "a\nb", OutputType::Utf16)?;
        assert_eq!(
            fs::read(&utf16)?,
            [
                &[0xff, 0xfe][..],
                &[b'a', 0, b'\r', 0, b'\n', 0, b'b', 0][..]
            ]
            .concat()
        );
        let utf8 = dir.path().join("utf8.txt");
        write_output(&utf8, "a\nb", OutputType::Utf8)?;
        assert_eq!(
            fs::read(&utf8)?,
            [&[0xef, 0xbb, 0xbf][..], b"a\r\nb"].concat()
        );
        let ansi = dir.path().join("ansi.txt");
        write_output(&ansi, "a\nb", OutputType::Ansi)?;
        assert_eq!(fs::read(&ansi)?, b"a\r\nb");
        Ok(())
    }
}
