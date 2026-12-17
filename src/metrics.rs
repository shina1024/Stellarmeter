use anyhow::Result;
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

#[derive(Default)]
pub struct Sample {
    pub traffic: Option<crate::measure::Traffic>,
    pub cpu: Option<f64>,
    pub memory: Option<MEMORYSTATUSEX>,
    pub bin: Option<windows::Win32::UI::Shell::SHQUERYRBINFO>,
}

impl Sample {
    pub fn cpu(&mut self, cpu: &mut Cpu) -> Result<f64> {
        if let Some(value) = self.cpu {
            return Ok(value);
        }
        let value = cpu.read()?;
        self.cpu = Some(value);
        Ok(value)
    }

    pub fn memory(&mut self) -> Result<&MEMORYSTATUSEX> {
        if let Some(ref status) = self.memory {
            return Ok(status);
        }
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: the sized output structure is writable for the synchronous call.
        unsafe { GlobalMemoryStatusEx(&mut status)? };
        Ok(self.memory.insert(status))
    }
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
}
