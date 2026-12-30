use super::string::read_int;
use crate::ini::Options;

#[derive(PartialEq)]
struct Settings {
    start: i32,
    end: i32,
    increment: i32,
    count: i32,
}

pub struct Loop {
    settings: Settings,
    current: i32,
    completed: u32,
    first: bool,
}

impl Loop {
    pub fn parse(opts: &Options) -> Self {
        let integer = |key: &str, fallback| {
            opts.get(key)
                .map_or(fallback, |raw| read_int(raw, fallback))
        };
        let settings = Settings {
            start: integer("startvalue", 1),
            end: integer("endvalue", 100),
            increment: integer("increment", 1),
            count: integer("loopcount", 0),
        };
        Self {
            current: settings.start,
            settings,
            completed: 0,
            first: true,
        }
    }

    pub fn range(&self) -> (f64, f64) {
        let Settings { start, end, .. } = self.settings;
        (start.min(end) as f64, start.max(end) as f64)
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.settings == previous.settings {
            std::mem::swap(self, previous);
        }
    }

    pub fn reset(&mut self) -> f64 {
        self.current = self.settings.start;
        self.completed = 0;
        self.first = true;
        self.current.into()
    }

    pub fn read(&mut self) -> f64 {
        let Settings {
            start,
            end,
            increment,
            count,
        } = self.settings;
        if self.first {
            self.first = false;
        } else if count <= 0 || self.completed < count as u32 {
            if self.current == end {
                self.current = start;
            } else {
                let next = self.current.saturating_add(increment);
                if (increment > 0 && next >= end) || (increment <= 0 && next <= end) {
                    self.current = end;
                    self.completed = self.completed.saturating_add(1);
                } else {
                    self.current = next;
                }
            }
        }
        self.current.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finite_loops_hold_the_exact_end_value_and_restart_on_reset() {
        let mut counter = Loop::parse(&Options::from([
            ("startvalue".into(), "-3.8".into()),
            ("endvalue".into(), "4".into()),
            ("increment".into(), "(8/2)".into()),
            ("loopcount".into(), "2".into()),
        ]));
        assert_eq!(counter.range(), (-3., 4.));
        assert_eq!(
            [(); 8].map(|_| counter.read()),
            [-3., 1., 4., -3., 1., 4., 4., 4.]
        );
        assert_eq!(counter.reset(), -3.);
        assert_eq!(counter.read(), -3.);
    }

    #[test]
    fn decreasing_and_default_loops_use_the_lower_and_upper_bounds() {
        let mut counter = Loop::parse(&Options::from([
            ("startvalue".into(), "10".into()),
            ("endvalue".into(), "1".into()),
            ("increment".into(), "-3".into()),
        ]));
        assert_eq!(counter.range(), (1., 10.));
        assert_eq!([(); 6].map(|_| counter.read()), [10., 7., 4., 1., 10., 7.]);
        let mut counter = Loop::parse(&Options::new());
        assert_eq!(counter.range(), (1., 100.));
        for n in 1..=100 {
            assert_eq!(counter.read(), n as f64);
        }
        assert_eq!(counter.read(), 1.);
    }

    #[test]
    fn invalid_loop_numbers_use_rainmeter_fallbacks() {
        let mut counter = Loop::parse(&Options::from([
            ("startvalue".into(), "abc".into()),
            ("endvalue".into(), "2147483648".into()),
            ("increment".into(), "1.9".into()),
            ("loopcount".into(), "(1+".into()),
        ]));
        assert_eq!(counter.range(), (0., 100.));
        assert_eq!([(); 4].map(|_| counter.read()), [0., 1., 2., 3.]);
    }
}
