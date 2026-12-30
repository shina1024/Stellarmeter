use crate::{ini::Options, metrics::Sample};
use anyhow::Result;
use chrono::{
    DateTime,
    format::{Item, StrftimeItems},
};
use windows::Win32::System::Power::SYSTEM_POWER_STATUS;

pub(super) enum BatteryInfo {
    DeviceName,
    InstanceName,
    Voltage(String),
    ChargeRate(String),
    RemainingCapacity(String),
}

impl BatteryInfo {
    pub(super) fn parse(kind: &str, name: &str) -> Option<Self> {
        Some(match kind {
            "batdevicename" => Self::DeviceName,
            "batinstancename" => Self::InstanceName,
            "batvoltage" => Self::Voltage(name.to_owned()),
            "batchargerate" => Self::ChargeRate(name.to_owned()),
            "batremainingcapacity" => Self::RemainingCapacity(name.to_owned()),
            _ => return None,
        })
    }

    pub(super) fn read(
        &self,
        sample: &mut Sample,
        values: &super::Readings,
        text: &mut Option<String>,
    ) -> f64 {
        if matches!(self, Self::DeviceName) {
            *text = Some(sample.power.device_name().to_owned());
            return 0.;
        }
        self.status(sample.power.batteries(), values, text)
    }

    fn status(
        &self,
        batteries: &[crate::metrics::Battery],
        values: &super::Readings,
        text: &mut Option<String>,
    ) -> f64 {
        let name = match self {
            Self::DeviceName => return 0.,
            Self::InstanceName => {
                *text = Some(
                    batteries
                        .iter()
                        .find(|battery| battery.millivolts > 0)
                        .map(|battery| battery.instance.clone())
                        .unwrap_or_default(),
                );
                return 0.;
            }
            Self::Voltage(name) | Self::ChargeRate(name) | Self::RemainingCapacity(name) => name,
        };
        let instance = name
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .and_then(|s| values.get(&s.to_ascii_lowercase()))
            .and_then(|v| v.text.as_deref())
            .unwrap_or(name);
        let Some(battery) = batteries.iter().find(|battery| {
            if instance.is_empty() {
                battery.millivolts > 0
            } else {
                battery.instance.eq_ignore_ascii_case(instance)
            }
        }) else {
            return 0.;
        };
        match self {
            Self::Voltage(_) => f64::from(battery.millivolts) / 1000.,
            Self::ChargeRate(_) => {
                (f64::from(battery.charge) - f64::from(battery.discharge)) / 1000.
            }
            Self::RemainingCapacity(_) => f64::from(battery.remaining) / 1000.,
            _ => unreachable!(),
        }
    }
}

pub enum Power {
    Unknown,
    ACLine,
    Status,
    Flags,
    Lifetime(String),
    Percent,
    Frequency(f64),
}

impl Power {
    pub fn parse(opts: &Options) -> Self {
        let state = opts.get("powerstate").map(String::as_str).unwrap_or("");
        match state.to_ascii_lowercase().as_str() {
            "acline" => Self::ACLine,
            "status" => Self::Status,
            "status2" => Self::Flags,
            "percent" => Self::Percent,
            "hz" => Self::Frequency(1_000_000.),
            "mhz" => Self::Frequency(1.),
            "lifetime" => {
                let mask =
                    super::time::translate(opts.get("format").map_or("%H:%M", String::as_str));
                Self::Lifetime(mask)
            }
            _ => Self::Unknown,
        }
    }

    pub fn read(&self, sample: &mut Sample, text: &mut Option<String>) -> Result<(f64, f64)> {
        if matches!(self, Self::Unknown) {
            return Ok((0., 1.));
        }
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
            Self::Unknown => (0., 1.),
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
                let value = if seconds == u32::MAX {
                    "Unknown".to_owned()
                } else if StrftimeItems::new(mask).any(|item| matches!(item, Item::Error)) {
                    String::new()
                } else {
                    DateTime::from_timestamp(i64::from(seconds), 0)
                        .map(|at| at.format(mask).to_string())
                        .unwrap_or_default()
                };
                *text = Some(value);
                (f64::from(seconds), f64::from(status.BatteryFullLifeTime))
            }
            Self::Frequency(_) => (0., 1.),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_net_matches_battery_instances_and_converts_milliunits() {
        use crate::metrics::Battery;
        let mut batteries = [
            Battery {
                instance: "inactive".into(),
                ..Default::default()
            },
            Battery {
                instance: r"ACPI\BAT0_0".into(),
                millivolts: 11555,
                charge: 12000,
                remaining: 32678,
                ..Default::default()
            },
            Battery {
                instance: r"ACPI\BAT1_0".into(),
                millivolts: 11700,
                discharge: 3500,
                ..Default::default()
            },
        ];
        let mut values = super::super::Readings::new();
        let mut text = None;
        BatteryInfo::InstanceName.status(&batteries, &values, &mut text);
        assert_eq!(text.as_deref(), Some(r"ACPI\BAT0_0"));
        values.insert(
            "instance".into(),
            super::super::Reading {
                text,
                ..Default::default()
            },
        );
        let read = |kind, name| {
            BatteryInfo::parse(kind, name)
                .unwrap()
                .status(&batteries, &values, &mut None)
        };
        assert_eq!(read("batvoltage", "[Instance]"), 11.555);
        assert_eq!(read("batremainingcapacity", r"acpi\bat0_0"), 32.678);
        assert_eq!(read("batchargerate", ""), 12.);
        assert_eq!(read("batchargerate", r"ACPI\BAT1_0"), -3.5);
        assert_eq!(read("batvoltage", "absent"), 0.);
        let mut text = None;
        batteries[1].millivolts = 0;
        BatteryInfo::InstanceName.status(&batteries, &values, &mut text);
        assert_eq!(text.as_deref(), Some(r"ACPI\BAT1_0"));
        BatteryInfo::InstanceName.status(&[], &values, &mut text);
        assert_eq!(text.as_deref(), Some(""));
    }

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

    #[test]
    fn invalid_power_state_falls_back_to_unknown() -> Result<()> {
        for opts in [
            Options::new(),
            Options::from([("powerstate".into(), "Bogus".into())]),
        ] {
            let power = Power::parse(&opts);
            assert!(matches!(&power, Power::Unknown));
            let mut sample = Sample::default();
            let mut text = None;
            assert_eq!(power.read(&mut sample, &mut text)?, (0., 1.));
        }
        Ok(())
    }

    #[test]
    fn invalid_lifetime_format_reads_as_empty_text() -> Result<()> {
        let power = Power::parse(&Options::from([
            ("powerstate".into(), "Lifetime".into()),
            ("format".into(), "%Q".into()),
        ]));
        let record = SYSTEM_POWER_STATUS {
            BatteryLifeTime: 3723,
            BatteryFullLifeTime: 7200,
            ..Default::default()
        };
        let mut text = None;
        assert_eq!(power.battery(record, &mut text)?, (3723., 7200.));
        assert_eq!(text.as_deref(), Some(""));
        Ok(())
    }
}
