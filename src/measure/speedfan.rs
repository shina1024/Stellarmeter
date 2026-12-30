use super::shared_memory;
use crate::ini::Options;
use anyhow::Result;

const MAPPING: &str = "SFSharedMemory_ALM";

#[repr(C, packed(1))]
#[derive(Clone, Copy, Default)]
struct SpeedFanData {
    version: u16,
    flags: u16,
    mem_size: i32,
    handle: u32,
    num_temps: u16,
    num_fans: u16,
    num_volts: u16,
    temps: [i32; 32],
    fans: [i32; 32],
    volts: [i32; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Temperature,
    Fan,
    Voltage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scale {
    Celsius,
    Fahrenheit,
    Kelvin,
}

pub struct SpeedFan {
    kind: Kind,
    scale: Scale,
    number: usize,
}

impl SpeedFan {
    pub fn parse(opts: &Options) -> Result<Self> {
        let raw_type = opts
            .get("speedfantype")
            .map(|value| value.to_ascii_lowercase());
        let (kind, scale) = match raw_type.as_deref() {
            Some("fan") => (Kind::Fan, Scale::Celsius),
            Some("voltage") => (Kind::Voltage, Scale::Celsius),
            Some("temperature") | None => {
                let scale = match opts
                    .get("speedfanscale")
                    .map(|value| value.to_ascii_lowercase())
                    .as_deref()
                {
                    Some("f") => Scale::Fahrenheit,
                    Some("k") => Scale::Kelvin,
                    _ => Scale::Celsius,
                };
                (Kind::Temperature, scale)
            }
            Some(_) => (Kind::Temperature, Scale::Celsius),
        };
        let number = opts
            .get("speedfannumber")
            .map(|value| crate::measure::string::read_uint(value, 0))
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(0);
        Ok(Self {
            kind,
            scale,
            number,
        })
    }

    pub fn read(&self) -> f64 {
        let Some(data) = shared_memory::read::<SpeedFanData>(MAPPING) else {
            return 0.0;
        };
        value(self.kind, self.scale, self.number, &data)
    }
}

fn value(kind: Kind, scale: Scale, number: usize, data: &SpeedFanData) -> f64 {
    let version = data.version;
    if version != 1 {
        return 0.0;
    }
    match kind {
        Kind::Temperature => {
            let count = usize::from(data.num_temps);
            let temps = data.temps;
            if number >= count {
                return 0.0;
            }
            let Some(raw) = temps.get(number).copied() else {
                return 0.0;
            };
            let mut value = f64::from(raw) / 100.0;
            match scale {
                Scale::Celsius => {}
                Scale::Fahrenheit => value = value * 1.8 + 32.0,
                Scale::Kelvin => value += 273.15,
            }
            value
        }
        Kind::Fan => {
            let count = usize::from(data.num_fans);
            let fans = data.fans;
            if number >= count {
                return 0.0;
            }
            f64::from(fans.get(number).copied().unwrap_or(0))
        }
        Kind::Voltage => {
            let count = usize::from(data.num_volts);
            let volts = data.volts;
            if number >= count {
                return 0.0;
            }
            f64::from(volts.get(number).copied().unwrap_or(0)) / 100.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn array<T: Copy + Default, const N: usize>(items: &[(usize, T)]) -> [T; N] {
        let mut values = [T::default(); N];
        for &(index, value) in items {
            values[index] = value;
        }
        values
    }

    fn sample() -> SpeedFanData {
        SpeedFanData {
            version: 1,
            num_temps: 3,
            num_fans: 2,
            num_volts: 2,
            temps: array(&[(0, 4250), (2, 10000)]),
            fans: array(&[(0, 1200), (1, 1500)]),
            volts: array(&[(0, 330), (1, 1200)]),
            ..Default::default()
        }
    }

    #[test]
    fn speedfan_layout_matches_the_shared_memory_structure() {
        assert_eq!(size_of::<SpeedFanData>(), 402);
    }

    #[test]
    fn speedfan_parses_types_scales_and_numbers() {
        let defaults = SpeedFan::parse(&Options::new()).unwrap();
        assert_eq!(defaults.kind, Kind::Temperature);
        assert_eq!(defaults.scale, Scale::Celsius);
        assert_eq!(defaults.number, 0);

        let fan = SpeedFan::parse(&Options::from([
            ("speedfantype".into(), "FAN".into()),
            ("speedfannumber".into(), "3".into()),
        ]))
        .unwrap();
        assert_eq!(fan.kind, Kind::Fan);
        assert_eq!(fan.number, 3);

        for (value, expected) in [
            ("C", Scale::Celsius),
            ("F", Scale::Fahrenheit),
            ("K", Scale::Kelvin),
            ("invalid", Scale::Celsius),
        ] {
            let measure = SpeedFan::parse(&Options::from([
                ("speedfantype".into(), "Temperature".into()),
                ("speedfanscale".into(), value.into()),
            ]))
            .unwrap();
            assert_eq!(measure.scale, expected);
        }

        let invalid_type = SpeedFan::parse(&Options::from([
            ("speedfantype".into(), "invalid".into()),
            ("speedfanscale".into(), "F".into()),
        ]))
        .unwrap();
        assert_eq!(invalid_type.kind, Kind::Temperature);
        assert_eq!(invalid_type.scale, Scale::Celsius);
    }

    #[test]
    fn speedfan_reads_temperature_fan_voltage_and_scales() {
        let data = sample();
        assert_eq!(value(Kind::Temperature, Scale::Celsius, 0, &data), 42.5);
        assert_eq!(value(Kind::Temperature, Scale::Fahrenheit, 0, &data), 108.5);
        assert_eq!(value(Kind::Temperature, Scale::Kelvin, 0, &data), 315.65);
        assert_eq!(value(Kind::Temperature, Scale::Celsius, 2, &data), 100.0);
        assert_eq!(value(Kind::Fan, Scale::Celsius, 1, &data), 1500.0);
        assert_eq!(value(Kind::Voltage, Scale::Celsius, 0, &data), 3.3);
        assert_eq!(value(Kind::Voltage, Scale::Celsius, 1, &data), 12.0);

        assert_eq!(value(Kind::Temperature, Scale::Celsius, 3, &data), 0.0);
        assert_eq!(value(Kind::Fan, Scale::Celsius, 2, &data), 0.0);
        assert_eq!(value(Kind::Voltage, Scale::Celsius, 2, &data), 0.0);
        assert_eq!(value(Kind::Temperature, Scale::Celsius, 40, &data), 0.0);
    }

    #[test]
    fn speedfan_rejects_unknown_shared_memory_versions() {
        let mut data = sample();
        data.version = 2;
        assert_eq!(value(Kind::Temperature, Scale::Celsius, 0, &data), 0.0);
        assert_eq!(value(Kind::Fan, Scale::Celsius, 0, &data), 0.0);
        assert_eq!(value(Kind::Voltage, Scale::Celsius, 0, &data), 0.0);
    }
}
