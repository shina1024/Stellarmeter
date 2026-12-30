use crate::{formula::number, ini::Options};
use anyhow::Result;
use chrono::{
    DateTime, Datelike, FixedOffset, Local, Locale, NaiveDate, NaiveDateTime, Timelike, Utc,
};
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{GetDateFormatW, GetTimeFormatW, LOCALE_USER_DEFAULT},
        System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION},
    },
    core::PCWSTR,
};

mod parser;

const WINDOWS_EPOCH_OFFSET: i64 = 11_644_473_600;
const LC_TIME: i32 = 5;
const EINVAL: i32 = 22;
const ERANGE: i32 = 34;
const MAX_LINE_LENGTH: usize = 4096;
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
const MAX_SYSTEM_TIME_YEAR: i32 = 30827;

#[repr(C)]
struct Tm {
    tm_sec: i32,
    tm_min: i32,
    tm_hour: i32,
    tm_mday: i32,
    tm_mon: i32,
    tm_year: i32,
    tm_wday: i32,
    tm_yday: i32,
    tm_isdst: i32,
}

type InvalidParameterHandler =
    Option<unsafe extern "C" fn(*const u16, *const u16, *const u16, u32, usize)>;

unsafe extern "C" {
    fn wcsftime(s: *mut u16, max: usize, format: *const u16, tm: *const Tm) -> usize;
    fn _wcreate_locale(category: i32, locale: *const u16) -> *mut c_void;
    fn _wcsftime_l(
        s: *mut u16,
        max: usize,
        format: *const u16,
        tm: *const Tm,
        locale: *mut c_void,
    ) -> usize;
    fn _free_locale(locale: *mut c_void);
    fn wcstod(s: *const u16, end: *mut *const u16) -> f64;
    fn _errno() -> *mut i32;
    fn _set_thread_local_invalid_parameter_handler(
        handler: InvalidParameterHandler,
    ) -> InvalidParameterHandler;
}

struct InvalidParameterGuard(InvalidParameterHandler);

impl InvalidParameterGuard {
    fn silence() -> Self {
        let previous =
            unsafe { _set_thread_local_invalid_parameter_handler(Some(ignore_invalid_parameter)) };
        Self(previous)
    }
}

impl Drop for InvalidParameterGuard {
    fn drop(&mut self) {
        unsafe {
            _set_thread_local_invalid_parameter_handler(self.0);
        }
    }
}

unsafe extern "C" fn ignore_invalid_parameter(
    _: *const u16,
    _: *const u16,
    _: *const u16,
    _: u32,
    _: usize,
) {
}

enum FormatLocale {
    Default,
    Local,
    Named(String),
}

enum Timestamp {
    Current,
    Fixed(DateTime<FixedOffset>),
    Invalid,
    DstStart(i32),
    DstEnd(i32),
    DstNextStart,
    DstNextEnd,
}

pub struct Time {
    format: Option<String>,
    locale: FormatLocale,
    zone: Option<i64>,
    timestamp: Timestamp,
    source: String,
}

pub(super) fn translate(mask: &str) -> String {
    let mut chars = mask.chars().peekable();
    let mut result = String::new();
    while let Some(c) = chars.next() {
        if c != '%' {
            result.push(c);
            continue;
        }
        if chars.next_if_eq(&'#').is_none() {
            result.push('%');
            if let Some(code) = chars.next() {
                result.push(code)
            }
            continue;
        }
        match chars.next() {
            Some('c') => result.push_str("%A, %B %-d, %Y %H:%M:%S"),
            Some('x') => result.push_str("%A, %B %-d, %Y"),
            Some(c) => {
                result.push_str("%-");
                result.push(c);
            }
            None => result.push('%'),
        }
    }
    result
}

impl Time {
    #[cfg(test)]
    pub fn parse(opts: &Options) -> Result<Self> {
        Self::parse_in(opts, "Time")
    }

    pub fn parse_in(opts: &Options, source: &str) -> Result<Self> {
        let format = opts.get("format").filter(|s| !s.is_empty()).cloned();
        let timestamp = if let Some(input) = opts.get("timestamp").filter(|s| !s.is_empty()) {
            if let Some(dst) = dst_timestamp(input) {
                dst
            } else if let Some(mask) = opts.get("timestampformat").filter(|mask| !mask.is_empty()) {
                let (mask, system_locale) = match mask.trim().to_ascii_lowercase().as_str() {
                    "locale-date" => ("%x".to_owned(), true),
                    "locale-time" => ("%X".to_owned(), true),
                    _ => (mask.clone(), false),
                };
                let configured_locale = opts
                    .get("timestamplocale")
                    .map_or("C", String::as_str)
                    .to_owned();
                let locale = if system_locale {
                    "local".to_owned()
                } else {
                    configured_locale.clone()
                };
                let seconds = parser::parse(input, &mask, &locale).unwrap_or_else(|error| {
                    let message = match error {
                        parser::ParseError::InvalidLocale => {
                            format!("Invalid TimeStampLocale: {configured_locale}")
                        }
                        parser::ParseError::InvalidTimeZone => {
                            format!("Invalid time zone in TimeStamp: {input}")
                        }
                        parser::ParseError::InvalidDate => format!("Parsing error: {mask}"),
                        _ => format!("Invalid TimeStampFormat: {mask}"),
                    };
                    crate::debug::push_log("Error", source.to_owned(), message);
                    0
                });
                match fixed_from_ticks(seconds.saturating_mul(10_000_000)) {
                    Some(time) => Timestamp::Fixed(time),
                    None => Timestamp::Invalid,
                }
            } else {
                let seconds = parse_double(input, -1.0);
                if seconds < 0. {
                    Timestamp::Current
                } else {
                    match fixed_from_ticks(ticks_from_seconds(seconds)) {
                        Some(time) => Timestamp::Fixed(time),
                        None => Timestamp::Invalid,
                    }
                }
            }
        } else {
            Timestamp::Current
        };
        let locale = match opts.get("formatlocale").map(String::as_str) {
            None | Some("") => FormatLocale::Default,
            Some(value) if value.eq_ignore_ascii_case("local") => FormatLocale::Local,
            Some(value) => {
                if !locale_valid(value) {
                    crate::debug::push_log(
                        "Error",
                        source.to_owned(),
                        format!("Invalid FormatLocale: {value}"),
                    );
                }
                FormatLocale::Named(value.to_owned())
            }
        };
        let zone = if matches!(timestamp, Timestamp::Current) {
            match opts.get("timezone") {
                Some(value) if !value.eq_ignore_ascii_case("local") => {
                    let hours = parse_double(value, 0.0);
                    let daylight = crate::section::enabled_or(opts, "daylightsavingtime", true);
                    Some(timezone_delta(hours, daylight))
                }
                _ => None,
            }
        } else {
            None
        };
        Ok(Self {
            format,
            locale,
            zone,
            timestamp,
            source: source.to_owned(),
        })
    }

    pub fn read(&self, now: DateTime<Local>, _local: Locale) -> (f64, String, i64) {
        let time = match &self.timestamp {
            Timestamp::Fixed(time) => *time,
            Timestamp::Invalid => return (0., String::new(), i64::MIN / 10_000_000),
            Timestamp::Current => match self.zone {
                Some(delta) => {
                    let utc = now.naive_utc().and_utc().timestamp() + WINDOWS_EPOCH_OFFSET;
                    let ticks = utc.wrapping_mul(10_000_000).wrapping_add(delta);
                    match fixed_from_ticks(ticks) {
                        Some(time) => time,
                        None => return (0., String::new(), i64::MIN / 10_000_000),
                    }
                }
                None => now.fixed_offset(),
            },
            Timestamp::DstStart(year) => fixed_from_naive(dst_transition(true, *year)),
            Timestamp::DstEnd(year) => fixed_from_naive(dst_transition(false, *year)),
            Timestamp::DstNextStart => fixed_from_naive(dst_next(true, now)),
            Timestamp::DstNextEnd => fixed_from_naive(dst_next(false, now)),
        };
        let timestamp = time.naive_local().and_utc().timestamp() + WINDOWS_EPOCH_OFFSET;
        let formatted = match self.format.as_deref() {
            Some(mask) if mask.eq_ignore_ascii_case("locale-date") => {
                windows_locale_date(&time.naive_local(), false)
            }
            Some(mask) if mask.eq_ignore_ascii_case("locale-time") => {
                windows_locale_date(&time.naive_local(), true)
            }
            Some(mask) => format_time(mask, &time, &self.locale, &self.source),
            None => format_time("%H:%M:%S", &time, &self.locale, &self.source),
        };
        let value = if self.format.is_some() {
            super::string::prefix(&formatted)
        } else {
            timestamp as f64
        };
        (value, formatted, timestamp)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn locale_valid(name: &str) -> bool {
    let name = wide(name);
    // SAFETY: name is NUL-terminated and the returned locale is freed exactly once here.
    unsafe {
        let locale = _wcreate_locale(LC_TIME, name.as_ptr());
        if locale.is_null() {
            false
        } else {
            _free_locale(locale);
            true
        }
    }
}

fn c_format_l(name: &str, format: &[u16], tm: &Tm, buffer: &mut [u16]) -> Option<usize> {
    let locale_name = wide(name);
    // SAFETY: locale_name is NUL-terminated and _wcreate_locale returns a locale or null.
    let locale = unsafe { _wcreate_locale(LC_TIME, locale_name.as_ptr()) };
    if locale.is_null() {
        return None;
    }
    // SAFETY: errno is a valid thread-local pointer.
    unsafe { *crt_errno() = 0 };
    // SAFETY: locale is live and format, tm, and buffer are valid for the synchronous call.
    let len = unsafe {
        _wcsftime_l(
            buffer.as_mut_ptr(),
            buffer.len(),
            format.as_ptr(),
            tm,
            locale,
        )
    };
    // SAFETY: locale was created by _wcreate_locale above and is no longer used.
    unsafe { _free_locale(locale) };
    Some(len)
}

fn format_time(
    format: &str,
    time: &DateTime<FixedOffset>,
    locale: &FormatLocale,
    source: &str,
) -> String {
    let naive = time.naive_local();
    let tm = Tm {
        tm_sec: naive.second() as i32,
        tm_min: naive.minute() as i32,
        tm_hour: naive.hour() as i32,
        tm_mday: naive.day() as i32,
        tm_mon: naive.month0() as i32,
        tm_year: naive.year() - 1900,
        tm_wday: naive.weekday().num_days_from_sunday() as i32,
        tm_yday: naive.ordinal0() as i32,
        tm_isdst: 0,
    };
    let mask = wide(format);
    let mut buffer = [0u16; MAX_LINE_LENGTH];
    let len = {
        let _guard = InvalidParameterGuard::silence();
        let len = match locale {
            FormatLocale::Default => c_format_default(&mask, &tm, &mut buffer),
            FormatLocale::Local => c_format_l("", &mask, &tm, &mut buffer)
                .unwrap_or_else(|| c_format_default(&mask, &tm, &mut buffer)),
            FormatLocale::Named(name) => c_format_l(name, &mask, &tm, &mut buffer)
                .unwrap_or_else(|| c_format_default(&mask, &tm, &mut buffer)),
        };
        // SAFETY: errno is a valid thread-local pointer.
        if unsafe { *crt_errno() } == EINVAL {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!("Time: \"Format={format}\" invalid"),
            );
            return String::new();
        }
        len
    };
    if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
    }
}

fn c_format_default(format: &[u16], tm: &Tm, buffer: &mut [u16]) -> usize {
    // SAFETY: format and tm are valid and buffer is writable for the synchronous call.
    unsafe {
        *crt_errno() = 0;
        wcsftime(buffer.as_mut_ptr(), buffer.len(), format.as_ptr(), tm)
    }
}

fn system_time(naive: &NaiveDateTime) -> SYSTEMTIME {
    SYSTEMTIME {
        wYear: naive.year() as u16,
        wMonth: naive.month() as u16,
        wDayOfWeek: naive.weekday().num_days_from_sunday() as u16,
        wDay: naive.day() as u16,
        wHour: naive.hour() as u16,
        wMinute: naive.minute() as u16,
        wSecond: naive.second() as u16,
        wMilliseconds: 0,
    }
}

fn windows_locale_date(naive: &NaiveDateTime, time_only: bool) -> String {
    let st = system_time(naive);
    let mut buffer = [0u16; MAX_LINE_LENGTH];
    // SAFETY: st and buffer are valid for the synchronous call and null selects user defaults.
    let len = unsafe {
        if time_only {
            GetTimeFormatW(
                LOCALE_USER_DEFAULT,
                0,
                Some(&st),
                PCWSTR::null(),
                Some(&mut buffer),
            )
        } else {
            GetDateFormatW(
                LOCALE_USER_DEFAULT,
                0,
                Some(&st),
                PCWSTR::null(),
                Some(&mut buffer),
            )
        }
    };
    if len <= 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..len as usize - 1])
    }
}

fn adjusted_seconds(
    hours: f64,
    daylight_saving_time: bool,
    local_daylight: bool,
    daylight_bias_minutes: i32,
) -> i64 {
    let seconds = hours * 3600.
        - if daylight_saving_time && local_daylight {
            f64::from(daylight_bias_minutes) * 60.
        } else {
            0.
        };
    double_to_i64(seconds)
}

fn timezone_delta(hours: f64, daylight_saving_time: bool) -> i64 {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    // SAFETY: GetTimeZoneInformation writes into the local TIME_ZONE_INFORMATION.
    let state = unsafe { GetTimeZoneInformation(&mut tzi) };
    adjusted_seconds(
        hours,
        daylight_saving_time,
        state == TIME_ZONE_ID_DAYLIGHT,
        tzi.DaylightBias,
    )
    .wrapping_mul(10_000_000)
}

fn double_to_i64(value: f64) -> i64 {
    if value.is_finite() && value < 9_223_372_036_854_775_808. {
        value as i64
    } else {
        i64::MIN
    }
}

fn ticks_from_seconds(seconds: f64) -> i64 {
    double_to_i64(seconds * 10_000_000.)
}

fn parse_double(input: &str, default: f64) -> f64 {
    if input.starts_with('(') {
        return number(input).unwrap_or(default);
    }
    if input.is_empty() {
        return default;
    }
    let text = wide(input);
    // SAFETY: text is NUL-terminated and errno is a valid thread-local pointer.
    unsafe {
        *crt_errno() = 0;
        let value = wcstod(text.as_ptr(), std::ptr::null_mut());
        if *crt_errno() != ERANGE {
            return value;
        }
    }
    default
}

unsafe fn crt_errno() -> *mut i32 {
    // SAFETY: _errno returns the caller's thread-local errno pointer.
    unsafe { _errno() }
}

fn dst_timestamp(input: &str) -> Option<Timestamp> {
    if let Some(suffix) = input.strip_prefix("DSTStart") {
        Some(Timestamp::DstStart(dst_year(suffix)))
    } else if let Some(suffix) = input.strip_prefix("DSTEnd") {
        Some(Timestamp::DstEnd(dst_year(suffix)))
    } else if input.eq_ignore_ascii_case("DSTNextStart") {
        Some(Timestamp::DstNextStart)
    } else if input.eq_ignore_ascii_case("DSTNextEnd") {
        Some(Timestamp::DstNextEnd)
    } else {
        None
    }
}

fn dst_year(suffix: &str) -> i32 {
    (parse_double(suffix, f64::MIN_POSITIVE) as i32 as u16) as i32
}

fn epoch_1601() -> NaiveDateTime {
    NaiveDate::from_ymd_opt(1601, 1, 1)
        .and_then(|date| date.and_hms_opt(0, 0, 0))
        .unwrap()
}

fn last_day_of_month(year: i32, month: u32) -> Option<u32> {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    Some(next.pred_opt()?.day())
}

fn transition_date(st: SYSTEMTIME, year: i32) -> Option<NaiveDateTime> {
    if st.wMonth == 0 || st.wMonth > 12 || !(1..=MAX_SYSTEM_TIME_YEAR).contains(&year) {
        return None;
    }
    let month = st.wMonth as u32;
    let week = st.wDay;
    if !(1..=5).contains(&week) {
        return None;
    }
    let target = st.wDayOfWeek as i64;
    let last = last_day_of_month(year, month)?;
    let day = if week == 5 {
        let last_weekday = NaiveDate::from_ymd_opt(year, month, last)?
            .weekday()
            .num_days_from_sunday() as i64;
        let diff = target - last_weekday;
        last as i64 + diff - if diff > 0 { 7 } else { 0 }
    } else {
        let first_weekday = NaiveDate::from_ymd_opt(year, month, 1)?
            .weekday()
            .num_days_from_sunday() as i64;
        let diff = target - first_weekday;
        let mut occurrence = (week - 1) as i64;
        if diff < 0 {
            occurrence += 1;
        }
        1 + diff + occurrence * 7
    };
    if day < 1 || day > last as i64 {
        return None;
    }
    NaiveDate::from_ymd_opt(year, month, day as u32)?.and_hms_opt(
        st.wHour as u32,
        st.wMinute as u32,
        st.wSecond as u32,
    )
}

fn dst_transition(start: bool, year: i32) -> NaiveDateTime {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    // SAFETY: GetTimeZoneInformation writes into the local TIME_ZONE_INFORMATION.
    let state = unsafe { GetTimeZoneInformation(&mut tzi) };
    if state == 0 || state == u32::MAX {
        return epoch_1601();
    }
    let st = if start {
        tzi.DaylightDate
    } else {
        tzi.StandardDate
    };
    transition_date(st, year).unwrap_or_else(epoch_1601)
}

fn dst_next(start: bool, now: DateTime<Local>) -> NaiveDateTime {
    let year = now.naive_utc().year();
    let transition = dst_transition(start, year);
    if transition == epoch_1601() {
        return transition;
    }
    if now.naive_utc() < transition {
        return transition;
    }
    dst_transition(start, year + 1)
}

fn fixed_from_naive(naive: NaiveDateTime) -> DateTime<FixedOffset> {
    naive.and_utc().fixed_offset()
}

fn fixed_from_ticks(ticks: i64) -> Option<DateTime<FixedOffset>> {
    if ticks < 0 {
        return None;
    }
    let seconds = ticks / 10_000_000;
    let unix = seconds.checked_sub(WINDOWS_EPOCH_OFFSET)?;
    DateTime::<Utc>::from_timestamp(unix, 0).map(|time| time.fixed_offset())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    #[test]
    fn default_weekday_is_english_and_local_is_explicit() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 18, 0, 5, 6)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let mut opts = Options::from([
            ("format".into(), "%A %#H:%M".into()),
            ("timezone".into(), "0".into()),
        ]);
        assert_eq!(
            Time::parse(&opts)?.read(now, Locale::ja_JP).1,
            "Friday 0:05"
        );
        opts.insert("formatlocale".into(), "Local".into());
        assert_eq!(
            Time::parse(&opts)?.read(now, Locale::ja_JP).1,
            "金曜日 0:05"
        );
        opts.insert("formatlocale".into(), "ja-JP".into());
        opts.insert("timezone".into(), "5.5".into());
        assert_eq!(
            Time::parse(&opts)?.read(now, Locale::en_US).1,
            "金曜日 5:35"
        );
        Ok(())
    }
    #[test]
    fn windows_timestamp_and_parsed_date_refer_to_the_same_instant() -> Result<()> {
        let now = Local::now();
        let mut opts = Options::from([("timestamp".into(), "11644473600".into())]);
        let numeric = Time::parse(&opts)?.read(now, Locale::ja_JP);
        assert_eq!(numeric, (11644473600., "00:00:00".into(), 11644473600));
        opts.insert("timestampformat".into(), String::new());
        assert_eq!(Time::parse(&opts)?.read(now, Locale::ja_JP), numeric);
        opts.insert("timestamp".into(), "1970-01-01 00:00:00".into());
        opts.insert("timestampformat".into(), "%F %T".into());
        assert_eq!(Time::parse(&opts)?.read(now, Locale::ja_JP), numeric);
        Ok(())
    }

    #[test]
    fn windows_locale_and_crt_formatting_match_rainmeter() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 2, 18, 9, 8, 7)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let mut opts = Options::from([
            ("format".into(), "%#c".into()),
            ("timezone".into(), "0".into()),
        ]);
        assert_eq!(
            Time::parse(&opts)?.read(now, Locale::ja_JP).1,
            "Wednesday, February 18, 2026 09:08:07"
        );
        opts.insert("formatlocale".into(), "de-DE".into());
        assert_eq!(
            Time::parse(&opts)?.read(now, Locale::ja_JP).1,
            "Mittwoch, 18. Februar 2026 09:08:07"
        );
        Ok(())
    }

    #[test]
    fn locale_date_and_time_use_windows_user_locale() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 18, 9, 8, 7)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let mut opts = Options::from([
            ("format".into(), "locale-date".into()),
            ("timezone".into(), "0".into()),
        ]);
        let date = Time::parse(&opts)?.read(now, Locale::en_US).1;
        assert_ne!(date, "locale-date");
        assert!(date.contains("2026"), "{date}");
        opts.insert("format".into(), "locale-time".into());
        let time = Time::parse(&opts)?.read(now, Locale::en_US).1;
        assert_ne!(time, "locale-time");
        assert!(time.contains(':') && time.contains('8'), "{time}");
        Ok(())
    }

    #[test]
    fn formatted_numeric_value_uses_leading_numeric_prefix() -> Result<()> {
        let timestamp = WINDOWS_EPOCH_OFFSET + 9 * 3600;
        let opts = Options::from([
            ("format".into(), "%H:%M".into()),
            ("timestamp".into(), timestamp.to_string()),
        ]);
        let (value, formatted, seconds) = Time::parse(&opts)?.read(Local::now(), Locale::en_US);
        assert_eq!(formatted, "09:00");
        assert_eq!(value, 9.);
        assert_eq!(seconds, timestamp);
        Ok(())
    }

    #[test]
    fn timestamp_formats_with_offsets_convert_to_utc() -> Result<()> {
        let mut opts = Options::from([
            ("timestamp".into(), "1970-01-01 09:00:00 +0900".into()),
            ("timestampformat".into(), "%Y-%m-%d %H:%M:%S %z".into()),
        ]);
        let (_, formatted, timestamp) = Time::parse(&opts)?.read(Local::now(), Locale::en_US);
        assert_eq!(formatted, "00:00:00");
        assert_eq!(timestamp, WINDOWS_EPOCH_OFFSET);
        opts.insert("timestamp".into(), "1970-01-01 09:00:00 UTC".into());
        opts.insert("timestampformat".into(), "%Y-%m-%d %H:%M:%S %Z".into());
        let (_, formatted, timestamp) = Time::parse(&opts)?.read(Local::now(), Locale::en_US);
        assert_eq!(formatted, "09:00:00");
        assert_eq!(timestamp, WINDOWS_EPOCH_OFFSET + 9 * 3600);
        Ok(())
    }

    #[test]
    fn timestamp_locale_and_composite_formats_parse() -> Result<()> {
        let mut opts = Options::from([
            (
                "timestamp".into(),
                "Samstag, 26. Dezember 2015 13:04:05".into(),
            ),
            ("timestampformat".into(), "%A, %d. %B %Y %H:%M:%S".into()),
            ("timestamplocale".into(), "de-DE".into()),
            ("format".into(), "%Y-%m-%d %H:%M:%S".into()),
        ]);
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "2015-12-26 13:04:05"
        );
        opts.insert("timestamp".into(), "09.02.2024".into());
        opts.insert("timestampformat".into(), "%x".into());
        opts.insert("format".into(), "%Y-%m-%d".into());
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "2024-02-09"
        );
        opts.remove("timestamplocale");
        opts.insert(
            "timestamp".into(),
            "Friday, February 9, 2024 13:04:05".into(),
        );
        opts.insert("timestampformat".into(), "%#c".into());
        opts.insert("format".into(), "%Y-%m-%d %H:%M:%S".into());
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "2024-02-09 13:04:05"
        );
        opts.insert("timestamp".into(), "1:04:05 PM".into());
        opts.insert("timestampformat".into(), "%r".into());
        opts.insert("format".into(), "%H:%M:%S".into());
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "13:04:05"
        );
        Ok(())
    }

    #[test]
    fn locale_date_and_time_override_timestamp_locale() -> Result<()> {
        let naive = NaiveDate::from_ymd_opt(2024, 2, 9)
            .unwrap()
            .and_hms_opt(13, 4, 0)
            .unwrap();
        let mut opts = Options::from([
            ("timestamp".into(), windows_locale_date(&naive, false)),
            ("timestampformat".into(), "locale-date".into()),
            ("timestamplocale".into(), "de-DE".into()),
            ("format".into(), "%Y-%m-%d".into()),
        ]);
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "2024-02-09"
        );
        opts.insert("timestamp".into(), windows_locale_date(&naive, true));
        opts.insert("timestampformat".into(), "locale-time".into());
        opts.insert("format".into(), "%H:%M:%S".into());
        assert_eq!(
            Time::parse(&opts)?.read(Local::now(), Locale::en_US).1,
            "13:04:00"
        );
        Ok(())
    }

    #[test]
    fn negative_timestamp_uses_current_time() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 18, 0, 5, 6)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let opts = Options::from([
            ("format".into(), "%H:%M:%S".into()),
            ("timezone".into(), "0".into()),
            ("timestamp".into(), "-1".into()),
        ]);
        assert_eq!(Time::parse(&opts)?.read(now, Locale::en_US).1, "00:05:06");
        Ok(())
    }

    #[test]
    fn invalid_timestamp_logs_rainmeter_validation_errors() -> Result<()> {
        let cases = [
            (
                "time-invalid-locale-log-test",
                Options::from([
                    ("timestamp".into(), "2024-01-01".into()),
                    ("timestampformat".into(), "%Y-%m-%d".into()),
                    ("timestamplocale".into(), "@".into()),
                ]),
                "Invalid TimeStampLocale: @",
            ),
            (
                "time-invalid-zone-log-test",
                Options::from([
                    ("timestamp".into(), "2024-01-01 Nowhere Time".into()),
                    ("timestampformat".into(), "%Y-%m-%d %Z".into()),
                ]),
                "Invalid time zone in TimeStamp: 2024-01-01 Nowhere Time",
            ),
            (
                "time-invalid-date-log-test",
                Options::from([
                    ("timestamp".into(), "2023-02-29".into()),
                    ("timestampformat".into(), "%Y-%m-%d".into()),
                ]),
                "Parsing error: %Y-%m-%d",
            ),
            (
                "time-invalid-format-log-test",
                Options::from([
                    ("timestamp".into(), "2024".into()),
                    ("timestampformat".into(), "%Q".into()),
                ]),
                "Invalid TimeStampFormat: %Q",
            ),
        ];
        for (source, opts, message) in cases {
            let time = Time::parse_in(&opts, source)?;
            assert_eq!(time.read(Local::now(), Locale::en_US).1, "00:00:00");
            assert!(
                crate::debug::test_log_entries()
                    .iter()
                    .any(|(logged_source, logged)| {
                        logged_source == source && logged == message
                    }),
                "{message}"
            );
        }
        Ok(())
    }

    #[test]
    fn invalid_format_locale_logs_and_uses_default_locale() -> Result<()> {
        let source = "time-invalid-format-locale-log-test";
        let opts = Options::from([
            ("format".into(), "%A %#H".into()),
            ("formatlocale".into(), "@".into()),
            ("timestamp".into(), "11644473600".into()),
        ]);
        assert_eq!(
            Time::parse_in(&opts, source)?
                .read(Local::now(), Locale::en_US)
                .1,
            "Thursday 0"
        );
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(logged_source, logged)| {
                    logged_source == source && logged == "Invalid FormatLocale: @"
                })
        );
        Ok(())
    }

    #[test]
    fn dst_timestamp_codes_parse() {
        assert!(matches!(
            dst_timestamp("DSTStart2026"),
            Some(Timestamp::DstStart(2026))
        ));
        assert!(matches!(
            dst_timestamp("DSTStart"),
            Some(Timestamp::DstStart(0))
        ));
        assert!(matches!(
            dst_timestamp("DSTEnd2027.9"),
            Some(Timestamp::DstEnd(2027))
        ));
        assert!(matches!(
            dst_timestamp("DSTNextStart"),
            Some(Timestamp::DstNextStart)
        ));
        assert!(matches!(
            dst_timestamp("DSTNextEnd"),
            Some(Timestamp::DstNextEnd)
        ));
        assert!(matches!(
            dst_timestamp("dstnextstart"),
            Some(Timestamp::DstNextStart)
        ));
        assert!(dst_timestamp("dststart2026").is_none());
        assert!(dst_timestamp("DSTNextStart2026").is_none());
        assert!(matches!(
            dst_timestamp("DSTStart2026abc"),
            Some(Timestamp::DstStart(2026))
        ));
        assert!(matches!(
            dst_timestamp("DSTStartabc"),
            Some(Timestamp::DstStart(0))
        ));
        assert!(dst_timestamp("2026").is_none());
    }

    #[test]
    fn transition_date_finds_nth_and_last_weekdays() {
        let transition = |month, week, weekday, hour| {
            let st = SYSTEMTIME {
                wMonth: month,
                wDay: week,
                wDayOfWeek: weekday,
                wHour: hour,
                ..Default::default()
            };
            transition_date(st, 2026)
        };
        let date = |month, day, hour| {
            Some(
                NaiveDate::from_ymd_opt(2026, month, day)
                    .unwrap()
                    .and_hms_opt(hour, 0, 0)
                    .unwrap(),
            )
        };
        assert_eq!(transition(3, 2, 0, 2), date(3, 8, 2));
        assert_eq!(transition(11, 1, 0, 2), date(11, 1, 2));
        assert_eq!(transition(3, 5, 0, 1), date(3, 29, 1));
        assert_eq!(transition(10, 5, 0, 1), date(10, 25, 1));
        assert_eq!(transition(0, 1, 0, 0), None);
        let valid = SYSTEMTIME {
            wMonth: 3,
            wDay: 2,
            wDayOfWeek: 0,
            ..Default::default()
        };
        assert_eq!(transition_date(valid, 0), None);
        assert_eq!(transition_date(valid, 30828), None);
        assert!(transition_date(valid, 30827).is_some());
    }

    #[test]
    fn daylight_saving_time_adjusts_configured_offset() {
        assert_eq!(adjusted_seconds(-5., true, true, -60), -14_400);
        assert_eq!(adjusted_seconds(-5., false, true, -60), -18_000);
        assert_eq!(adjusted_seconds(-5., true, false, -60), -18_000);
    }

    #[test]
    fn windows_format_masks_and_out_of_range_timestamps_match_rainmeter() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 18, 0, 5, 6)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let read = |format: &str, timestamp: &str| -> Result<(f64, String)> {
            let opts = Options::from([
                ("format".into(), format.into()),
                ("timestamp".into(), timestamp.into()),
                ("timezone".into(), "0".into()),
            ]);
            let (value, text, _) = Time::parse(&opts)?.read(now, Locale::en_US);
            Ok((value, text))
        };
        for format in [
            "%Q", "%", "abc%Qdef", "%s", "%k", "%l", "%P", "%f", "%v", "%+",
        ] {
            assert_eq!(
                read(format, "11644473600")?,
                (0., String::new()),
                "{format}"
            );
        }
        assert_eq!(read("%Ec", "11644473600")?.1, "Thu Jan  1 00:00:00 1970");
        assert_eq!(read("%Od", "11644473600")?.1, "01");
        assert_eq!(read("%#A", "11644473600")?.1, "Thursday");
        assert_eq!(
            read("%#c", "11644473600")?.1,
            "Thursday, January 01, 1970 00:00:00"
        );
        assert_eq!(read("%T", "11644473600")?.1, "00:00:00");
        assert_eq!(read("%C", "11644473600")?.1, "19");
        assert_eq!(read("%r", "11644473600")?.1, "12:00:00 AM");
        assert_eq!(
            read("%Y-%m-%d %H:%M:%S", "123abc")?.1,
            "1601-01-01 00:02:03"
        );
        assert_eq!(read("%Y-%m-%d %H:%M:%S", "0x10")?.1, "1601-01-01 00:00:16");
        assert_eq!(read("%Y-%m-%d %H:%M:%S", "(1+2)")?.1, "1601-01-01 00:00:03");
        for timestamp in ["1e20", "1e15", "inf", "nan", "3e11", "9e11", "922337203685"] {
            assert_eq!(
                read("%Y-%m-%d %H:%M:%S", timestamp)?,
                (0., String::new()),
                "{timestamp}"
            );
        }
        assert_eq!(read("%Y-%m-%d %H:%M:%S", "2e11")?.1, "7938-10-01 19:33:20");
        assert_eq!(read("%Y-%m-%d %H:%M:%S", "1e400")?.1, "2026-12-18 00:05:06");
        assert_eq!(read("%Y-%m-%d %H:%M:%S", "-0.5")?.1, "2026-12-18 00:05:06");
        assert_eq!(
            read("%Y-%m-%d %H:%M:%S", "DSTStart")?.1,
            "1601-01-01 00:00:00"
        );
        assert_eq!(
            read("%Y-%m-%d %H:%M:%S", "dststart2026")?.1,
            "1601-01-01 00:00:00"
        );
        Ok(())
    }

    #[test]
    fn timezone_offsets_match_rainmeter() -> Result<()> {
        let now = Utc
            .with_ymd_and_hms(2026, 12, 18, 0, 5, 6)
            .single()
            .unwrap()
            .with_timezone(&Local);
        let read = |timezone: &str| -> Result<String> {
            let opts = Options::from([
                ("format".into(), "%Y-%m-%d %H:%M:%S".into()),
                ("timezone".into(), timezone.into()),
            ]);
            Ok(Time::parse(&opts)?.read(now, Locale::en_US).1)
        };
        assert_eq!(read("")?, "2026-12-18 00:05:06");
        assert_eq!(read("abc")?, "2026-12-18 00:05:06");
        assert_eq!(read("1e400")?, "2026-12-18 00:05:06");
        assert_eq!(read("5.5abc")?, "2026-12-18 05:35:06");
        assert_eq!(read("25")?, "2026-12-19 01:05:06");
        assert_eq!(read("-25")?, "2026-12-16 23:05:06");
        assert_eq!(read("1e20")?, "2026-12-18 00:05:06");
        assert_eq!(read("1e10")?, "");
        Ok(())
    }
}
