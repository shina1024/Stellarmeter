use crate::ini::Options;
use anyhow::{Result, bail, ensure};
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

#[derive(Clone, Copy)]
pub enum Source {
    Cpu,
    Ram,
    Swap,
}

pub struct Measure {
    source: Source,
    divider: i32,
    remaining: u32,
    pub value: f64,
    pub fraction: f32,
}

impl Measure {
    pub fn parse(opts: &Options) -> Result<Option<Self>> {
        let source = match opts
            .get("measure")
            .map(|v| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("cpu") => {
                ensure!(
                    opts.get("processor").is_none_or(|p| p == "0"),
                    "only Processor=0 is supported"
                );
                Source::Cpu
            }
            Some("physicalmemory") => Source::Ram,
            Some("swapmemory") => Source::Swap,
            _ => return Ok(None),
        };
        let divider = opts.get("updatedivider").map_or(Ok(1), |v| v.parse())?;
        if divider == 0 {
            bail!("UpdateDivider must be nonzero")
        }
        Ok(Some(Self {
            source,
            divider,
            remaining: 0,
            value: 0.,
            fraction: 0.,
        }))
    }

    pub fn update(&mut self, sample: &mut Sample, cpu: &mut Cpu) -> Result<bool> {
        if self.remaining > 0 {
            self.remaining -= 1;
            return Ok(false);
        }
        let (value, total) = match self.source {
            Source::Cpu => {
                let value = match sample.cpu {
                    Some(value) => value,
                    None => cpu.read()?,
                };
                sample.cpu = Some(value);
                (value, 100.)
            }
            Source::Ram | Source::Swap => {
                if sample.memory.is_none() {
                    let mut status = MEMORYSTATUSEX {
                        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                        ..Default::default()
                    };
                    // SAFETY: the sized output structure is writable for the synchronous call.
                    unsafe { GlobalMemoryStatusEx(&mut status)? };
                    sample.memory = Some(status);
                }
                let Some(status) = sample.memory else {
                    bail!("missing memory status")
                };
                let (total, available) = if matches!(self.source, Source::Ram) {
                    (status.ullTotalPhys, status.ullAvailPhys)
                } else {
                    (status.ullTotalPageFile, status.ullAvailPageFile)
                };
                (total.saturating_sub(available) as f64, total as f64)
            }
        };
        let fraction = if total > 0. {
            (value / total).clamp(0., 1.) as f32
        } else {
            0.
        };
        let changed = self.value != value || self.fraction != fraction;
        self.value = value;
        self.fraction = fraction;
        self.remaining = if self.divider < 0 {
            u32::MAX
        } else {
            self.divider as u32 - 1
        };
        Ok(changed)
    }
}

#[derive(Default)]
pub struct Sample {
    cpu: Option<f64>,
    memory: Option<MEMORYSTATUSEX>,
}

#[derive(Default)]
pub struct Cpu(Option<(u64, u64)>);

impl Cpu {
    fn read(&mut self) -> Result<f64> {
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: all three outputs are distinct live FILETIME values.
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user))? };
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        Ok(self.record(ticks(idle), ticks(kernel) + ticks(user)))
    }

    fn record(&mut self, idle: u64, total: u64) -> f64 {
        let Some((last_idle, last_total)) = self.0.replace((idle, total)) else {
            return 0.;
        };
        let elapsed = total.saturating_sub(last_total);
        let busy = elapsed.saturating_sub(idle.saturating_sub(last_idle));
        100. * busy as f64 / elapsed.max(1) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_uses_interval_and_excludes_idle_ticks() {
        let mut cpu = Cpu::default();
        assert_eq!(cpu.record(200, 300), 0.);
        assert_eq!(cpu.record(275, 400), 25.);
        assert_eq!(cpu.record(275, 400), 0.);
    }

    #[test]
    fn memory_holds_value_between_scheduled_samples() -> Result<()> {
        let opts = Options::from([
            ("measure".into(), "PhysicalMemory".into()),
            ("updatedivider".into(), "2".into()),
        ]);
        let mut measure = Measure::parse(&opts)?.unwrap();
        let mut cpu = Cpu::default();
        for (free, expected) in [(75, 0.25), (50, 0.25), (25, 0.75)] {
            let mut sample = Sample {
                memory: Some(MEMORYSTATUSEX {
                    ullTotalPhys: 100,
                    ullAvailPhys: free,
                    ..Default::default()
                }),
                cpu: None,
            };
            measure.update(&mut sample, &mut cpu)?;
            assert_eq!(measure.fraction, expected);
        }
        Ok(())
    }
}
