use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        Globalization::{GetDateFormatW, GetTimeFormatW, LOCALE_USER_DEFAULT},
        Storage::FileSystem::GetLogicalDrives,
        System::Time::{
            FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
        },
    },
    core::PCWSTR,
};

pub(super) fn drives() -> impl Iterator<Item = String> {
    // SAFETY: GetLogicalDrives takes no arguments and returns a bitmask by value.
    let mask = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(move |(i, _)| mask & (1 << i) != 0)
        .map(|(_, letter)| format!("{letter}:\\"))
}

pub(super) fn date(ticks: u64) -> Option<(f64, String)> {
    if ticks == 0 {
        return None;
    }
    let raw = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    let mut wall_time = FILETIME::default();
    let mut date = [0; 512];
    let mut time = [0; 512];
    // SAFETY: All time structures and output buffers are live for the calls;
    // null timezone and format pointers select the user's current settings.
    let (date_len, time_len) = unsafe {
        FileTimeToSystemTime(&raw, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
        SystemTimeToFileTime(&local, &mut wall_time).ok()?;
        (
            GetDateFormatW(
                LOCALE_USER_DEFAULT,
                0,
                Some(&local),
                PCWSTR::null(),
                Some(&mut date),
            ),
            GetTimeFormatW(
                LOCALE_USER_DEFAULT,
                0,
                Some(&local),
                PCWSTR::null(),
                Some(&mut time),
            ),
        )
    };
    if date_len <= 0 || time_len <= 0 {
        return None;
    }
    let ticks = (u64::from(wall_time.dwHighDateTime) << 32) | u64::from(wall_time.dwLowDateTime);
    let date = String::from_utf16_lossy(&date[..date_len as usize - 1]);
    let time = String::from_utf16_lossy(&time[..time_len as usize - 1]);
    Some(((ticks / 10_000_000) as f64, format!("{date} {time}")))
}
