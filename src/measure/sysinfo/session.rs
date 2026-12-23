use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, SECURITY_MAX_SID_SIZE,
            TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::FileTimeToLocalFileTime,
        System::{
            Power::{CallNtPowerInformation, LastSleepTime, LastWakeTime},
            Registry::{HKEY, RegQueryInfoKeyW},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::PWSTR,
};

pub(super) fn sid() -> Result<String> {
    #[repr(C)]
    #[derive(Default)]
    struct User {
        token: TOKEN_USER,
        sid: [u32; (SECURITY_MAX_SID_SIZE as usize).div_ceil(4)],
    }
    let mut token = HANDLE::default();
    let mut user = User::default();
    let mut used = 0;
    let mut string = PWSTR::null();
    // SAFETY: The aligned TOKEN_USER buffer includes space for the SID and stays live through conversion.
    // Release the query handle before propagating errors, and copy the allocated string before LocalFree.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let result = GetTokenInformation(
            token,
            TokenUser,
            Some(std::ptr::from_mut(&mut user).cast()),
            size_of::<User>() as u32,
            &mut used,
        );
        CloseHandle(token)?;
        result?;
        ConvertSidToStringSidW(user.token.User.Sid, &mut string)?;
        let value = String::from_utf16_lossy(string.as_wide());
        let _released = LocalFree(Some(HLOCAL(string.0.cast())));
        Ok(value)
    }
}

pub(super) fn logon() -> Result<u64> {
    let key = windows_registry::CURRENT_USER.open("Volatile Environment")?;
    let mut last = FILETIME::default();
    let mut local = FILETIME::default();
    // SAFETY: The key owns the borrowed handle and both FILETIME outputs are distinct and writable.
    unsafe {
        RegQueryInfoKeyW(
            HKEY(key.as_raw()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut last),
        )
        .ok()?;
        FileTimeToLocalFileTime(&last, &mut local)?;
    }
    Ok((u64::from(local.dwHighDateTime) << 32) | u64::from(local.dwLowDateTime))
}

pub(super) fn seconds(ticks: u64) -> f64 {
    ticks as f64 / 10_000_000.
}

pub(super) fn power_time(logon: u64, wake: bool) -> f64 {
    let mut ticks = 0u64;
    let event = if wake { LastWakeTime } else { LastSleepTime };
    // SAFETY: Both information levels write one 64-bit timestamp and take no input buffer.
    let status = unsafe {
        CallNtPowerInformation(
            event,
            None,
            0,
            Some(std::ptr::from_mut(&mut ticks).cast()),
            size_of::<u64>() as u32,
        )
    };
    if status.is_ok() {
        seconds(logon.saturating_add(ticks))
    } else {
        0.
    }
}
