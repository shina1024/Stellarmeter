use anyhow::{Context, Result, bail, ensure};
use std::{
    ffi::{OsStr, OsString, c_void},
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::Path,
};
use windows::Win32::{
    Foundation::{CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE, WAIT_OBJECT_0},
    Storage::FileSystem::SYNCHRONIZE,
    System::Threading::{
        CreateProcessW, DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT,
        GetCurrentProcess, InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, STARTUPINFOEXW,
        UpdateProcThreadAttribute, WaitForSingleObject,
    },
};
use windows::core::{PCWSTR, PWSTR};

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle is owned by this guard and closed exactly once.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct AttributeList(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: the attribute list was initialized successfully and is deleted exactly once.
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

pub fn wait_if_requested(args: &mut Vec<OsString>) -> Result<()> {
    let Some(handle) = take_restart_request(args)? else {
        return Ok(());
    };
    // SAFETY: the inherited handle remains valid for this synchronous wait.
    let result = unsafe { WaitForSingleObject(handle, 10000) };
    // SAFETY: the inherited handle is owned by this process and closed exactly once.
    let _ = unsafe { CloseHandle(handle) };
    if result != WAIT_OBJECT_0 {
        bail!("previous Stellarmeter process did not exit");
    }
    Ok(())
}

pub fn spawn() -> Result<()> {
    let exe = std::env::current_exe()?;
    // SAFETY: GetCurrentProcess returns a valid pseudo handle for this process.
    let current = unsafe { GetCurrentProcess() };
    let mut process = HANDLE::default();
    // SAFETY: the duplicated handle is writable and remains owned by `process_guard`.
    unsafe {
        DuplicateHandle(
            current,
            current,
            current,
            &mut process,
            SYNCHRONIZE.0,
            true,
            DUPLICATE_SAME_ACCESS,
        )?;
    }
    let process_guard = OwnedHandle(process);

    let mut size = 0usize;
    // SAFETY: the sizing call only writes the required byte count into `size`.
    let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) };
    ensure!(size > 0, "failed to size process attribute list");
    let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
    // SAFETY: `storage` is pointer-aligned and at least `size` bytes long.
    unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size)? };
    let list_guard = AttributeList(list);
    // SAFETY: `process` is a valid inheritable handle and stays live during process creation.
    unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
            Some(&process as *const HANDLE as *const c_void),
            size_of::<HANDLE>(),
            None,
            None,
        )?;
    }

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = list;
    let exe_wide = wide(exe.as_os_str());
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let mut command_line = build_command_line(&exe, process, &args);
    let current_dir = std::env::current_dir()
        .ok()
        .map(|directory| wide(directory.as_os_str()));
    let current_dir = current_dir
        .as_ref()
        .map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr()));
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: all wide strings and attribute storage remain live for the synchronous call.
    unsafe {
        CreateProcessW(
            PCWSTR(exe_wide.as_ptr()),
            Some(PWSTR(command_line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT,
            None,
            current_dir,
            &startup.StartupInfo,
            &mut info,
        )?;
    }
    let _thread = OwnedHandle(info.hThread);
    let _process = OwnedHandle(info.hProcess);
    drop(list_guard);
    drop(process_guard);
    Ok(())
}

fn take_restart_request(args: &mut Vec<OsString>) -> Result<Option<HANDLE>> {
    let Some(first) = args.first() else {
        return Ok(None);
    };
    if !first
        .to_str()
        .is_some_and(|value| value.eq_ignore_ascii_case("/restart"))
    {
        return Ok(None);
    }
    let value = args
        .get(1)
        .context("missing restart process handle")?
        .to_str()
        .context("invalid restart process handle")?;
    let handle = value
        .parse::<usize>()
        .context("invalid restart process handle")?;
    args.drain(..2);
    Ok(Some(HANDLE(handle as *mut c_void)))
}

fn build_command_line(exe: &Path, process: HANDLE, args: &[OsString]) -> Vec<u16> {
    let mut command = Vec::new();
    append_arg(&mut command, exe.as_os_str());
    append_arg(&mut command, OsStr::new("/Restart"));
    append_arg(&mut command, OsStr::new(&(process.0 as usize).to_string()));
    for arg in args {
        append_arg(&mut command, arg);
    }
    command.pop();
    command.push(0);
    command
}

fn append_arg(command: &mut Vec<u16>, arg: &OsStr) {
    let units = arg.encode_wide().collect::<Vec<_>>();
    if !units.is_empty() && !units.iter().any(|unit| matches!(*unit, 0x20 | 0x09 | 0x22)) {
        command.extend(units);
        command.push(0x20);
        return;
    }
    let mut backslashes = 0usize;
    command.push(0x22);
    for unit in units {
        match unit {
            0x5c => backslashes += 1,
            0x22 => {
                push_units(command, 0x5c, backslashes * 2 + 1);
                command.push(0x22);
                backslashes = 0;
            }
            _ => {
                push_units(command, 0x5c, backslashes);
                command.push(unit);
                backslashes = 0;
            }
        }
    }
    push_units(command, 0x5c, backslashes * 2);
    command.push(0x22);
    command.push(0x20);
}

fn push_units(output: &mut Vec<u16>, unit: u16, count: usize) {
    for _ in 0..count {
        output.push(unit);
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_arguments_are_consumed_before_cli_parsing() -> Result<()> {
        let mut args = vec![
            OsString::from("/Restart"),
            OsString::from("42"),
            OsString::from("--manage"),
        ];
        let handle = take_restart_request(&mut args)?.context("missing handle")?;
        assert_eq!(handle.0 as usize, 42);
        assert_eq!(args, vec![OsString::from("--manage")]);
        Ok(())
    }

    #[test]
    fn command_line_quotes_arguments() {
        let args = vec![
            OsString::from("a b"),
            OsString::from("x\"y"),
            OsString::from("tail\\"),
        ];
        let line = build_command_line(
            Path::new(r"C:\Program Files\Stellarmeter.exe"),
            HANDLE(42 as *mut c_void),
            &args,
        );
        let text = String::from_utf16_lossy(&line[..line.len() - 1]);
        assert_eq!(
            text,
            r#""C:\Program Files\Stellarmeter.exe" /Restart 42 "a b" "x\"y" tail\"#
        );
    }
}
