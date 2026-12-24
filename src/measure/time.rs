use crate::{formula::number, ini::Options};
use anyhow::{Context, Result, ensure};
use chrono::{
    DateTime, Datelike, FixedOffset, Local, Locale, NaiveDate, NaiveDateTime, TimeDelta, Timelike,
    Utc,
    format::{Fixed, Item, StrftimeItems},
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

const WINDOWS_EPOCH_OFFSET: i64 = 11_644_473_600;
const LC_TIME: i32 = 5;
const TIME_ZONE_ID_DAYLIGHT: u32 = 2;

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
}

enum FormatLocale {
    Default,
    Local,
    Named(String),
}

enum Timestamp {
    Current,
    Fixed(DateTime<FixedOffset>),
    DstStart(Option<i32>),
    DstEnd(Option<i32>),
    DstNextStart,
    DstNextEnd,
}

pub struct Time {
    format: Option<String>,
    locale: FormatLocale,
    zone: Option<FixedOffset>,
    timestamp: Timestamp,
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
    pub fn parse(opts: &Options) -> Result<Self> {
        let format = opts.get("format").filter(|s| !s.is_empty()).cloned();
        if let Some(mask) = &format {
            let translated = translate(mask);
            ensure!(
                !StrftimeItems::new(&translated).any(|item| matches!(item, Item::Error)),
                "invalid time format {mask}"
            );
        }
        let locale = match opts.get("formatlocale").map(String::as_str) {
            None | Some("") => FormatLocale::Default,
            Some(value) if value.eq_ignore_ascii_case("local") => FormatLocale::Local,
            Some(value) => FormatLocale::Named(value.to_owned()),
        };
        let timestamp = if let Some(input) = opts.get("timestamp").filter(|s| !s.is_empty()) {
            if let Some(dst) = dst_timestamp(input) {
                dst
            } else if let Some(mask) = opts.get("timestampformat").filter(|mask| !mask.is_empty()) {
                let mask = match mask.trim().to_ascii_lowercase().as_str() {
                    "locale-date" => "%x".to_owned(),
                    "locale-time" => "%X".to_owned(),
                    _ => translate(mask),
                };
                let (has_offset, has_zone_name) = timestamp_directives(&mask);
                if has_zone_name {
                    let named_offset = named_timezone_offset(input)?;
                    if has_offset {
                        let parsed = DateTime::parse_from_str(input, &mask)?;
                        ensure!(
                            i64::from(parsed.offset().local_minus_utc()) == named_offset * 60,
                            "invalid time zone in TimeStamp"
                        );
                        Timestamp::Fixed(parsed.with_timezone(&Utc).fixed_offset())
                    } else {
                        let naive = NaiveDateTime::parse_from_str(input, &mask)?;
                        let utc = naive
                            .and_utc()
                            .checked_sub_signed(TimeDelta::seconds(named_offset * 60))
                            .context("TimeStamp out of range")?;
                        Timestamp::Fixed(utc.fixed_offset())
                    }
                } else if has_offset {
                    Timestamp::Fixed(
                        DateTime::parse_from_str(input, &mask)?
                            .with_timezone(&Utc)
                            .fixed_offset(),
                    )
                } else {
                    Timestamp::Fixed(
                        NaiveDateTime::parse_from_str(input, &mask)?
                            .and_utc()
                            .fixed_offset(),
                    )
                }
            } else {
                match number(input).ok().filter(|value| *value >= 0.) {
                    Some(seconds) => {
                        let seconds = (seconds as i64)
                            .checked_sub(WINDOWS_EPOCH_OFFSET)
                            .context("invalid TimeStamp")?;
                        Timestamp::Fixed(
                            DateTime::<Utc>::from_timestamp(seconds, 0)
                                .context("TimeStamp out of range")?
                                .fixed_offset(),
                        )
                    }
                    None => Timestamp::Current,
                }
            }
        } else {
            Timestamp::Current
        };
        let zone = if matches!(timestamp, Timestamp::Current) {
            match opts.get("timezone") {
                Some(s) if !s.eq_ignore_ascii_case("local") && !s.is_empty() => {
                    let hours = number(s)?;
                    let daylight = opts.get("daylightsavingtime").is_none_or(|value| {
                        !matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "false")
                    });
                    Some(timezone_offset(hours, daylight)?)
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
        })
    }

    pub fn read(&self, now: DateTime<Local>, _local: Locale) -> (f64, String, i64) {
        let time = match &self.timestamp {
            Timestamp::Fixed(time) => *time,
            Timestamp::Current => match self.zone {
                Some(offset) => now.with_timezone(&offset),
                None => now.fixed_offset(),
            },
            Timestamp::DstStart(year) => fixed_from_naive(dst_fixed(true, *year, now)),
            Timestamp::DstEnd(year) => fixed_from_naive(dst_fixed(false, *year, now)),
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
            Some(mask) => format_time(mask, &time, &self.locale),
            None => format_time("%H:%M:%S", &time, &self.locale),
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

fn c_format_l(name: &str, format: &[u16], tm: &Tm, buffer: &mut [u16]) -> Option<usize> {
    let locale_name = wide(name);
    // SAFETY: locale_name is NUL-terminated and _wcreate_locale returns a locale or null.
    let locale = unsafe { _wcreate_locale(LC_TIME, locale_name.as_ptr()) };
    if locale.is_null() {
        return None;
    }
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

fn format_time(format: &str, time: &DateTime<FixedOffset>, locale: &FormatLocale) -> String {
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
    let format = wide(format);
    let mut buffer = [0u16; 512];
    let len = match locale {
        FormatLocale::Default => c_format_default(&format, &tm, &mut buffer),
        FormatLocale::Local => c_format_l("", &format, &tm, &mut buffer)
            .unwrap_or_else(|| c_format_default(&format, &tm, &mut buffer)),
        FormatLocale::Named(name) => c_format_l(name, &format, &tm, &mut buffer)
            .unwrap_or_else(|| c_format_default(&format, &tm, &mut buffer)),
    };
    if len == 0 {
        String::new()
    } else {
        String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
    }
}

fn c_format_default(format: &[u16], tm: &Tm, buffer: &mut [u16]) -> usize {
    // SAFETY: format and tm are valid and buffer is writable for the synchronous call.
    unsafe { wcsftime(buffer.as_mut_ptr(), buffer.len(), format.as_ptr(), tm) }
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
    let mut buffer = [0u16; 512];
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
    let mut seconds = (hours * 3600.) as i64;
    if daylight_saving_time && local_daylight {
        seconds -= daylight_bias_minutes as i64 * 60;
    }
    seconds
}

fn timezone_offset(hours: f64, daylight_saving_time: bool) -> Result<FixedOffset> {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    // SAFETY: GetTimeZoneInformation writes into the local TIME_ZONE_INFORMATION.
    let state = unsafe { GetTimeZoneInformation(&mut tzi) };
    let seconds = adjusted_seconds(
        hours,
        daylight_saving_time,
        state == TIME_ZONE_ID_DAYLIGHT,
        tzi.DaylightBias,
    );
    let seconds = i32::try_from(seconds).context("invalid TimeZone")?;
    FixedOffset::east_opt(seconds).context("invalid TimeZone")
}

fn dst_timestamp(input: &str) -> Option<Timestamp> {
    let lower = input.trim().to_ascii_lowercase();
    match lower.as_str() {
        "dstnextstart" => Some(Timestamp::DstNextStart),
        "dstnextend" => Some(Timestamp::DstNextEnd),
        _ => {
            if let Some(suffix) = lower.strip_prefix("dststart") {
                Some(Timestamp::DstStart(dst_year(suffix)))
            } else {
                lower
                    .strip_prefix("dstend")
                    .map(|suffix| Timestamp::DstEnd(dst_year(suffix)))
            }
        }
    }
}

fn dst_year(suffix: &str) -> Option<i32> {
    if suffix.is_empty() {
        return None;
    }
    let year = suffix.trim().parse::<f64>().ok()?;
    year.is_finite().then_some(year as i32)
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
    if st.wMonth == 0 || st.wMonth > 12 || !(1..=u16::MAX as i32).contains(&year) {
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

fn dst_fixed(start: bool, year: Option<i32>, now: DateTime<Local>) -> NaiveDateTime {
    let year = year.unwrap_or_else(|| now.naive_utc().year());
    dst_transition(start, year)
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

fn timestamp_directives(mask: &str) -> (bool, bool) {
    let mut offset = false;
    let mut zone_name = false;
    for item in StrftimeItems::new(mask) {
        match item {
            Item::Fixed(
                Fixed::TimezoneOffset
                | Fixed::TimezoneOffsetColon
                | Fixed::TimezoneOffsetDoubleColon
                | Fixed::TimezoneOffsetTripleColon
                | Fixed::TimezoneOffsetZ
                | Fixed::TimezoneOffsetColonZ,
            ) => offset = true,
            Item::Fixed(Fixed::TimezoneName) => zone_name = true,
            _ => {}
        }
    }
    (offset, zone_name)
}

fn utf16_string(value: &[u16]) -> String {
    let len = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    String::from_utf16_lossy(&value[..len])
}

fn named_timezone_offset(input: &str) -> Result<i64> {
    let mut tzi = TIME_ZONE_INFORMATION::default();
    // SAFETY: GetTimeZoneInformation writes into the local TIME_ZONE_INFORMATION.
    unsafe { GetTimeZoneInformation(&mut tzi) };
    let candidates = [
        (
            utf16_string(&tzi.StandardName),
            -i64::from(tzi.Bias + tzi.StandardBias),
        ),
        (
            utf16_string(&tzi.DaylightName),
            -i64::from(tzi.Bias + tzi.DaylightBias),
        ),
        ("UTC".to_owned(), 0),
        ("GMT".to_owned(), 0),
    ];
    let input = input.to_lowercase();
    let mut best: Option<(usize, i64)> = None;
    for (name, offset) in candidates {
        if name.is_empty() {
            continue;
        }
        let lower = name.to_lowercase();
        if input.contains(&lower) && best.is_none_or(|(len, _)| lower.chars().count() > len) {
            best = Some((lower.chars().count(), offset));
        }
    }
    best.map(|(_, offset)| offset)
        .context("invalid time zone in TimeStamp")
}

fn fixed_from_naive(naive: NaiveDateTime) -> DateTime<FixedOffset> {
    naive.and_utc().fixed_offset()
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
    fn dst_timestamp_codes_parse() {
        assert!(matches!(
            dst_timestamp("DSTStart2026"),
            Some(Timestamp::DstStart(Some(2026)))
        ));
        assert!(matches!(
            dst_timestamp("DSTStart"),
            Some(Timestamp::DstStart(None))
        ));
        assert!(matches!(
            dst_timestamp("DSTEnd2027.9"),
            Some(Timestamp::DstEnd(Some(2027)))
        ));
        assert!(matches!(
            dst_timestamp("DSTNextStart"),
            Some(Timestamp::DstNextStart)
        ));
        assert!(matches!(
            dst_timestamp("DSTNextEnd"),
            Some(Timestamp::DstNextEnd)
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
    }

    #[test]
    fn daylight_saving_time_adjusts_configured_offset() {
        assert_eq!(adjusted_seconds(-5., true, true, -60), -14_400);
        assert_eq!(adjusted_seconds(-5., false, true, -60), -18_000);
        assert_eq!(adjusted_seconds(-5., true, false, -60), -18_000);
    }
}
