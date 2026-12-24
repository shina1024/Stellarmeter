use chrono::{Datelike, NaiveDate, TimeDelta};
use std::{ffi::c_void, fmt};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{
            DATE_USE_ALT_CALENDAR, GetDateFormatEx, GetLocaleInfoEx, LOCALE_SLONGDATE,
            LOCALE_SNATIVEDIGITS, LOCALE_SSHORTDATE, LOCALE_STIMEFORMAT,
        },
        System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION},
    },
    core::PCWSTR,
};

const LC_ALL: i32 = 0;
const WINDOWS_EPOCH_OFFSET: i64 = 11_644_473_600;

#[repr(C)]
#[derive(Default)]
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
    fn _wcreate_locale(category: i32, locale: *const u16) -> *mut c_void;
    fn _wcsftime_l(
        s: *mut u16,
        max: usize,
        format: *const u16,
        tm: *const Tm,
        locale: *mut c_void,
    ) -> usize;
    fn _free_locale(locale: *mut c_void);
    fn _wcsnicmp(s1: *const u16, s2: *const u16, count: usize) -> i32;
    fn _wcsnicmp_l(s1: *const u16, s2: *const u16, count: usize, locale: *mut c_void) -> i32;
    fn _iswspace_l(value: u16, locale: *mut c_void) -> i32;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParseError {
    InvalidLocale,
    InvalidFormat,
    InputMismatch,
    InvalidDate,
    InvalidTimeZone,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLocale => "invalid TimeStampLocale",
            Self::InvalidFormat => "invalid TimeStampFormat",
            Self::InputMismatch => "TimeStamp does not match TimeStampFormat",
            Self::InvalidDate => "invalid date in TimeStamp",
            Self::InvalidTimeZone => "invalid time zone in TimeStamp",
        })
    }
}

impl std::error::Error for ParseError {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MatchMode {
    Prefix,
    Full,
}

#[derive(Debug)]
struct ParseResult {
    timestamp: i64,
    consumed: usize,
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

struct LocaleData {
    locale: *mut c_void,
    name: Vec<u16>,
    name_empty: bool,
    is_c_locale: bool,
    weekdays: [Vec<u16>; 7],
    abbreviated_weekdays: [Vec<u16>; 7],
    months: [Vec<u16>; 12],
    abbreviated_months: [Vec<u16>; 12],
    am_pm: [Vec<u16>; 2],
}

impl LocaleData {
    fn new(name: &str, user_default: bool) -> Result<Self, ParseError> {
        let name_empty = user_default || name.is_empty();
        let locale_name = if name_empty { wide("") } else { wide(name) };
        // SAFETY: locale_name is NUL-terminated and _wcreate_locale returns a locale or null.
        let locale = unsafe { _wcreate_locale(LC_ALL, locale_name.as_ptr()) };
        if locale.is_null() {
            return Err(ParseError::InvalidLocale);
        }
        let mut data = Self {
            locale,
            name: locale_name,
            name_empty,
            is_c_locale: !user_default && !name.is_empty() && name.eq_ignore_ascii_case("C"),
            weekdays: std::array::from_fn(|_| Vec::new()),
            abbreviated_weekdays: std::array::from_fn(|_| Vec::new()),
            months: std::array::from_fn(|_| Vec::new()),
            abbreviated_months: std::array::from_fn(|_| Vec::new()),
            am_pm: std::array::from_fn(|_| Vec::new()),
        };
        data.load_names();
        Ok(data)
    }

    fn load_names(&mut self) {
        for index in 0..7 {
            let tm = Tm {
                tm_year: 124,
                tm_mon: 0,
                tm_mday: 7 + index as i32,
                tm_wday: index as i32,
                ..Default::default()
            };
            self.weekdays[index] = self.format("%A", &tm);
            self.abbreviated_weekdays[index] = self.format("%a", &tm);
        }
        for index in 0..12 {
            let tm = Tm {
                tm_year: 124,
                tm_mon: index as i32,
                tm_mday: 1,
                ..Default::default()
            };
            self.months[index] = self.format("%B", &tm);
            self.abbreviated_months[index] = self.format("%b", &tm);
        }
        let morning = Tm {
            tm_hour: 1,
            ..Default::default()
        };
        let evening = Tm {
            tm_hour: 13,
            ..Default::default()
        };
        self.am_pm[0] = self.format("%p", &morning);
        self.am_pm[1] = self.format("%p", &evening);
    }

    fn format(&self, format: &str, tm: &Tm) -> Vec<u16> {
        let format = wide(format);
        let mut buffer = [0u16; 256];
        // SAFETY: locale is live and format, tm, and buffer are valid for the synchronous call.
        let len = unsafe {
            _wcsftime_l(
                buffer.as_mut_ptr(),
                buffer.len(),
                format.as_ptr(),
                tm,
                self.locale,
            )
        };
        buffer[..len.min(buffer.len())].to_vec()
    }

    fn is_space(&self, value: u16) -> bool {
        // SAFETY: locale is live and _iswspace_l only classifies the supplied UTF-16 unit.
        unsafe { _iswspace_l(value, self.locale) != 0 }
    }

    fn eq_ignore_case(&self, left: &[u16], right: &[u16]) -> bool {
        if left.len() != right.len() {
            return false;
        }
        if left.is_empty() {
            return true;
        }
        // SAFETY: both slices contain at least left.len() UTF-16 units and locale is live.
        unsafe { _wcsnicmp_l(left.as_ptr(), right.as_ptr(), left.len(), self.locale) == 0 }
    }

    fn locale_name(&self) -> PCWSTR {
        if self.name_empty {
            PCWSTR::null()
        } else {
            PCWSTR(self.name.as_ptr())
        }
    }

    fn locale_info(&self, kind: u32) -> Option<Vec<u16>> {
        let mut buffer = [0u16; 128];
        let name = self.locale_name();
        // SAFETY: name is valid and buffer is writable for the synchronous call.
        let len = unsafe { GetLocaleInfoEx(name, kind, Some(&mut buffer)) };
        if len <= 0 {
            return None;
        }
        let len = len as usize;
        if len <= buffer.len() {
            return Some(buffer[..len - 1].to_vec());
        }
        let mut larger = vec![0u16; len];
        // SAFETY: name is valid and larger is writable for the synchronous call.
        let len = unsafe { GetLocaleInfoEx(name, kind, Some(&mut larger)) };
        (len > 0).then(|| larger[..len as usize - 1].to_vec())
    }

    fn composite_format(&self, directive: char, modifier: Option<char>) -> Vec<u16> {
        if directive == 'r' {
            return utf16("%I:%M:%S %p");
        }
        let long_date = modifier == Some('#');
        if self.is_c_locale {
            match directive {
                'c' => {
                    return utf16(if long_date {
                        "%A, %B %d, %Y, %H:%M:%S"
                    } else {
                        "%a %b %e %H:%M:%S %Y"
                    });
                }
                'x' => {
                    return utf16(if long_date {
                        "%A, %B %d, %Y"
                    } else {
                        "%m/%d/%y"
                    });
                }
                'X' => return utf16("%H:%M:%S"),
                _ => {}
            }
        }
        let kind = if directive == 'X' {
            LOCALE_STIMEFORMAT
        } else if long_date {
            LOCALE_SLONGDATE
        } else {
            LOCALE_SSHORTDATE
        };
        let Some(pattern) = self.locale_info(kind) else {
            return utf16(match directive {
                'c' => "%a %b %e %H:%M:%S %Y",
                'x' => "%m/%d/%y",
                _ => "%H:%M:%S",
            });
        };
        let mut format = convert_windows_format_to_crt_format(&pattern);
        if directive == 'c' {
            let Some(time) = self.locale_info(LOCALE_STIMEFORMAT) else {
                return utf16("%a %b %e %H:%M:%S %Y");
            };
            format.extend(utf16(if long_date { ", " } else { " " }));
            format.extend(convert_windows_format_to_crt_format(&time));
        }
        format
    }
}

impl Drop for LocaleData {
    fn drop(&mut self) {
        if !self.locale.is_null() {
            // SAFETY: locale was created by _wcreate_locale and is freed once here.
            unsafe { _free_locale(self.locale) };
        }
    }
}

fn append_format_literal(result: &mut Vec<u16>, character: u16) {
    if character == b'%' as u16 {
        result.extend([b'%' as u16, b'%' as u16]);
    } else {
        result.push(character);
    }
}

fn convert_windows_format_to_crt_format(format: &[u16]) -> Vec<u16> {
    let mut result = Vec::new();
    let mut quoted = false;
    let mut index = 0;
    while index < format.len() {
        let character = format[index];
        if character == b'\'' as u16 {
            if index + 1 < format.len() && format[index + 1] == character {
                append_format_literal(&mut result, character);
                index += 2;
            } else {
                quoted = !quoted;
                index += 1;
            }
            continue;
        }
        if character == b'\\' as u16 && index + 1 < format.len() {
            append_format_literal(&mut result, format[index + 1]);
            index += 2;
            continue;
        }
        if quoted
            || !matches!(
                character,
                value if value == b'd' as u16
                    || value == b'M' as u16
                    || value == b'y' as u16
                    || value == b'H' as u16
                    || value == b'h' as u16
                    || value == b'm' as u16
                    || value == b's' as u16
                    || value == b't' as u16
                    || value == b'g' as u16
            )
        {
            append_format_literal(&mut result, character);
            index += 1;
            continue;
        }
        let mut count = 1;
        while index + count < format.len() && format[index + count] == character {
            count += 1;
        }
        index += count;
        let replacement = match character {
            value if value == b'd' as u16 => {
                if count >= 4 {
                    "%A"
                } else if count == 3 {
                    "%a"
                } else {
                    "%d"
                }
            }
            value if value == b'M' as u16 => {
                if count >= 4 {
                    "%B"
                } else if count == 3 {
                    "%b"
                } else {
                    "%m"
                }
            }
            value if value == b'y' as u16 => {
                if count <= 2 {
                    "%y"
                } else {
                    "%Y"
                }
            }
            value if value == b'H' as u16 => "%H",
            value if value == b'h' as u16 => "%I",
            value if value == b'm' as u16 => "%M",
            value if value == b's' as u16 => "%S",
            value if value == b't' as u16 => "%p",
            _ => "%EC",
        };
        result.extend(utf16(replacement));
    }
    result
}

fn is_leap_year(year: i32) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in_year(year: i32) -> i32 {
    if is_leap_year(year) { 366 } else { 365 }
}

fn days_in_month(year: i32, month: i32) -> i32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn is_valid_date(year: i32, month: i32, day: i32) -> bool {
    (1601..=9999).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
}

fn date_from_ordinal(year: i32, ordinal: i32) -> Option<(i32, i32, i32)> {
    if ordinal < 1 || ordinal > days_in_year(year) {
        return None;
    }
    let date = NaiveDate::from_yo_opt(year, ordinal as u32)?;
    Some((year, date.month() as i32, date.day() as i32))
}

fn weekday(year: i32, month: i32, day: i32) -> Option<i32> {
    let date = NaiveDate::from_ymd_opt(year, month as u32, day as u32)?;
    Some(date.weekday().num_days_from_sunday() as i32)
}

fn date_from_year_week(
    year: i32,
    week: i32,
    weekday_value: i32,
    monday_first: bool,
) -> Option<(i32, i32, i32)> {
    let first_weekday = weekday(year, 1, 1)?;
    let adjusted_first = if monday_first {
        (first_weekday + 6) % 7
    } else {
        first_weekday
    };
    let adjusted_weekday = if monday_first {
        (weekday_value + 6) % 7
    } else {
        weekday_value
    };
    let first_week_start = (7 - adjusted_first) % 7 + 1;
    let ordinal = if week == 0 {
        adjusted_weekday - adjusted_first + 1
    } else {
        first_week_start + (week - 1) * 7 + adjusted_weekday
    };
    if week == 0 && (ordinal < 1 || ordinal >= first_week_start) {
        return None;
    }
    date_from_ordinal(year, ordinal)
}

fn date_from_iso_week(year: i32, week: i32, iso_weekday: i32) -> Option<(i32, i32, i32)> {
    let january_fourth = NaiveDate::from_ymd_opt(year, 1, 4)?;
    let january_fourth_iso_weekday = i64::from(january_fourth.weekday().number_from_monday());
    let day_offset =
        -(january_fourth_iso_weekday - 1) + i64::from(week - 1) * 7 + i64::from(iso_weekday - 1);
    let result = january_fourth.checked_add_signed(TimeDelta::days(day_offset))?;
    if result.year() < 1601 {
        return None;
    }
    let thursday = result.checked_add_signed(TimeDelta::days(4 - i64::from(iso_weekday)))?;
    if thursday.year() != year {
        return None;
    }
    Some((result.year(), result.month() as i32, result.day() as i32))
}

fn merge_date(resolved: &mut Option<(i32, i32, i32)>, date: (i32, i32, i32)) -> bool {
    if let Some(current) = *resolved
        && current != date
    {
        return false;
    }
    *resolved = Some(date);
    true
}

fn set_field(field: &mut Option<i32>, value: i32) -> bool {
    if let Some(current) = *field
        && current != value
    {
        return false;
    }
    *field = Some(value);
    true
}

fn fixed_utf16(value: &[u16]) -> &[u16] {
    let len = value.iter().position(|&c| c == 0).unwrap_or(value.len());
    &value[..len]
}

fn eq_ignore_case_c(left: &[u16], right: &[u16]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    if left.is_empty() {
        return true;
    }
    // SAFETY: both slices contain at least left.len() UTF-16 units.
    unsafe { _wcsnicmp(left.as_ptr(), right.as_ptr(), left.len()) == 0 }
}

#[derive(Clone, Default)]
struct Fields {
    century: Option<i32>,
    year: Option<i32>,
    year_within_century: Option<i32>,
    month: Option<i32>,
    day: Option<i32>,
    ordinal: Option<i32>,
    weekday: Option<i32>,
    hour24: Option<i32>,
    hour12: Option<i32>,
    minute: Option<i32>,
    second: Option<i32>,
    am_pm: Option<i32>,
    week_u: Option<i32>,
    week_w: Option<i32>,
    iso_year: Option<i32>,
    iso_year_within_century: Option<i32>,
    iso_week: Option<i32>,
    iso_weekday: Option<i32>,
    utc_offset_minutes: Option<i32>,
    named_utc_offset_minutes: Option<i32>,
    alternative_years: Option<Vec<i32>>,
}

struct Parser<'a> {
    value: &'a [u16],
    locale: &'a LocaleData,
    system_locale: &'a LocaleData,
    position: usize,
    error: ParseError,
    fields: Fields,
    native_digits: [u16; 10],
}

impl<'a> Parser<'a> {
    fn run(&mut self, format: &[u16], match_mode: MatchMode) -> Result<ParseResult, ParseError> {
        if !self.parse_format(format, 0) {
            return Err(self.error);
        }
        let parsed_length = self.position;
        if match_mode == MatchMode::Full {
            self.consume_whitespace();
            if self.position != self.value.len() {
                return Err(ParseError::InputMismatch);
            }
        }
        Ok(ParseResult {
            timestamp: self.resolve()?,
            consumed: parsed_length,
        })
    }

    fn invalid_format(&mut self) -> bool {
        self.error = ParseError::InvalidFormat;
        false
    }

    fn mismatch(&mut self) -> bool {
        self.error = ParseError::InputMismatch;
        false
    }

    fn consume_whitespace(&mut self) {
        while self.position < self.value.len() && self.locale.is_space(self.value[self.position]) {
            self.position += 1;
        }
    }

    fn consume_literal(&mut self, character: u16) -> bool {
        if self.position >= self.value.len() || self.value[self.position] != character {
            return self.mismatch();
        }
        self.position += 1;
        true
    }

    fn consume_number(
        &mut self,
        minimum: i32,
        maximum: i32,
        max_digits: usize,
        result: &mut i32,
        alternative: bool,
    ) -> bool {
        self.consume_whitespace();
        let start = self.position;
        let mut value = 0;
        let mut count = 0;
        while self.position < self.value.len() && count < max_digits {
            let character = self.value[self.position];
            let mut digit = None;
            if (b'0' as u16..=b'9' as u16).contains(&character) {
                digit = Some(i32::from(character - b'0' as u16));
            } else if alternative {
                digit = self
                    .native_digits
                    .iter()
                    .position(|&candidate| candidate == character)
                    .map(|index| index as i32);
            }
            let Some(digit) = digit else {
                break;
            };
            value = value * 10 + digit;
            self.position += 1;
            count += 1;
        }
        if self.position == start || value < minimum || value > maximum {
            self.position = start;
            return self.mismatch();
        }
        *result = value;
        true
    }

    fn consume_field(
        &mut self,
        slot: fn(&mut Fields) -> &mut Option<i32>,
        minimum: i32,
        maximum: i32,
        max_digits: usize,
        alternative: bool,
    ) -> bool {
        let mut value = 0;
        if !self.consume_number(minimum, maximum, max_digits, &mut value, alternative) {
            return false;
        }
        if !set_field(slot(&mut self.fields), value) {
            return self.mismatch();
        }
        true
    }

    fn parse_format(&mut self, format: &[u16], depth: usize) -> bool {
        if depth > 8 {
            return self.invalid_format();
        }
        let mut index = 0;
        while index < format.len() {
            let character = format[index];
            if character != b'%' as u16 {
                let is_space = self.locale.is_space(character);
                if is_space {
                    self.consume_whitespace();
                } else if !self.consume_literal(character) {
                    return false;
                }
                index += 1;
                continue;
            }
            index += 1;
            if index >= format.len() {
                return self.invalid_format();
            }
            let mut modifier = None;
            if matches!(format[index], value if value == b'#' as u16 || value == b'E' as u16 || value == b'O' as u16)
            {
                modifier = char::from_u32(u32::from(format[index]));
                index += 1;
                if index >= format.len() {
                    return self.invalid_format();
                }
            }
            let directive = char::from_u32(u32::from(format[index])).unwrap_or('\0');
            if !self.parse_directive(directive, modifier, depth) {
                return false;
            }
            index += 1;
        }
        true
    }

    fn parse_directive(&mut self, directive: char, modifier: Option<char>, depth: usize) -> bool {
        if !is_legal_modifier(directive, modifier) {
            return self.invalid_format();
        }
        let alternative = modifier == Some('O');
        match directive {
            '%' => self.consume_literal(b'%' as u16),
            'a' | 'A' => {
                let locale = self.locale;
                let primary = if directive == 'a' {
                    &locale.abbreviated_weekdays
                } else {
                    &locale.weekdays
                };
                let secondary = if directive == 'a' {
                    &locale.weekdays
                } else {
                    &locale.abbreviated_weekdays
                };
                let Some((position, index)) =
                    match_names(self.value, self.position, locale, primary, secondary)
                else {
                    return self.mismatch();
                };
                self.position = position;
                if !set_field(&mut self.fields.weekday, index as i32) {
                    return self.mismatch();
                }
                true
            }
            'b' | 'B' | 'h' => {
                let locale = self.locale;
                let primary = if directive == 'B' {
                    &locale.months
                } else {
                    &locale.abbreviated_months
                };
                let secondary = if directive == 'B' {
                    &locale.abbreviated_months
                } else {
                    &locale.months
                };
                let Some((position, index)) =
                    match_names(self.value, self.position, locale, primary, secondary)
                else {
                    return self.mismatch();
                };
                self.position = position;
                if !set_field(&mut self.fields.month, index as i32 + 1) {
                    return self.mismatch();
                }
                true
            }
            'c' | 'x' | 'X' => self.parse_composite(directive, modifier, depth),
            'C' => {
                if modifier == Some('E') && self.try_parse_alternative_year('C') {
                    return true;
                }
                self.consume_field(
                    |fields| &mut fields.century,
                    0,
                    99,
                    2,
                    alternative || modifier == Some('E'),
                )
            }
            'd' | 'e' => {
                if directive == 'e'
                    && self.position < self.value.len()
                    && self.value[self.position] == b' ' as u16
                {
                    self.position += 1;
                }
                self.consume_field(|fields| &mut fields.day, 1, 31, 2, alternative)
            }
            'D' => {
                let format = utf16("%m/%d/%y");
                self.parse_format(&format, depth + 1)
            }
            'F' => {
                let format = utf16("%Y-%m-%d");
                self.parse_format(&format, depth + 1)
            }
            'g' => self.consume_field(
                |fields| &mut fields.iso_year_within_century,
                0,
                99,
                2,
                alternative,
            ),
            'G' => self.consume_field(|fields| &mut fields.iso_year, 0, 9999, 4, alternative),
            'H' => self.consume_field(|fields| &mut fields.hour24, 0, 23, 2, alternative),
            'I' => self.consume_field(|fields| &mut fields.hour12, 1, 12, 2, alternative),
            'j' => self.consume_field(|fields| &mut fields.ordinal, 1, 366, 3, alternative),
            'm' => self.consume_field(|fields| &mut fields.month, 1, 12, 2, alternative),
            'M' => self.consume_field(|fields| &mut fields.minute, 0, 59, 2, alternative),
            'n' | 't' => {
                self.consume_whitespace();
                true
            }
            'p' => {
                let locale = self.locale;
                let Some((position, index)) =
                    match_names(self.value, self.position, locale, &locale.am_pm, &[])
                else {
                    return self.mismatch();
                };
                self.position = position;
                if !set_field(&mut self.fields.am_pm, index as i32) {
                    return self.mismatch();
                }
                true
            }
            'r' => self.parse_composite(directive, modifier, depth),
            'R' => {
                let format = utf16("%H:%M");
                self.parse_format(&format, depth + 1)
            }
            'S' => self.consume_field(|fields| &mut fields.second, 0, 59, 2, alternative),
            'T' => {
                let format = utf16("%H:%M:%S");
                self.parse_format(&format, depth + 1)
            }
            'u' => {
                let mut value = 0;
                if !self.consume_number(1, 7, 1, &mut value, alternative) {
                    return false;
                }
                if !set_field(&mut self.fields.iso_weekday, value)
                    || !set_field(&mut self.fields.weekday, value % 7)
                {
                    return self.mismatch();
                }
                true
            }
            'U' => self.consume_field(|fields| &mut fields.week_u, 0, 53, 2, alternative),
            'V' => self.consume_field(|fields| &mut fields.iso_week, 1, 53, 2, alternative),
            'w' => self.consume_field(|fields| &mut fields.weekday, 0, 6, 1, alternative),
            'W' => self.consume_field(|fields| &mut fields.week_w, 0, 53, 2, alternative),
            'y' => {
                if modifier == Some('E')
                    && self.fields.alternative_years.is_some()
                    && self.try_parse_alternative_year('y')
                {
                    return true;
                }
                self.consume_field(
                    |fields| &mut fields.year_within_century,
                    0,
                    99,
                    2,
                    alternative || modifier == Some('E'),
                )
            }
            'Y' => {
                if modifier == Some('E') && self.try_parse_alternative_year('Y') {
                    return true;
                }
                self.consume_field(
                    |fields| &mut fields.year,
                    0,
                    9999,
                    4,
                    alternative || modifier == Some('E'),
                )
            }
            'z' => self.parse_utc_offset(),
            'Z' => self.parse_time_zone_name(),
            _ => self.invalid_format(),
        }
    }

    fn parse_composite(&mut self, directive: char, modifier: Option<char>, depth: usize) -> bool {
        let locale = if modifier == Some('E') {
            self.system_locale
        } else {
            self.locale
        };
        let format = locale.composite_format(directive, modifier);
        if format.is_empty() {
            return false;
        }
        let mut formats = vec![format];
        if directive == 'c' && modifier == Some('#') && locale.is_c_locale {
            formats.push(utf16("%A, %B %d, %Y %H:%M:%S"));
            formats.push(utf16("%A, %B %d, %Y, %I:%M:%S %p"));
            formats.push(utf16("%A, %B %d, %Y %I:%M:%S %p"));
        }
        let start_position = self.position;
        let start_fields = self.fields.clone();
        for candidate in formats {
            self.position = start_position;
            self.fields = start_fields.clone();
            if self.parse_format(&candidate, depth + 1) {
                return true;
            }
        }
        self.position = start_position;
        self.fields = start_fields;
        false
    }

    fn try_parse_alternative_year(&mut self, directive: char) -> bool {
        let pattern = match directive {
            'C' => "gg",
            'y' => "yy",
            _ => "gg y",
        };
        let pattern = wide(pattern);
        let mut best_length = 0;
        let mut matching_years = Vec::new();
        for year in 1601..=9999 {
            for month in [1, 7] {
                let time = SYSTEMTIME {
                    wYear: year as u16,
                    wMonth: month,
                    wDay: 1,
                    ..Default::default()
                };
                let mut buffer = [0u16; 128];
                // SAFETY: time and buffer are valid for the synchronous call.
                let length = unsafe {
                    GetDateFormatEx(
                        PCWSTR::null(),
                        DATE_USE_ALT_CALENDAR,
                        Some(&time as *const SYSTEMTIME),
                        PCWSTR(pattern.as_ptr()),
                        Some(&mut buffer),
                        PCWSTR::null(),
                    )
                };
                if length <= 1 {
                    continue;
                }
                let token_length = length as usize - 1;
                let remaining = self.value.len().saturating_sub(self.position);
                if token_length < best_length || token_length > remaining {
                    continue;
                }
                if !eq_ignore_case_c(
                    &self.value[self.position..self.position + token_length],
                    &buffer[..token_length],
                ) {
                    continue;
                }
                if token_length > best_length {
                    best_length = token_length;
                    matching_years.clear();
                }
                matching_years.push(year);
            }
        }
        if matching_years.is_empty() {
            return false;
        }
        matching_years.sort_unstable();
        matching_years.dedup();
        if let Some(existing) = &self.fields.alternative_years {
            let intersection: Vec<i32> = existing
                .iter()
                .copied()
                .filter(|year| matching_years.binary_search(year).is_ok())
                .collect();
            if intersection.is_empty() {
                return self.mismatch();
            }
            self.fields.alternative_years = Some(intersection);
        } else {
            self.fields.alternative_years = Some(matching_years);
        }
        self.position += best_length;
        true
    }

    fn parse_utc_offset(&mut self) -> bool {
        if self.position >= self.value.len()
            || (self.value[self.position] != b'+' as u16
                && self.value[self.position] != b'-' as u16)
        {
            return self.mismatch();
        }
        let negative = self.value[self.position] == b'-' as u16;
        self.position += 1;
        if self.value.len() - self.position < 4 {
            return self.mismatch();
        }
        for index in 0..4 {
            let character = self.value[self.position + index];
            if !(b'0' as u16..=b'9' as u16).contains(&character) {
                return self.mismatch();
            }
        }
        let hours = i32::from(self.value[self.position] - b'0' as u16) * 10
            + i32::from(self.value[self.position + 1] - b'0' as u16);
        let minutes = i32::from(self.value[self.position + 2] - b'0' as u16) * 10
            + i32::from(self.value[self.position + 3] - b'0' as u16);
        if hours > 23 || minutes > 59 {
            return self.mismatch();
        }
        self.position += 4;
        let offset = (hours * 60 + minutes) * if negative { -1 } else { 1 };
        if !set_field(&mut self.fields.utc_offset_minutes, offset) {
            return self.mismatch();
        }
        true
    }

    fn parse_time_zone_name(&mut self) -> bool {
        let mut zone = TIME_ZONE_INFORMATION::default();
        // SAFETY: GetTimeZoneInformation writes into the local TIME_ZONE_INFORMATION.
        unsafe { GetTimeZoneInformation(&mut zone) };
        let standard = fixed_utf16(&zone.StandardName);
        let daylight = fixed_utf16(&zone.DaylightName);
        let utc = utf16("UTC");
        let gmt = utf16("GMT");
        let candidates = [
            (standard, -(zone.Bias + zone.StandardBias)),
            (daylight, -(zone.Bias + zone.DaylightBias)),
            (&utc[..], 0),
            (&gmt[..], 0),
        ];
        let mut best_length = 0;
        let mut best_offset = 0;
        for (name, offset) in candidates {
            let length = name.len();
            let remaining = self.value.len().saturating_sub(self.position);
            if length <= best_length || length > remaining {
                continue;
            }
            if eq_ignore_case_c(&self.value[self.position..self.position + length], name) {
                best_length = length;
                best_offset = offset;
            }
        }
        if best_length == 0 {
            self.error = ParseError::InvalidTimeZone;
            return false;
        }
        self.position += best_length;
        if !set_field(&mut self.fields.named_utc_offset_minutes, best_offset) {
            return self.mismatch();
        }
        true
    }

    fn resolve_year(&self) -> i32 {
        let mut year = 1900;
        let has_regular_year = self.fields.year.is_some()
            || self.fields.century.is_some()
            || self.fields.year_within_century.is_some();
        if let Some(value) = self.fields.year {
            year = value;
        } else if let Some(century) = self.fields.century {
            year = century * 100 + self.fields.year_within_century.unwrap_or(0);
        } else if let Some(value) = self.fields.year_within_century {
            year = if value <= 68 {
                2000 + value
            } else {
                1900 + value
            };
        }
        if let Some(years) = &self.fields.alternative_years {
            if has_regular_year {
                return if years.binary_search(&year).is_ok() {
                    year
                } else {
                    0
                };
            }
            if years.binary_search(&1900).is_ok() {
                return 1900;
            }
            return years.first().copied().unwrap_or(0);
        }
        year
    }

    fn resolve_iso_year(&self, calendar_year: i32) -> i32 {
        if let Some(year) = self.fields.iso_year {
            return year;
        }
        if let Some(value) = self.fields.iso_year_within_century {
            return if value <= 68 {
                2000 + value
            } else {
                1900 + value
            };
        }
        calendar_year
    }

    fn resolve_date(&self, year: i32) -> Result<(i32, i32, i32), ParseError> {
        if let (Some(full), Some(century)) = (self.fields.year, self.fields.century)
            && full / 100 != century
        {
            return Err(ParseError::InvalidDate);
        }
        if let (Some(full), Some(two_digit)) = (self.fields.year, self.fields.year_within_century)
            && full % 100 != two_digit
        {
            return Err(ParseError::InvalidDate);
        }
        if let (Some(full), Some(two_digit)) =
            (self.fields.iso_year, self.fields.iso_year_within_century)
            && full % 100 != two_digit
        {
            return Err(ParseError::InvalidDate);
        }
        let mut resolved = None;
        if self.fields.month.is_some() || self.fields.day.is_some() {
            let month = self.fields.month.unwrap_or(1);
            let day = self.fields.day.unwrap_or(1);
            if !is_valid_date(year, month, day) || !merge_date(&mut resolved, (year, month, day)) {
                return Err(ParseError::InvalidDate);
            }
        }
        if let Some(ordinal) = self.fields.ordinal {
            let Some(date) = date_from_ordinal(year, ordinal) else {
                return Err(ParseError::InvalidDate);
            };
            if !merge_date(&mut resolved, date) {
                return Err(ParseError::InvalidDate);
            }
        }
        if self.fields.week_u.is_some() || self.fields.week_w.is_some() {
            if self.fields.week_u.is_some() && self.fields.week_w.is_some() {
                return Err(ParseError::InvalidDate);
            }
            let monday_first = self.fields.week_w.is_some();
            let week = if monday_first {
                self.fields.week_w.unwrap_or(0)
            } else {
                self.fields.week_u.unwrap_or(0)
            };
            let weekday_value = self
                .fields
                .weekday
                .unwrap_or(if monday_first { 1 } else { 0 });
            let Some(date) = date_from_year_week(year, week, weekday_value, monday_first) else {
                return Err(ParseError::InvalidDate);
            };
            if !merge_date(&mut resolved, date) {
                return Err(ParseError::InvalidDate);
            }
        }
        if self.fields.iso_week.is_some()
            || self.fields.iso_year.is_some()
            || self.fields.iso_year_within_century.is_some()
        {
            let iso_year = self.resolve_iso_year(year);
            let iso_week = self.fields.iso_week.unwrap_or(1);
            let iso_weekday = self.fields.iso_weekday.unwrap_or(1);
            let Some(date) = date_from_iso_week(iso_year, iso_week, iso_weekday) else {
                return Err(ParseError::InvalidDate);
            };
            if (self.fields.year.is_some()
                || self.fields.century.is_some()
                || self.fields.year_within_century.is_some())
                && date.0 != year
            {
                return Err(ParseError::InvalidDate);
            }
            if !merge_date(&mut resolved, date) {
                return Err(ParseError::InvalidDate);
            }
        }
        let result = resolved.unwrap_or((year, 1, 1));
        if resolved.is_some()
            && let Some(expected) = self.fields.weekday
            && weekday(result.0, result.1, result.2) != Some(expected)
        {
            return Err(ParseError::InvalidDate);
        }
        Ok(result)
    }

    fn resolve_time(&self, date: (i32, i32, i32)) -> Result<i64, ParseError> {
        let mut hour = self.fields.hour24.unwrap_or(0);
        if let Some(hour12) = self.fields.hour12 {
            let converted = hour12 % 12
                + if self.fields.am_pm.unwrap_or(0) == 1 {
                    12
                } else {
                    0
                };
            if self.fields.hour24.is_some_and(|value| value != converted) {
                return Err(ParseError::InvalidDate);
            }
            hour = converted;
        } else if self.fields.am_pm.is_some() {
            return Err(ParseError::InvalidDate);
        }
        let date = NaiveDate::from_ymd_opt(date.0, date.1 as u32, date.2 as u32)
            .ok_or(ParseError::InvalidDate)?;
        let time = date
            .and_hms_opt(
                hour as u32,
                self.fields.minute.unwrap_or(0) as u32,
                self.fields.second.unwrap_or(0) as u32,
            )
            .ok_or(ParseError::InvalidDate)?;
        time.and_utc()
            .timestamp()
            .checked_add(WINDOWS_EPOCH_OFFSET)
            .ok_or(ParseError::InvalidDate)
    }

    fn apply_utc_offset(&self, timestamp: i64) -> Result<i64, ParseError> {
        if let (Some(offset), Some(named)) = (
            self.fields.utc_offset_minutes,
            self.fields.named_utc_offset_minutes,
        ) && offset != named
        {
            return Err(ParseError::InvalidTimeZone);
        }
        let offset = self
            .fields
            .utc_offset_minutes
            .or(self.fields.named_utc_offset_minutes);
        if let Some(offset) = offset {
            let adjustment = i64::from(offset) * 60;
            if adjustment > 0 && timestamp < adjustment {
                return Err(ParseError::InvalidDate);
            }
            return timestamp
                .checked_sub(adjustment)
                .ok_or(ParseError::InvalidDate);
        }
        Ok(timestamp)
    }

    fn resolve(&self) -> Result<i64, ParseError> {
        let year = self.resolve_year();
        if !(1601..=9999).contains(&year) {
            return Err(ParseError::InvalidDate);
        }
        let date = self.resolve_date(year)?;
        let timestamp = self.resolve_time(date)?;
        self.apply_utc_offset(timestamp)
    }
}

fn is_legal_modifier(directive: char, modifier: Option<char>) -> bool {
    let Some(modifier) = modifier else {
        return true;
    };
    match modifier {
        '#' => "cdHIjmMSUwWxyY".contains(directive),
        'E' => "cCxXyY".contains(directive),
        'O' => "deHImMSuUVwWy".contains(directive),
        _ => false,
    }
}

fn match_names(
    value: &[u16],
    position: usize,
    locale: &LocaleData,
    primary: &[Vec<u16>],
    secondary: &[Vec<u16>],
) -> Option<(usize, usize)> {
    let mut best_length = 0;
    let mut best_index = None;
    for names in [primary, secondary] {
        for (index, name) in names.iter().enumerate() {
            if name.len() <= best_length || name.len() > value.len().saturating_sub(position) {
                continue;
            }
            if locale.eq_ignore_case(&value[position..position + name.len()], name) {
                best_length = name.len();
                best_index = Some(index);
            }
        }
    }
    best_index.map(|index| (position + best_length, index))
}

fn native_digits() -> [u16; 10] {
    let mut buffer = [0u16; 32];
    // SAFETY: null selects the user locale and buffer is writable for the synchronous call.
    let length =
        unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_SNATIVEDIGITS, Some(&mut buffer)) };
    let mut digits = [0u16; 10];
    if length == 11 && buffer[..10].iter().all(|&digit| digit != 0) {
        digits.copy_from_slice(&buffer[..10]);
    } else {
        for (index, digit) in digits.iter_mut().enumerate() {
            *digit = b'0' as u16 + index as u16;
        }
    }
    digits
}

fn parse_with_mode(
    value: &str,
    format: &str,
    locale: &str,
    match_mode: MatchMode,
) -> Result<ParseResult, ParseError> {
    let user_default = locale.is_empty() || locale.eq_ignore_ascii_case("local");
    let selected = LocaleData::new(locale, user_default)?;
    let system = LocaleData::new("", true)?;
    let value = utf16(value);
    let format = utf16(format);
    let mut parser = Parser {
        value: &value,
        locale: &selected,
        system_locale: &system,
        position: 0,
        error: ParseError::InputMismatch,
        fields: Fields::default(),
        native_digits: native_digits(),
    };
    parser.run(&format, match_mode)
}

pub(super) fn parse(value: &str, format: &str, locale: &str) -> Result<i64, ParseError> {
    let result = parse_with_mode(value, format, locale, MatchMode::Prefix)?;
    let _ = result.consumed;
    Ok(result.timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    fn parsed(value: &str, format: &str, locale: &str) -> (i32, u32, u32, u32, u32, u32) {
        let timestamp = parse_with_mode(value, format, locale, MatchMode::Full)
            .unwrap()
            .timestamp;
        let unix = timestamp - WINDOWS_EPOCH_OFFSET;
        let date = chrono::DateTime::from_timestamp(unix, 0)
            .unwrap()
            .naive_utc();
        (
            date.year(),
            date.month(),
            date.day(),
            date.hour(),
            date.minute(),
            date.second(),
        )
    }

    fn assert_date(value: &str, format: &str, locale: &str, year: i32, month: u32, day: u32) {
        let actual = parsed(value, format, locale);
        assert_eq!((actual.0, actual.1, actual.2), (year, month, day));
    }

    fn assert_time(value: &str, format: &str, locale: &str, hour: u32, minute: u32, second: u32) {
        let actual = parsed(value, format, locale);
        assert_eq!((actual.3, actual.4, actual.5), (hour, minute, second));
    }

    fn assert_error(value: &str, format: &str, locale: &str, error: ParseError) {
        assert_eq!(
            parse_with_mode(value, format, locale, MatchMode::Full).unwrap_err(),
            error
        );
    }

    #[test]
    fn parses_calendar_aliases_years_and_ordinals() {
        assert_date("2015-12-26", "%Y-%m-%d", "C", 2015, 12, 26);
        assert_date("12/26/15", "%D", "C", 2015, 12, 26);
        assert_date("2015-12-26", "%F", "C", 2015, 12, 26);
        assert_date("20 15-12-26", "%C %y-%m-%d", "C", 2015, 12, 26);
        assert_date("15 20-12-26", "%y %C-%m-%d", "C", 2015, 12, 26);
        assert_date("68-01-01", "%y-%m-%d", "C", 2068, 1, 1);
        assert_date("69-01-01", "%y-%m-%d", "C", 1969, 1, 1);
        assert_date("2024 060", "%Y %j", "C", 2024, 2, 29);
        assert_date("2023 365", "%Y %j", "C", 2023, 12, 31);
        assert_error("2023 366", "%Y %j", "C", ParseError::InvalidDate);
    }

    #[test]
    fn parses_iso_and_week_dates() {
        assert_date("2015-W53-7", "%G-W%V-%u", "C", 2016, 1, 3);
        assert_date("2016-W01-1", "%G-W%V-%u", "C", 2016, 1, 4);
        assert_date("15-W53-7", "%g-W%V-%u", "C", 2016, 1, 3);
        assert_date("2016", "%G", "C", 2016, 1, 4);
        assert_date("2016-W01", "%G-W%V", "C", 2016, 1, 4);
        assert_date("2023 01 0", "%Y %U %w", "C", 2023, 1, 1);
        assert_date("2023 01 1", "%Y %W %w", "C", 2023, 1, 2);
        assert_date("2022 00 6", "%Y %U %w", "C", 2022, 1, 1);
        assert_error("2014-W53-1", "%G-W%V-%u", "C", ParseError::InvalidDate);
        assert_error("2022 00 0", "%Y %U %w", "C", ParseError::InvalidDate);
    }

    #[test]
    fn validates_conflicting_and_repeated_fields() {
        assert_error(
            "2024-02-29 061",
            "%Y-%m-%d %j",
            "C",
            ParseError::InvalidDate,
        );
        assert_date("2024-02-29 060", "%Y-%m-%d %j", "C", 2024, 2, 29);
        assert_date("Saturday 2015-12-26", "%A %Y-%m-%d", "C", 2015, 12, 26);
        assert_error(
            "Monday 2015-12-26",
            "%A %Y-%m-%d",
            "C",
            ParseError::InvalidDate,
        );
        assert_date("2024 2024-02-09", "%Y %Y-%m-%d", "C", 2024, 2, 9);
        assert_error(
            "2023 2024-02-09",
            "%Y %Y-%m-%d",
            "C",
            ParseError::InputMismatch,
        );
    }

    #[test]
    fn parses_localized_names_and_composites() {
        assert_date(
            "Samstag, 26. Dezember 2015",
            "%A, %d. %B %Y",
            "de-DE",
            2015,
            12,
            26,
        );
        assert_date("02/09/24", "%x", "C", 2024, 2, 9);
        assert_date("09.02.2024", "%x", "de-DE", 2024, 2, 9);
        assert_time("13:04:05", "%X", "C", 13, 4, 5);
        assert_time("13:04:05", "%X", "de-DE", 13, 4, 5);
        assert_time("1:04:05 PM", "%r", "C", 13, 4, 5);
        assert_date("Friday, February 9, 2024 13:04:05", "%#c", "C", 2024, 2, 9);
    }

    #[test]
    fn parses_twelve_hour_and_modifiers() {
        assert_time("12:05:09 AM", "%I:%M:%S %p", "C", 0, 5, 9);
        assert_time("12:05:09 PM", "%I:%M:%S %p", "C", 12, 5, 9);
        assert_time("PM 1:05:09", "%p %I:%M:%S", "C", 13, 5, 9);
        assert_error("PM", "%p", "C", ParseError::InvalidDate);
        assert_error("13 1 AM", "%H %I %p", "C", ParseError::InvalidDate);
        assert_date("2024-2-9", "%#Y-%#m-%#d", "C", 2024, 2, 9);
        assert_date("20 24-02-09", "%EC %Ey-%Om-%Od", "C", 2024, 2, 9);
        assert_time("3:4:5", "%OH:%OM:%OS", "C", 3, 4, 5);
        assert_date("24-2- 9", "%Oy-%Om-%Oe", "C", 2024, 2, 9);
        assert_time("1 PM", "%#I %p", "C", 13, 0, 0);
        assert_date("2024-02- 9", "%Y-%m-%e", "C", 2024, 2, 9);
    }

    #[test]
    fn handles_whitespace_literals_and_prefix_mode() {
        assert_date("2024\r\n\t02 09", "%Y%n%m%t%d", "C", 2024, 2, 9);
        assert_date(" \t2024- \r\n02- 09", "%Y-%m-%d", "C", 2024, 2, 9);
        assert_error("T2024", "t%Y", "C", ParseError::InputMismatch);
        assert_date("", " \t\r\n", "C", 1900, 1, 1);
        assert_date("2024%02%09", "%Y%%%m%%%d", "C", 2024, 2, 9);
        let prefix = parse_with_mode("2024-02-09 trailing", "%F", "C", MatchMode::Prefix).unwrap();
        assert_eq!(prefix.consumed, 10);
        assert_error("2024-02-09 trailing", "%F", "C", ParseError::InputMismatch);
    }

    #[test]
    fn converts_offsets_and_names_to_utc() {
        assert_eq!(
            parsed("2024-01-01 01:30 +0200", "%F %R %z", "C"),
            (2023, 12, 31, 23, 30, 0)
        );
        assert_eq!(
            parsed("2024-01-01 22:30 -0500", "%F %R %z", "C"),
            (2024, 1, 2, 3, 30, 0)
        );
        assert_eq!(
            parsed("2024-01-01 22:30 UTC", "%F %R %Z", "C"),
            (2024, 1, 1, 22, 30, 0)
        );
        assert_error(
            "2024-01-01 Nowhere Time",
            "%F %Z",
            "C",
            ParseError::InvalidTimeZone,
        );
        assert_error("2024-01-01 +2460", "%F %z", "C", ParseError::InputMismatch);
        assert_error("2024-01-01 +010", "%F %z", "C", ParseError::InputMismatch);
    }

    #[test]
    fn rejects_invalid_values_formats_and_locales() {
        assert_error("2024-13-01", "%F", "C", ParseError::InputMismatch);
        assert_error("24:00:00", "%T", "C", ParseError::InputMismatch);
        assert_error("23:60:00", "%T", "C", ParseError::InputMismatch);
        assert_error("23:59:60", "%T", "C", ParseError::InputMismatch);
        assert_error("60", "%S", "C", ParseError::InputMismatch);
        assert_error("2023-02-29", "%F", "C", ParseError::InvalidDate);
        assert_error("2024-04-31", "%F", "C", ParseError::InvalidDate);
        assert_error("2024", "%Q", "C", ParseError::InvalidFormat);
        assert_error("2024", "%Ed", "C", ParseError::InvalidFormat);
        assert_error("2024", "%#B", "C", ParseError::InvalidFormat);
        assert_error("2024", "%QY", "C", ParseError::InvalidFormat);
        assert_error("December", "%OB", "C", ParseError::InvalidFormat);
        assert_error("2024", "%Y", "@", ParseError::InvalidLocale);
    }

    #[test]
    fn defaults_missing_components_and_accepts_legacy_locale() {
        assert_eq!(parsed("03:04:05", "%T", "C"), (1900, 1, 1, 3, 4, 5));
        assert_date("12/26/15", "%x", "English_United States.1252", 2015, 12, 26);
    }
}
