use crate::ini::Options;
use anyhow::Result;
use std::mem::size_of;
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM},
    System::{
        ProcessStatus::{EnumProcessModules, EnumProcesses, GetModuleBaseNameW},
        Threading::{
            GR_GDIOBJECTS, GR_USEROBJECTS, GetGuiResources, GetProcessHandleCount, OpenProcess,
            PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
        },
    },
    UI::WindowsAndMessaging::EnumChildWindows,
};
use windows::core::BOOL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Gdi,
    User,
    Handle,
    Window,
}

pub struct ResMon {
    kind: Kind,
    process_name: String,
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from OpenProcess and is closed once here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl ResMon {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let raw = opts.get("rescounttype").map(String::as_str).unwrap_or("");
        let kind = match raw.to_ascii_lowercase().as_str() {
            "" | "gdi" => Kind::Gdi,
            "user" => Kind::User,
            "handle" => Kind::Handle,
            "window" => Kind::Window,
            _ => {
                super::invalid_enum(source, "ResCountType", raw);
                Kind::Gdi
            }
        };
        Ok(Self {
            kind,
            process_name: opts
                .get("processname")
                .map_or("", String::as_str)
                .to_owned(),
        })
    }

    pub fn read(&self) -> f64 {
        if self.kind == Kind::Window {
            return f64::from(window_count());
        }
        f64::from(self.process_count())
    }

    fn process_count(&self) -> u32 {
        let mut pids = vec![0u32; 1024];
        let mut needed = 0u32;
        // SAFETY: pids is a writable buffer and needed is a valid output pointer.
        if unsafe {
            EnumProcesses(
                pids.as_mut_ptr(),
                u32::try_from(pids.len() * size_of::<u32>()).unwrap_or(u32::MAX),
                &mut needed,
            )
        }
        .is_err()
        {
            return 0;
        }
        let required = (needed as usize).div_ceil(size_of::<u32>());
        if required > pids.len() {
            pids.resize(required, 0);
            needed = 0;
            // SAFETY: the resized buffer is writable and needed is a valid output pointer.
            if unsafe {
                EnumProcesses(
                    pids.as_mut_ptr(),
                    u32::try_from(pids.len() * size_of::<u32>()).unwrap_or(u32::MAX),
                    &mut needed,
                )
            }
            .is_err()
            {
                return 0;
            }
        }
        let count = (needed as usize / size_of::<u32>()).min(pids.len());
        let access = if self.process_name.is_empty() {
            PROCESS_QUERY_INFORMATION
        } else {
            PROCESS_ACCESS_RIGHTS(PROCESS_QUERY_INFORMATION.0 | PROCESS_VM_READ.0)
        };
        let mut total = 0u32;
        for &pid in &pids[..count] {
            // SAFETY: pid comes from EnumProcesses and access only requests query rights.
            let Ok(handle) = (unsafe { OpenProcess(access, false, pid) }) else {
                continue;
            };
            let handle = ProcessHandle(handle);
            if !self.process_name.is_empty() && !self.matches_name(handle.0) {
                continue;
            }
            match self.kind {
                Kind::Gdi => {
                    // SAFETY: handle is open and GR_GDIOBJECTS is a valid resource flag.
                    let value = unsafe { GetGuiResources(handle.0, GR_GDIOBJECTS) };
                    total = total.saturating_add(value);
                }
                Kind::User => {
                    // SAFETY: handle is open and GR_USEROBJECTS is a valid resource flag.
                    let value = unsafe { GetGuiResources(handle.0, GR_USEROBJECTS) };
                    total = total.saturating_add(value);
                }
                Kind::Handle => {
                    let mut value = 0u32;
                    // SAFETY: handle is open and value is a writable output pointer.
                    if unsafe { GetProcessHandleCount(handle.0, &mut value) }.is_ok() {
                        total = total.saturating_add(value);
                    }
                }
                Kind::Window => {}
            }
        }
        total
    }

    fn matches_name(&self, handle: HANDLE) -> bool {
        let mut modules = [HMODULE::default(); 1024];
        let mut needed = 0u32;
        // SAFETY: handle is open and modules is a writable HMODULE buffer.
        if unsafe {
            EnumProcessModules(
                handle,
                modules.as_mut_ptr(),
                u32::try_from(modules.len() * size_of::<HMODULE>()).unwrap_or(u32::MAX),
                &mut needed,
            )
        }
        .is_err()
            || needed == 0
        {
            return false;
        }
        let mut buffer = [0u16; 1024];
        // SAFETY: handle is open and buffer is a writable UTF-16 output slice.
        let len = unsafe { GetModuleBaseNameW(handle, Some(modules[0]), &mut buffer) } as usize;
        len > 0 && String::from_utf16_lossy(&buffer[..len]).eq_ignore_ascii_case(&self.process_name)
    }
}

fn window_count() -> u32 {
    let mut count = 0u32;
    // SAFETY: count lives for the duration of the synchronous enumeration.
    unsafe {
        let _ = EnumChildWindows(
            None,
            Some(count_window),
            LPARAM((&mut count as *mut u32) as isize),
        );
    }
    count
}

unsafe extern "system" fn count_window(_window: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: window_count passes a pointer to a live u32 as lparam.
    unsafe {
        *(lparam.0 as *mut u32) += 1;
    }
    BOOL(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resmon_parses_types_and_defaults_to_gdi() {
        assert_eq!(
            ResMon::parse(&Options::new(), "ResMon").unwrap().kind,
            Kind::Gdi
        );
        for (value, expected) in [
            ("USER", Kind::User),
            ("handle", Kind::Handle),
            ("Window", Kind::Window),
            ("unknown", Kind::Gdi),
        ] {
            let opts = Options::from([("rescounttype".into(), value.into())]);
            assert_eq!(ResMon::parse(&opts, "ResMon").unwrap().kind, expected);
        }
    }

    #[test]
    fn invalid_res_count_type_falls_back_and_logs() {
        let res = ResMon::parse(
            &Options::from([("rescounttype".into(), "Bogus".into())]),
            "resmon-fallback-test",
        )
        .unwrap();
        assert_eq!(res.kind, Kind::Gdi);
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "resmon-fallback-test" && message == "ResCountType=Bogus is not valid"
                })
        );
    }

    #[test]
    fn resmon_counts_windows_and_current_process_handles() {
        let windows = ResMon::parse(
            &Options::from([("rescounttype".into(), "WINDOW".into())]),
            "ResMon",
        )
        .unwrap();
        assert!(windows.read() > 0.);

        let name = std::env::current_exe()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let handles = ResMon::parse(
            &Options::from([
                ("rescounttype".into(), "HANDLE".into()),
                ("processname".into(), name),
            ]),
            "ResMon",
        )
        .unwrap();
        assert!(handles.read() > 0.);
    }
}
