use crate::{formula::number, ini::Options};
use anyhow::{Context, Result, ensure};
use chrono::{
    DateTime, FixedOffset, Local, Locale, NaiveDateTime, Utc,
    format::{Item, StrftimeItems},
};

const WINDOWS_EPOCH_OFFSET: i64 = 11_644_473_600;

pub struct Time {
    format: Option<String>,
    locale: Option<Locale>,
    zone: Option<FixedOffset>,
    fixed: Option<DateTime<FixedOffset>>,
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
            Some('c') => result.push_str("%A, %B %-d, %Y, %H:%M:%S"),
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
        let format = opts
            .get("format")
            .filter(|s| !s.is_empty())
            .map(|s| translate(s));
        if let Some(mask) = &format {
            ensure!(
                !StrftimeItems::new(mask).any(|item| matches!(item, Item::Error)),
                "invalid time format {mask}"
            );
        }
        let locale = match opts.get("formatlocale").map(String::as_str) {
            None | Some("") => Some(Locale::en_US),
            Some(value) if value.eq_ignore_ascii_case("local") => None,
            Some(value) => {
                let tag = value.replace('-', "_");
                Some(
                    Locale::try_from(tag.as_str())
                        .map_err(|_| anyhow::anyhow!("unknown FormatLocale {value}"))?,
                )
            }
        };
        let zone = match opts.get("timezone") {
            Some(s) if !s.eq_ignore_ascii_case("local") && !s.is_empty() => {
                let seconds = (number(s)? * 3600.).round();
                Some(FixedOffset::east_opt(seconds as i32).context("invalid TimeZone")?)
            }
            _ => None,
        };
        let fixed = if let Some(input) = opts.get("timestamp").filter(|s| !s.is_empty()) {
            let time = if let Some(mask) = opts.get("timestampformat") {
                let mask = translate(mask);
                if mask.contains("%z") || mask.contains("%:z") {
                    DateTime::parse_from_str(input, &mask)?
                } else {
                    NaiveDateTime::parse_from_str(input, &mask)?
                        .and_utc()
                        .fixed_offset()
                }
            } else {
                let seconds = (number(input)? as i64)
                    .checked_sub(WINDOWS_EPOCH_OFFSET)
                    .context("invalid TimeStamp")?;
                DateTime::<Utc>::from_timestamp(seconds, 0)
                    .context("TimeStamp out of range")?
                    .fixed_offset()
            };
            Some(time)
        } else {
            None
        };
        Ok(Self {
            format,
            locale,
            zone,
            fixed,
        })
    }

    pub fn read(&self, now: DateTime<Local>, local: Locale) -> (f64, String, i64) {
        let time = self.fixed.unwrap_or_else(|| match self.zone {
            Some(offset) => now.with_timezone(&offset),
            None => now.fixed_offset(),
        });
        let timestamp = time.naive_local().and_utc().timestamp() + WINDOWS_EPOCH_OFFSET;
        let formatted = time
            .format_localized(
                self.format.as_deref().unwrap_or("%H:%M:%S"),
                self.locale.unwrap_or(local),
            )
            .to_string();
        let value = if self.format.is_some() {
            formatted
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite())
                .unwrap_or(0.)
        } else {
            timestamp as f64
        };
        (value, formatted, timestamp)
    }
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
        opts.insert("timestamp".into(), "1970-01-01 00:00:00".into());
        opts.insert("timestampformat".into(), "%F %T".into());
        assert_eq!(Time::parse(&opts)?.read(now, Locale::ja_JP), numeric);
        Ok(())
    }
}
