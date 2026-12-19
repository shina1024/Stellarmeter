use crate::ini::Options;
use anyhow::{Result, bail, ensure};
use windows::{
    Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_STHOUSAND},
    core::PCWSTR,
};

pub struct Text {
    pub value: String,
    pub number: f64,
}

impl Text {
    pub fn parse(opts: &Options) -> Result<Self> {
        let value = opts.get("string").cloned().unwrap_or_default();
        let number = NumberFormat::parse(opts)?.convert(&value);
        Ok(Self { value, number })
    }
}

pub(super) enum NumberFormat {
    Default,
    Locale { decimal: String, group: String },
}

impl NumberFormat {
    pub fn parse(opts: &Options) -> Result<Self> {
        let mode = opts
            .get("numberconversionformat")
            .map_or("default", String::as_str);
        match mode.to_ascii_lowercase().as_str() {
            "default" => Ok(Self::Default),
            "locale" => Ok(Self::Locale {
                decimal: separator(LOCALE_SDECIMAL)?,
                group: separator(LOCALE_STHOUSAND)?,
            }),
            _ => bail!("invalid NumberConversionFormat {mode}"),
        }
    }

    pub fn convert(&self, value: &str) -> f64 {
        match self {
            Self::Default => prefix(value),
            Self::Locale { decimal, group } => localized(value, decimal, group),
        }
    }
}

fn separator(kind: u32) -> Result<String> {
    let mut buffer = [0u16; 16];
    // SAFETY: null selects the user locale, and the Win32 binding supplies the output slice length.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
    ensure!(len > 0, "cannot read number separators");
    Ok(String::from_utf16(&buffer[..len as usize - 1])?)
}

fn localized(value: &str, decimal: &str, group: &str) -> f64 {
    let normalized = value.replace(group, "").replace(decimal, ".");
    prefix(&normalized)
}

pub(super) fn prefix(value: &str) -> f64 {
    let value = value.trim_start();
    let mut chars = value.as_bytes().iter().copied().peekable();
    let signed = |token| matches!(token, Some(b'+' | b'-'));
    if signed(chars.peek().copied()) {
        chars.next();
    }
    while chars.peek().is_some_and(u8::is_ascii_digit) {
        chars.next();
    }
    if chars.next_if_eq(&b'.').is_some() {
        while chars.peek().is_some_and(u8::is_ascii_digit) {
            chars.next();
        }
    }
    let mut end = value.len() - chars.len();
    if chars.next_if(|c| matches!(c, b'e' | b'E')).is_some() {
        if signed(chars.peek().copied()) {
            chars.next();
        }
        if chars.peek().is_some_and(u8::is_ascii_digit) {
            while chars.peek().is_some_and(u8::is_ascii_digit) {
                chars.next();
            }
            end = value.len() - chars.len();
        }
    }
    value[..end]
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(0.)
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
    }
}
