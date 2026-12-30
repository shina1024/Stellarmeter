use crate::ini::Options;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct Average {
    size: usize,
    samples: VecDeque<f64>,
    sum: f64,
}

impl Average {
    pub fn parse(opts: &Options) -> Self {
        let size = opts
            .get("averagesize")
            .map_or(0, |value| super::string::read_uint(value, 0));
        Self {
            size: size as usize,
            ..Self::default()
        }
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.size == previous.size {
            std::mem::swap(self, previous);
        }
    }

    pub fn push(&mut self, value: f64) -> f64 {
        if self.size <= 1 {
            return value;
        }
        if self.samples.len() == self.size
            && let Some(evicted) = self.samples.pop_front()
        {
            self.sum -= evicted;
        }
        self.samples.push_back(value);
        self.sum += value;
        let missing = self.size - self.samples.len();
        let first = self.samples.front().copied().unwrap_or(value);
        (self.sum + first * missing as f64) / self.size as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_reading_seeds_the_window_then_oldest_samples_expire() {
        let mut avg = Average::parse(&Options::from([("averagesize".into(), "3".into())]));
        assert_eq!([3., 6., 12., 18.].map(|n| avg.push(n)), [3., 4., 7., 12.]);
    }

    #[test]
    fn large_windows_only_allocate_samples_taken() {
        let mut avg = Average::parse(&Options::from([("averagesize".into(), "1000000".into())]));
        assert_eq!(avg.push(5.), 5.);
        assert_eq!(avg.samples.len(), 1);
        assert!(avg.samples.capacity() < 100);
    }

    #[test]
    fn invalid_and_wrapped_sizes_match_rainmeter_unsigned_reading() {
        for (raw, expected) in [
            ("abc", 0),
            ("4294967296", 0),
            ("-1", u32::MAX as usize),
            ("(2.9)", 2),
        ] {
            let avg = Average::parse(&Options::from([("averagesize".into(), raw.into())]));
            assert_eq!(avg.size, expected, "{raw}");
        }
    }
}
