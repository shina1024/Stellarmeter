use crate::ini::Options;
use anyhow::{Result, ensure};
use windows::{
    Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_STHOUSAND},
    core::PCWSTR,
};

const ERANGE: i32 = 34;

pub struct Text {
    pub value: String,
    pub number: f64,
}

impl Text {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let value = opts.get("string").cloned().unwrap_or_default();
        let number = NumberFormat::parse(opts, source)?.convert(&value);
        Ok(Self { value, number })
    }
}

pub(super) enum NumberFormat {
    Default,
    Locale { decimal: String, group: String },
}

impl NumberFormat {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let mode = opts
            .get("numberconversionformat")
            .map_or("", String::as_str);
        match mode.to_ascii_lowercase().as_str() {
            "" | "default" => Ok(Self::Default),
            "locale" => Ok(Self::Locale {
                decimal: separator(LOCALE_SDECIMAL)?,
                group: separator(LOCALE_STHOUSAND)?,
            }),
            _ => {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!("Measure: Invalid NumberConversionFormat={mode}"),
                );
                Ok(Self::Default)
            }
        }
    }

    pub fn convert(&self, value: &str) -> f64 {
        match self {
            Self::Default => prefix(value),
            Self::Locale { decimal, group } => localized(value, decimal, group),
        }
    }
}

unsafe extern "C" {
    fn wcstod(s: *const u16, end: *mut *const u16) -> f64;
    fn wcstol(s: *const u16, end: *mut *const u16, base: i32) -> i32;
    fn wcstoul(s: *const u16, end: *mut *const u16, base: i32) -> u32;
    fn _errno() -> *mut i32;
}

fn separator(kind: u32) -> Result<String> {
    let mut buffer = [0u16; 16];
    // SAFETY: null selects the user locale, and the Win32 binding supplies the output slice length.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
    ensure!(len > 0, "cannot read number separators");
    Ok(String::from_utf16(&buffer[..len as usize - 1])?)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn wide_to_number(text: &[u16]) -> f64 {
    // SAFETY: text is NUL-terminated and wcstod does not retain the pointer.
    unsafe { wcstod(text.as_ptr(), std::ptr::null_mut()) }
}

pub(crate) fn whole_number(value: &str) -> Option<f64> {
    let text = wide(value);
    let mut end: *const u16 = std::ptr::null();
    // SAFETY: text is NUL-terminated and errno is a valid thread-local pointer.
    unsafe {
        *_errno() = 0;
        let number = wcstod(text.as_ptr(), &mut end);
        if *_errno() == ERANGE || end.is_null() {
            return None;
        }
        let consumed = end.offset_from(text.as_ptr()) as usize;
        (consumed == text.len() - 1).then_some(number)
    }
}

fn is_space_like(character: u16) -> bool {
    matches!(character, 0x20 | 0x00A0 | 0x202F)
}

fn matches_separator(text: &[u16], separator: &[u16]) -> bool {
    !separator.is_empty()
        && text.len() >= separator.len()
        && text
            .iter()
            .zip(separator)
            .all(|(left, right)| left == right || (is_space_like(*left) && is_space_like(*right)))
}

fn localized(value: &str, decimal: &str, group: &str) -> f64 {
    let text: Vec<u16> = value.encode_utf16().collect();
    let decimal: Vec<u16> = decimal.encode_utf16().collect();
    let group: Vec<u16> = group.encode_utf16().collect();
    let mut buffer: Vec<u16> = Vec::with_capacity(64);
    let mut index = 0;
    while index < text.len() && buffer.len() < 63 {
        if matches_separator(&text[index..], &decimal) {
            buffer.push(b'.' as u16);
            index += decimal.len();
        } else if matches_separator(&text[index..], &group) {
            index += group.len();
        } else {
            buffer.push(text[index]);
            index += 1;
        }
    }
    buffer.push(0);
    wide_to_number(&buffer)
}

pub(crate) fn prefix(value: &str) -> f64 {
    wide_to_number(&wide(value))
}

pub(crate) fn read_float_value(value: &str) -> Option<f64> {
    if value.is_empty() {
        return None;
    }
    if value.starts_with('(') {
        return crate::formula::number(value).ok();
    }
    let text = wide(value);
    // SAFETY: text is NUL-terminated and errno is a valid thread-local pointer.
    unsafe {
        *_errno() = 0;
        let number = wcstod(text.as_ptr(), std::ptr::null_mut());
        (*_errno() != ERANGE).then_some(number)
    }
}

pub(crate) fn read_float(value: &str, default: f64) -> f64 {
    read_float_value(value).unwrap_or(default)
}

pub(crate) fn read_int(value: &str, default: i32) -> i32 {
    if value.is_empty() {
        return default;
    }
    if value.starts_with('(') {
        return crate::formula::number(value).map_or(default, double_to_i32);
    }
    let text = wide(value);
    // SAFETY: text is NUL-terminated and errno is a valid thread-local pointer.
    unsafe {
        *_errno() = 0;
        let number = wcstol(text.as_ptr(), std::ptr::null_mut(), 10);
        if *_errno() != ERANGE {
            return number;
        }
    }
    default
}

pub(crate) fn parse_int(value: &str, default: i32) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    if value.is_empty() {
        return default;
    }
    if value.starts_with('(') {
        return crate::formula::number(value).map_or(default, double_to_i32);
    }
    let text = wide(value);
    // SAFETY: text is NUL-terminated and end points to a valid output pointer.
    unsafe {
        *_errno() = 0;
        let mut end = std::ptr::null();
        let number = wcstol(text.as_ptr(), &mut end, 10);
        if end != text.as_ptr() && *_errno() != ERANGE {
            return number;
        }
    }
    default
}

pub(crate) fn parse_float(value: &str, default: f64) -> f64 {
    let value = value.trim_start_matches([' ', '\t', '\r', '\n']);
    if value.is_empty() {
        return default;
    }
    if value.starts_with('(') {
        return crate::formula::number(value).unwrap_or(default);
    }
    let text = wide(value);
    // SAFETY: text is NUL-terminated and end points to a valid output pointer.
    unsafe {
        *_errno() = 0;
        let mut end = std::ptr::null();
        let number = wcstod(text.as_ptr(), &mut end);
        if end != text.as_ptr() && *_errno() != ERANGE {
            return number;
        }
    }
    default
}

pub(crate) fn read_int_prefix(value: &str) -> i32 {
    let text = wide(value);
    // SAFETY: text is NUL-terminated and wcstol accepts a null end pointer.
    unsafe { wcstol(text.as_ptr(), std::ptr::null_mut(), 10) }
}

pub(crate) fn read_int_from_float(value: &str, default: i32) -> i32 {
    double_to_i32(read_float(value, f64::from(default)))
}

pub(crate) fn double_to_i32(value: f64) -> i32 {
    if value.is_finite() && value >= f64::from(i32::MIN) && value < 2_147_483_648. {
        value as i32
    } else {
        i32::MIN
    }
}

pub(crate) fn read_uint(value: &str, default: u32) -> u32 {
    if value.is_empty() {
        return default;
    }
    if value.starts_with('(') {
        return crate::formula::number(value)
            .map_or(default, |value| crate::formula::truncate_i64(value) as u32);
    }
    let text = wide(value);
    // SAFETY: text is NUL-terminated and errno is a valid thread-local pointer.
    unsafe {
        *_errno() = 0;
        let number = wcstoul(text.as_ptr(), std::ptr::null_mut(), 10);
        if *_errno() != ERANGE {
            return number;
        }
    }
    default
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_prefix_keeps_units_and_invalid_exponents_out() {
        assert_eq!(prefix(" -2.75e2 ms"), -275.);
        assert_eq!(prefix("3.4e+v"), 3.4);
        assert_eq!(prefix("+.3℃"), 0.3);
        assert_eq!(prefix("(1+2)"), 0.);
        assert_eq!(prefix("夕方"), 0.);
        assert_eq!(localized("1.234,56 €", ",", "."), 1234.56);
        assert_eq!(prefix("0x10"), 16.);
        assert_eq!(prefix("0x1.8p1"), 3.);
        assert_eq!(prefix("1e400"), f64::INFINITY);
        assert_eq!(prefix("-infinity"), f64::NEG_INFINITY);
        assert!(prefix("nan").is_nan());
        let long = format!("{}5", "0".repeat(70));
        assert_eq!(prefix(&long), 5.);
        assert_eq!(localized(&long, ".", ","), 0.);
        assert_eq!(localized("1,234.5", ".", ","), 1234.5);
        assert_eq!(localized("1\u{00A0}234.5", ".", "\u{202F}"), 1234.5);
    }

    #[test]
    fn float_reading_matches_rainmeter_defaults_and_formulas() {
        assert_eq!(read_float("", 7.), 7.);
        assert_eq!(read_float("abc", 7.), 0.);
        assert_eq!(read_float("1e400", 7.), 7.);
        assert_eq!(read_float("2.5 ms", 7.), 2.5);
        assert_eq!(read_float("0x10", 7.), 16.);
        assert_eq!(read_float("(1+2)", 7.), 3.);
        assert_eq!(read_float("(1+", 7.), 7.);
    }

    #[test]
    fn unsigned_reading_matches_rainmeter_wrapping_and_overflow() {
        assert_eq!(read_uint("", 7), 7);
        assert_eq!(read_uint("abc", 7), 0);
        assert_eq!(read_uint("-1", 7), u32::MAX);
        assert_eq!(read_uint("4294967296", 7), 7);
        assert_eq!(read_uint("(2.9)", 7), 2);
        assert_eq!(read_uint("(-1)", 7), u32::MAX);
        assert_eq!(read_uint("(1+", 7), 7);
    }

    #[test]
    fn signed_reading_matches_rainmeter_defaults_and_formulas() {
        assert_eq!(read_int("", 7), 7);
        assert_eq!(read_int("abc", 7), 0);
        assert_eq!(read_int("3.9", 7), 3);
        assert_eq!(read_int(" -3.9 ms", 7), -3);
        assert_eq!(read_int("12abc", 7), 12);
        assert_eq!(read_int("2147483647", 7), i32::MAX);
        assert_eq!(read_int("-2147483648", 7), i32::MIN);
        assert_eq!(read_int("2147483648", 7), 7);
        assert_eq!(read_int("(-3.9)", 7), -3);
        assert_eq!(read_int("(1+", 7), 7);
    }

    #[test]
    fn integer_prefix_reading_matches_wcstol_without_formulas() {
        assert_eq!(read_int_prefix(""), 0);
        assert_eq!(read_int_prefix("abc"), 0);
        assert_eq!(read_int_prefix("12abc"), 12);
        assert_eq!(read_int_prefix(" -3.9"), -3);
        assert_eq!(read_int_prefix("(1+1)"), 0);
        assert_eq!(read_int_prefix("2147483648"), i32::MAX);
        assert_eq!(read_int_prefix("-2147483649"), i32::MIN);
    }

    #[test]
    fn parse_int_matches_rainmeter_parse_int_defaults() {
        assert_eq!(parse_int("", 7), 7);
        assert_eq!(parse_int("   ", 7), 7);
        assert_eq!(parse_int("abc", 7), 7);
        assert_eq!(parse_int("12abc", 7), 12);
        assert_eq!(parse_int(" -3.9", 7), -3);
        assert_eq!(parse_int("(1+1)", 7), 2);
        assert_eq!(parse_int("  (1+1)", 7), 2);
        assert_eq!(parse_int("(1+", 7), 7);
        assert_eq!(parse_int("2147483648", 7), 7);
    }

    #[test]
    fn parse_float_matches_rainmeter_parse_double_defaults() {
        assert_eq!(parse_float("", 7.), 7.);
        assert_eq!(parse_float("   ", 7.), 7.);
        assert_eq!(parse_float("abc", 7.), 7.);
        assert_eq!(parse_float("2.5 ms", 7.), 2.5);
        assert_eq!(parse_float("  -3.9", 7.), -3.9);
        assert_eq!(parse_float("(1+2)", 7.), 3.);
        assert_eq!(parse_float("  (1+2)", 7.), 3.);
        assert_eq!(parse_float("(1+", 7.), 7.);
        assert_eq!(parse_float("1e400", 7.), 7.);
    }

    #[test]
    fn plugin_api_integer_reads_match_read_float_truncation() {
        assert_eq!(read_int_from_float("", 7), 7);
        assert_eq!(read_int_from_float("abc", 7), 0);
        assert_eq!(read_int_from_float("2abc", 7), 2);
        assert_eq!(read_int_from_float(" (1+1)", 7), 0);
        assert_eq!(read_int_from_float("(1+1)", 7), 2);
        assert_eq!(read_int_from_float("(1+", 7), 7);
        assert_eq!(read_int_from_float("2147483648", 7), i32::MIN);
    }
}
