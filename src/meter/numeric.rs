use crate::{
    ini::Options,
    measure::{
        Reading,
        string::{read_float, read_int, read_int_prefix},
    },
};
use anyhow::Result;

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
            value if value < -1 => 6,
            value => (value as usize).min(767),
        };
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
            let kilo = base;
            let mega = kilo * base;
            let giga = mega * base;
            let tera = giga * base;
            if value >= tera {
                value /= tera;
                unit = " T";
            } else if value >= giga {
                value /= giga;
                unit = " G";
            } else if value >= mega {
                value /= mega;
                unit = " M";
            } else if self.minimum_kilo || value >= kilo {
                value /= kilo;
                unit = " k";
            } else {
                unit = " ";
            }
        }
        let number = if value.is_nan() {
            if value.is_sign_negative() {
                "-nan".to_owned()
            } else {
                "nan".to_owned()
            }
        } else {
            format!("{:.*}", self.decimals.min(767), value)
        };
        let text = format!("{number}{unit}");
        let text: String = text.chars().take(127).collect();
        reading.substitutions.apply(text)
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

    #[test]
    fn non_finite_values_and_buffer_limits_match_rainmeter_fmt() -> Result<()> {
        let reading = |value| Reading {
            value,
            ..Default::default()
        };
        let plain = Options::from([("numofdecimals".into(), "0".into())]);
        let plain = NumericFormat::parse(&plain)?;
        assert_eq!(plain.format(&reading(f64::NAN))?, "nan");
        assert_eq!(plain.format(&reading(-f64::NAN))?, "-nan");
        assert_eq!(plain.format(&reading(f64::INFINITY))?, "inf");
        assert_eq!(plain.format(&reading(f64::NEG_INFINITY))?, "-inf");

        let auto = Options::from([
            ("autoscale".into(), "1".into()),
            ("numofdecimals".into(), "0".into()),
        ]);
        let auto = NumericFormat::parse(&auto)?;
        assert_eq!(auto.format(&reading(f64::NAN))?, "nan ");
        assert_eq!(auto.format(&reading(f64::INFINITY))?, "inf T");

        let zero = Options::from([
            ("scale".into(), "0".into()),
            ("numofdecimals".into(), "0".into()),
        ]);
        assert_eq!(NumericFormat::parse(&zero)?.format(&reading(3.))?, "inf");

        let long = Options::from([
            ("scale".into(), "1e-200".into()),
            ("numofdecimals".into(), "0".into()),
        ]);
        let text = NumericFormat::parse(&long)?.format(&reading(1.))?;
        assert_eq!(text.len(), 127);
        assert!(text.bytes().all(|byte| byte.is_ascii_digit()), "{text:?}");
        Ok(())
    }

    #[test]
    fn num_of_decimals_uses_rainmeter_fmt_negative_and_upper_bounds() -> Result<()> {
        let reading = |value| Reading {
            value,
            ..Default::default()
        };
        for raw in ["-2", "-100"] {
            let opts = Options::from([("numofdecimals".into(), raw.into())]);
            assert_eq!(
                NumericFormat::parse(&opts)?.format(&reading(3.))?,
                "3.000000",
                "{raw}"
            );
        }
        let opts = Options::from([("numofdecimals".into(), "40".into())]);
        let text = NumericFormat::parse(&opts)?.format(&reading(3.))?;
        assert_eq!(text, format!("3.{}", "0".repeat(40)));
        let opts = Options::from([("numofdecimals".into(), "1000".into())]);
        let text = NumericFormat::parse(&opts)?.format(&reading(3.))?;
        assert_eq!(text.len(), 127);
        assert!(text.starts_with("3.000000"));
        Ok(())
    }
}
