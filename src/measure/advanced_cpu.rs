use super::pdh::{self, Query};
use crate::ini::Options;
use anyhow::Result;
use std::{
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use windows::Win32::System::Performance::{PDH_HCOUNTER, PdhCollectQueryData};

const MAX_VALUE: f64 = 10_000_000.0;
const UPDATE_RATE: Duration = Duration::from_millis(500);

#[derive(Clone)]
struct ProcessSample {
    name: String,
    delta: u64,
}

struct ProcessValue {
    name: String,
    old_value: u64,
    new_value: u64,
    found: bool,
}

struct ProcessCollector {
    query: Option<Query>,
    counter: PDH_HCOUNTER,
    processes: Vec<ProcessValue>,
    samples: Arc<Vec<ProcessSample>>,
    last_collect: Option<Instant>,
}

// SAFETY: the PDH handles are only accessed while the collector's Mutex is held.
unsafe impl Send for ProcessCollector {}

impl ProcessCollector {
    fn new() -> Self {
        let mut collector = Self {
            query: None,
            counter: PDH_HCOUNTER::default(),
            processes: Vec::new(),
            samples: Arc::new(Vec::new()),
            last_collect: None,
        };
        if let Some(query) = pdh::open()
            && let Some(counter) =
                pdh::add_english_counter(query.0, "Process", "% Processor Time", Some("*"))
        {
            collector.query = Some(query);
            collector.counter = counter;
        }
        collector
    }

    fn sample(&mut self) -> Arc<Vec<ProcessSample>> {
        let now = Instant::now();
        if self
            .last_collect
            .is_none_or(|last| now.duration_since(last) >= UPDATE_RATE)
        {
            self.collect();
            self.last_collect = Some(now);
        }
        Arc::clone(&self.samples)
    }

    fn collect(&mut self) {
        let Some(query) = &self.query else {
            self.samples = Arc::new(Vec::new());
            return;
        };
        // SAFETY: query is an open PDH query owned by this collector.
        if unsafe { PdhCollectQueryData(query.0) } != 0 {
            self.samples = Arc::new(Vec::new());
            return;
        }
        let Some(items) = pdh::raw_array(self.counter) else {
            self.samples = Arc::new(Vec::new());
            return;
        };
        let mut processes = Vec::with_capacity(items.len());
        for (name, new_value) in items {
            if name.eq_ignore_ascii_case("_Total") {
                continue;
            }
            let mut old_value = 0;
            for previous in &mut self.processes {
                if !previous.found && previous.name.eq_ignore_ascii_case(&name) {
                    old_value = previous.new_value;
                    previous.found = true;
                    break;
                }
            }
            processes.push(ProcessValue {
                name,
                old_value,
                new_value,
                found: false,
            });
        }
        let samples = processes
            .iter()
            .map(|process| ProcessSample {
                name: process.name.clone(),
                delta: if process.old_value != 0 {
                    process.new_value.wrapping_sub(process.old_value)
                } else {
                    0
                },
            })
            .collect();
        self.processes = processes;
        self.samples = Arc::new(samples);
    }
}

fn collector() -> &'static Mutex<ProcessCollector> {
    static COLLECTOR: OnceLock<Mutex<ProcessCollector>> = OnceLock::new();
    COLLECTOR.get_or_init(|| Mutex::new(ProcessCollector::new()))
}

pub struct AdvancedCPU {
    includes: Vec<String>,
    excludes: Vec<String>,
    top_process: i32,
    top_name: String,
}

impl AdvancedCPU {
    pub fn parse(opts: &Options) -> Result<Self> {
        Ok(Self {
            includes: process_list(opts.get("cpuinclude")),
            excludes: process_list(opts.get("cpuexclude")),
            top_process: opts
                .get("topprocess")
                .and_then(|value| value.trim().parse().ok())
                .unwrap_or(0),
            top_name: String::new(),
        })
    }

    pub fn read(&mut self) -> (f64, f64, Option<String>) {
        let samples = collector()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sample();
        let (value, text) = self.select(&samples);
        (value as f64, MAX_VALUE, text)
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        if self.includes == previous.includes
            && self.excludes == previous.excludes
            && self.top_process == previous.top_process
        {
            self.top_name = std::mem::take(&mut previous.top_name);
        }
    }

    fn select(&mut self, samples: &[ProcessSample]) -> (u64, Option<String>) {
        let mut value = 0u64;
        for sample in samples {
            if !self.allowed(&sample.name) || sample.delta == 0 {
                continue;
            }
            if self.top_process == 0 {
                value = value.saturating_add(sample.delta);
            } else if value < sample.delta {
                value = sample.delta;
                self.top_name.clone_from(&sample.name);
            }
        }
        let text = (self.top_process == 2).then(|| self.top_name.clone());
        (value, text)
    }

    fn allowed(&self, name: &str) -> bool {
        if self.includes.is_empty() {
            !self
                .excludes
                .iter()
                .any(|exclude| exclude.eq_ignore_ascii_case(name))
        } else {
            self.includes
                .iter()
                .any(|include| include.eq_ignore_ascii_case(name))
        }
    }
}

fn process_list(value: Option<&String>) -> Vec<String> {
    value.map_or_else(Vec::new, |value| {
        value
            .split(';')
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<ProcessSample> {
        vec![
            ProcessSample {
                name: "Idle".into(),
                delta: 500,
            },
            ProcessSample {
                name: "chrome".into(),
                delta: 200,
            },
            ProcessSample {
                name: "chrome#1".into(),
                delta: 100,
            },
            ProcessSample {
                name: "svchost".into(),
                delta: 50,
            },
        ]
    }

    #[test]
    fn advanced_cpu_filters_processes_and_selects_the_top_process() {
        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "0".into()),
        ]);
        let mut sum = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(sum.select(&samples()), (350, None));

        let opts = Options::from([
            ("cpuinclude".into(), "chrome;chrome#1".into()),
            ("cpuexclude".into(), "Idle".into()),
        ]);
        let mut included = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(included.select(&samples()), (300, None));

        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "1".into()),
        ]);
        let mut top_value = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(top_value.select(&samples()), (200, None));

        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "2".into()),
        ]);
        let mut top_name = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(top_name.select(&samples()), (200, Some("chrome".into())));
    }

    #[test]
    fn advanced_cpu_keeps_the_last_top_name_when_no_process_is_higher() {
        let opts = Options::from([
            ("cpuexclude".into(), "Idle".into()),
            ("topprocess".into(), "2".into()),
        ]);
        let mut cpu = AdvancedCPU::parse(&opts).unwrap();
        assert_eq!(cpu.select(&samples()), (200, Some("chrome".into())));
        let idle = vec![ProcessSample {
            name: "svchost".into(),
            delta: 0,
        }];
        assert_eq!(cpu.select(&idle), (0, Some("chrome".into())));
    }

    #[test]
    fn advanced_cpu_reads_real_process_time_after_the_sampling_interval() {
        let mut cpu = AdvancedCPU::parse(&Options::new()).unwrap();
        let (first, max, _) = cpu.read();
        assert_eq!(first, 0.);
        assert_eq!(max, MAX_VALUE);
        std::thread::sleep(Duration::from_millis(550));
        let (second, _, _) = cpu.read();
        assert!(second > 0., "process CPU delta was {second}");
    }
}
