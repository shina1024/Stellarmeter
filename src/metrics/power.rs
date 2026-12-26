use anyhow::Result;
use windows::Win32::System::Power::{
    CallNtPowerInformation, GetSystemPowerStatus, PROCESSOR_POWER_INFORMATION,
    ProcessorInformation, SYSTEM_POWER_STATUS,
};

#[derive(Default)]
pub struct PowerSample {
    battery: Option<SYSTEM_POWER_STATUS>,
    device_name: Option<String>,
    batteries: Option<Vec<super::Battery>>,
    mhz: Option<u32>,
}

impl PowerSample {
    pub(crate) fn device_name(&mut self) -> &str {
        self.device_name
            .get_or_insert_with(|| super::battery::device_name().unwrap_or_default())
    }

    pub(crate) fn batteries(&mut self) -> &[super::Battery] {
        self.batteries
            .get_or_insert_with(|| super::battery::status().unwrap_or_default())
    }

    pub fn battery(&mut self) -> Result<SYSTEM_POWER_STATUS> {
        if let Some(status) = self.battery {
            return Ok(status);
        }
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: status is a writable, initialized record borrowed only during the call.
        unsafe {
            GetSystemPowerStatus(&mut status)?;
        }
        self.battery = Some(status);
        Ok(status)
    }

    pub fn mhz(&mut self) -> Result<u32> {
        if let Some(value) = self.mhz {
            return Ok(value);
        }
        let mut records = vec![PROCESSOR_POWER_INFORMATION::default(); super::cpu::count()?];
        let bytes = u32::try_from(size_of_val(records.as_slice()))?;
        // SAFETY: ProcessorInformation takes no input and writes one record per processor
        // to the contiguous, initialized array whose byte capacity is passed here.
        unsafe {
            CallNtPowerInformation(
                ProcessorInformation,
                None,
                0,
                Some(records.as_mut_ptr().cast()),
                bytes,
            )
            .ok()?;
        }
        let value = records[0].CurrentMhz;
        self.mhz = Some(value);
        Ok(value)
    }
}
