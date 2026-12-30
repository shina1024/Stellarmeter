use crate::{
    ini::Options,
    measure::{
        Reading,
        string::{read_float, read_int, read_int_prefix},
    },
};
use anyhow::{Result, ensure};

pub struct NumericFormat {
    scale: f64,
    base: Option<f64>,
    minimum_kilo: bool,
    percent: bool,
    decimals: usize,
}

impl NumericFormat {
    pub(super) fn tooltip() -> Self {
        Self {
            scale: 1.,
            base: Some(1024.),
            minimum_kilo: false,
            percent: false,
            decimals: 0,
        }
    }

    pub fn parse(opts: &Options) -> Result<Self> {
        let percent = crate::section::enabled(opts, "percentual");
        let auto = opts.get("autoscale").map_or("0", String::as_str);
        let auto_value = read_int_prefix(auto);
        let base = (auto_value != 0).then_some(if auto_value == 2 { 1000. } else { 1024. });
        let minimum_kilo = base.is_some() && auto.contains(['k', 'K']);
        let raw = opts.get("scale").map_or("1", String::as_str);
        let scale = if base.is_some() {
            1.
        } else {
            read_float(raw, 1.)
        };
        let decimals = match opts
            .get("numofdecimals")
            .map_or(-1, |raw| read_int(raw, -1))
        {
            -1 => usize::from(raw.contains('.') || (!percent && base.is_some())),
            value => usize::try_from(value)?,
        };
        ensure!(decimals <= 32, "NumOfDecimals is too large");
        Ok(Self {
            scale,
            base,
            minimum_kilo,
            percent,
            decimals,
        })
    }

    pub fn format(&self, reading: &Reading) -> Result<String> {
        if let Some(text) = &reading.text {
            return Ok(text.clone());
        }
        let mut value = if self.percent {
            reading.fraction * 100.
        } else {
            reading.value / self.scale
        };
        let mut unit = "";
        if let Some(base) = self.base
            && !self.percent
        {
            for suffix in [" k", " M", " G", " T"] {
                if value < base && !(self.minimum_kilo && unit.is_empty()) {
                    break;
                }
                value /= base;
                unit = suffix;
            }
            if unit.is_empty() {
                unit = " ";
            }
        }
        reading
            .substitutions
            .apply(format!("{:.*}{unit}", self.decimals, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autoscale_selects_binary_decimal_and_minimum_kilo_units() -> Result<()> {
        for (auto, number, expected) in [
            ("1", 0., "0.0 "),
            ("1", 1_073_741_824., "1.0 G"),
            ("2", 1_500_000., "1.5 M"),
            ("1k", 512., "0.5 k"),
            ("2k", 0., "0.0 k"),
            ("2K", 1_500_000., "1.5 M"),
            ("2.5", 1_500_000., "1.5 M"),
            ("2.5k", 512., "0.5 k"),
            ("3", 1_073_741_824., "1.0 G"),
            ("abc", 123.25, "123"),
            ("0", 123.25, "123"),
        ] {
            let opts = Options::from([("autoscale".into(), auto.into())]);
            let reading = Reading {
                value: number,
                ..Default::default()
            };
            assert_eq!(NumericFormat::parse(&opts)?.format(&reading)?, expected);
        }
        Ok(())
    }

    #[test]
    fn decimal_places_and_scale_use_rainmeter_read_int_and_parse_double() -> Result<()> {
        let reading = |value| Reading {
            value,
            ..Default::default()
        };
        let invalid = Options::from([
            ("scale".into(), "1.0".into()),
            ("numofdecimals".into(), "abc".into()),
        ]);
        assert_eq!(NumericFormat::parse(&invalid)?.format(&reading(3.))?, "3");

        let empty = Options::from([
            ("scale".into(), "1.0".into()),
            ("numofdecimals".into(), String::new()),
        ]);
        assert_eq!(NumericFormat::parse(&empty)?.format(&reading(3.))?, "3.0");

        let prefix = Options::from([("scale".into(), "2abc".into())]);
        assert_eq!(NumericFormat::parse(&prefix)?.format(&reading(3.))?, "2");
        Ok(())
    }
}
