use crate::{ini::Options, metrics::Sample};
use anyhow::{Context, Result, bail, ensure};
use chrono::{
    DateTime,
    format::{Item, StrftimeItems},
};
use windows::Win32::System::Power::SYSTEM_POWER_STATUS;

pub enum Power {
    ACLine,
    Status,
    Flags,
    Lifetime(String),
    Percent,
    Frequency(f64),
}

impl Power {
    pub fn parse(opts: &Options) -> Result<Self> {
        let state = opts.get("powerstate").context("missing PowerState")?;
        Ok(match state.to_ascii_lowercase().as_str() {
            "acline" => Self::ACLine,
            "status" => Self::Status,
            "status2" => Self::Flags,
            "percent" => Self::Percent,
            "hz" => Self::Frequency(1_000_000.),
            "mhz" => Self::Frequency(1.),
            "lifetime" => {
                let mask =
                    super::time::translate(opts.get("format").map_or("%H:%M", String::as_str));
                ensure!(
                    !StrftimeItems::new(&mask).any(|item| matches!(item, Item::Error)),
                    "invalid battery time format"
                );
                Self::Lifetime(mask)
            }
            _ => bail!("unsupported PowerState {state}"),
        })
    }

    pub fn read(&self, sample: &mut Sample, text: &mut Option<String>) -> Result<(f64, f64)> {
        if let Self::Frequency(factor) = self {
            return Ok((f64::from(sample.power.mhz()?) * factor, 1.));
        }
        self.battery(sample.power.battery()?, text)
    }

    fn battery(
        &self,
        status: SYSTEM_POWER_STATUS,
        text: &mut Option<String>,
    ) -> Result<(f64, f64)> {
        let flags = status.BatteryFlag;
        Ok(match self {
            Self::ACLine => (f64::from(status.ACLineStatus == 1), 1.),
            Self::Status => (
                match flags {
                    x if x & 128 != 0 => 0.,
                    x if x & 8 != 0 => 1.,
                    x if x & 4 != 0 => 2.,
                    x if x & 2 != 0 => 3.,
                    x if x == 0 || x & 1 != 0 => 4.,
                    _ => 0.,
                },
                4.,
            ),
            Self::Flags => (f64::from(flags), 255.),
            Self::Percent => (
                match status.BatteryLifePercent {
                    255 => 100.,
                    n => f64::from(n),
                },
                100.,
            ),
            Self::Lifetime(mask) => {
                let seconds = status.BatteryLifeTime;
                *text = Some(if seconds == u32::MAX {
                    "Unknown".into()
                } else {
                    let at = DateTime::from_timestamp(i64::from(seconds), 0)
                        .context("invalid battery lifetime")?;
                    at.format(mask).to_string()
                });
                (f64::from(seconds), f64::from(status.BatteryFullLifeTime))
            }
            Self::Frequency(_) => bail!("processor frequency is not a battery state"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_prioritize_absent_charging_and_critical_batteries() -> Result<()> {
        for (flags, expected) in [
            (255, 0.),
            (128, 0.),
            (12, 1.),
            (6, 2.),
            (2, 3.),
            (1, 4.),
            (0, 4.),
        ] {
            let record = SYSTEM_POWER_STATUS {
                BatteryFlag: flags,
                ..Default::default()
            };
            assert_eq!(Power::Status.battery(record, &mut None)?, (expected, 4.));
            assert_eq!(Power::Flags.battery(record, &mut None)?.0, f64::from(flags));
        }
        Ok(())
    }

    #[test]
    fn lifetime_formats_seconds_and_reports_unknown_status() -> Result<()> {
        let timer = Power::Lifetime("%H:%M:%S".into());
        let mut text = None;
        let mut record = SYSTEM_POWER_STATUS {
            BatteryLifeTime: 3723,
            BatteryFullLifeTime: 7200,
            BatteryLifePercent: 255,
            ..Default::default()
        };
        assert_eq!(timer.battery(record, &mut text)?, (3723., 7200.));
        assert_eq!(text.as_deref(), Some("01:02:03"));
        record.BatteryLifeTime = u32::MAX;
        timer.battery(record, &mut text)?;
        assert_eq!(text.as_deref(), Some("Unknown"));
        assert_eq!(Power::Percent.battery(record, &mut None)?, (100., 100.));
        Ok(())
    }
}
