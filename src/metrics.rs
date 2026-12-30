use anyhow::Result;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
mod battery;
mod cpu;
mod power;
mod process;
pub(crate) use battery::Battery;
pub(crate) use cpu::{Cpu, CpuInfo, count as cpu_count};

#[derive(Default)]
pub struct Sample {
    pub connectivity: Option<i32>,
    pub traffic: Option<crate::measure::Traffic>,
    pub cpu: cpu::Times,
    pub power: power::PowerSample,
    pub memory: Option<MEMORYSTATUSEX>,
    pub(crate) processes: Option<std::collections::HashSet<String>>,
    pub bin: Option<windows::Win32::UI::Shell::SHQUERYRBINFO>,
}

impl Sample {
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
