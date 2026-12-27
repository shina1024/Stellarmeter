use crate::{formula::number, ini::Options, measure::Reading};
use anyhow::{Result, bail, ensure};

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
        let auto = opts
            .get("autoscale")
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        let base = match auto.as_str() {
            "" | "0" => None,
            "1" | "1k" => Some(1024.),
            "2" | "2k" => Some(1000.),
            _ => bail!("invalid AutoScale"),
        };
        let raw = opts.get("scale").map_or("1", String::as_str);
        let scale = if base.is_some() { 1. } else { number(raw)? };
        ensure!(scale != 0., "Scale must be nonzero");
        let decimals = match opts
            .get("numofdecimals")
            .map_or(Ok(-1), |s| crate::formula::integer(s))?
        {
            -1 => usize::from(raw.contains('.') || (!percent && base.is_some())),
            value => usize::try_from(value)?,
        };
        ensure!(decimals <= 32, "NumOfDecimals is too large");
        Ok(Self {
            scale,
            base,
            minimum_kilo: auto.ends_with('k'),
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
}
