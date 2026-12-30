use super::Readings;
use crate::{
    formula::{Formula, integer},
    ini::Options,
};
use anyhow::{Result, bail};

struct Random {
    low: i32,
    high: i32,
    unique: bool,
    pool: Vec<i32>,
}

impl Random {
    fn parse(opts: &Options) -> Self {
        let bound = |key: &str, default: i32| -> i32 {
            match opts.get(key) {
                None => default,
                Some(raw) if raw.is_empty() => default,
                Some(raw) => integer(raw).unwrap_or(default),
            }
        };
        let low = bound("lowbound", 0);
        let high = bound("highbound", 100);
        let unique =
            low.abs_diff(high) <= u16::MAX.into() && crate::section::enabled(opts, "uniquerandom");
        Self {
            low,
            high,
            unique,
            pool: Vec::new(),
        }
    }

    fn draw(&mut self) -> f64 {
        if self.low >= self.high {
            return self.low.into();
        }
        if !self.unique {
            return fastrand::i32(self.low..=self.high).into();
        }
        if self.pool.is_empty() {
            self.pool.extend(self.low..=self.high);
            fastrand::shuffle(&mut self.pool);
        }
        self.pool.pop().unwrap_or(self.low).into()
    }
}

pub struct Calc {
    formula: Result<Formula>,
    random: Random,
    update: bool,
    last_value: f64,
    failed: bool,
}

impl Calc {
    pub fn parse(opts: &Options) -> Result<Self> {
        let raw = opts.get("formula").map(String::as_str).unwrap_or("").trim();
        let mut formula = Formula::parse(if raw.is_empty() { "0" } else { raw });
        let mut random = Random::parse(opts);
        let update = crate::section::enabled(opts, "updaterandom");
        if !update && let Ok(formula) = &mut formula {
            formula.bind("random", &mut || random.draw());
        }
        Ok(Self {
            formula,
            random,
            update,
            last_value: 0.,
            failed: false,
        })
    }

    pub fn inherit(&mut self, old: &mut Self) {
        self.last_value = old.last_value;
        self.failed = old.failed;
        let (next, previous) = (&mut self.random, &mut old.random);
        if self.update
            && old.update
            && next.unique
            && previous.unique
            && (next.low, next.high) == (previous.low, previous.high)
        {
            next.pool = std::mem::take(&mut previous.pool);
        }
    }

    pub(super) fn parse_error(&self) -> Option<&anyhow::Error> {
        self.formula.as_ref().err()
    }

    pub fn sample(&mut self, values: &Readings, ini: &crate::ini::Ini, counter: u64) -> f64 {
        if self.failed && self.formula.is_err() {
            return self.last_value;
        }
        match self.read(values, ini, counter) {
            Ok(value) => {
                self.failed = false;
                self.last_value = value;
            }
            Err(error) if !self.failed => {
                self.failed = true;
                crate::debug::push_log("Error", "Calc", format!("{error:#}"));
            }
            Err(_) => {}
        }
        self.last_value
    }

    fn read(&mut self, values: &Readings, ini: &crate::ini::Ini, counter: u64) -> Result<f64> {
        let formula = self
            .formula
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error:#}"))?;
        formula.eval(&mut |name| {
            if let Some(reading) = values.get(name) {
                Ok(reading.value)
            } else {
                match name {
                    "counter" => Ok(counter as f64),
                    "random" => Ok(self.random.draw()),
                    _ => {
                        if name.starts_with('$')
                            && let Some(text) = ini.variable(name)
                            && let Some(value) = super::string::whole_number(text)
                        {
                            return Ok(value);
                        }
                        bail!("unknown measure {name}")
                    }
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Options {
        Options::from([
            ("formula".into(), "Random".into()),
            ("lowbound".into(), "-2".into()),
            ("highbound".into(), "(3-1)".into()),
            ("updaterandom".into(), "1".into()),
            ("uniquerandom".into(), "1".into()),
        ])
    }

    #[test]
    fn fixed_random_binds_every_occurrence_once_including_conditional_branches() -> Result<()> {
        let mut options = opts();
        options.remove("updaterandom");
        options.insert("formula".into(), "Counter%2 ? Random : randOM".into());
        let mut calc = Calc::parse(&options)?;
        let values = Readings::new();
        let ini = crate::ini::Ini::default();
        let pair = (calc.read(&values, &ini, 1)?, calc.read(&values, &ini, 2)?);
        assert_ne!(pair.0, pair.1);
        assert_eq!(
            pair,
            (calc.read(&values, &ini, 3)?, calc.read(&values, &ini, 4)?)
        );
        Ok(())
    }

    #[test]
    fn unique_ranges_are_inclusive_and_refilled_only_when_exhausted() -> Result<()> {
        let mut calc = Calc::parse(&opts())?;
        let values = Readings::new();
        let ini = crate::ini::Ini::default();
        for _ in 0..3 {
            let mut seen = Vec::new();
            for n in 1..=5 {
                let mut next = Calc::parse(&opts())?;
                next.inherit(&mut calc);
                seen.push(next.read(&values, &ini, n)? as i32);
                calc = next;
            }
            seen.sort();
            assert_eq!(seen, [-2, -1, 0, 1, 2]);
        }
        calc.read(&values, &ini, 9)?;
        let mut changed = opts();
        changed.insert("lowbound".into(), "7".into());
        let mut next = Calc::parse(&changed)?;
        next.inherit(&mut calc);
        assert!(next.random.pool.is_empty());
        assert_eq!(next.read(&values, &ini, 1)?, 7.);
        Ok(())
    }

    #[test]
    fn ranges_larger_than_65535_do_not_allocate_a_shuffle_pool() -> Result<()> {
        let mut options = opts();
        options.insert("lowbound".into(), "-2147483648".into());
        options.insert("highbound".into(), "2147483647".into());
        let mut calc = Calc::parse(&options)?;
        let value = calc.read(&Readings::new(), &crate::ini::Ini::default(), 1)?;
        assert!((i32::MIN as f64..=i32::MAX as f64).contains(&value));
        assert!(calc.random.pool.is_empty());
        Ok(())
    }
}
