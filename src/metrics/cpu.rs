mod topology;
use anyhow::{Context, Result, ensure};
pub(crate) use topology::CpuInfo;
use windows::{
    Wdk::System::SystemInformation::{
        NtQuerySystemInformation, SystemProcessorPerformanceInformation,
    },
    Win32::{
        Foundation::FILETIME,
        System::{
            SystemInformation::{
                GetLogicalProcessorInformationEx, RelationAll,
                SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            },
            Threading::{ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetSystemTimes},
            WindowsProgramming::SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION,
        },
    },
};

#[derive(Default)]
pub struct Times {
    topology: Option<topology::Topology>,
    total: Option<(u64, u64)>,
    cores: Option<Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>>,
}

pub(super) fn count() -> Result<usize> {
    // SAFETY: ALL_PROCESSOR_GROUPS is a valid group selector with no output pointers.
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
    ensure!(count > 0, "no active processors");
    Ok(count as usize)
}

fn split_records(mut records: &[u8]) -> Result<Vec<&[u8]>> {
    let mut entries = Vec::new();
    let offset = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size);
    while !records.is_empty() {
        let size = records
            .get(offset..offset + 4)
            .context("truncated core header")?;
        let size = u32::from_ne_bytes(size.try_into()?) as usize;
        ensure!(
            size >= offset + 4 && size <= records.len(),
            "invalid core record size"
        );
        entries.push(&records[..size]);
        records = &records[size..];
    }
    ensure!(!entries.is_empty(), "no processor records");
    Ok(entries)
}

fn topology() -> Result<topology::Topology> {
    let mut length = 0;
    // SAFETY: the null-buffer size query writes only to length.
    unsafe {
        let _ = GetLogicalProcessorInformationEx(RelationAll, None, &mut length);
    }
    ensure!(length > 0, "missing processor topology");
    let mut data = vec![0u64; (length as usize).div_ceil(size_of::<u64>())];
    // SAFETY: the aligned buffer holds at least length bytes. Only the returned bytes are read.
    let records = unsafe {
        GetLogicalProcessorInformationEx(RelationAll, Some(data.as_mut_ptr().cast()), &mut length)?;
        ensure!(
            length as usize <= size_of_val(data.as_slice()),
            "invalid processor topology length"
        );
        std::slice::from_raw_parts(data.as_ptr().cast(), length as usize)
    };
    topology::Topology::parse(records)
}

fn all_cores() -> Result<Vec<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>> {
    let mut cores = vec![SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION::default(); count()?];
    let bytes = u32::try_from(size_of_val(cores.as_slice()))?;
    let mut returned = 0;
    // SAFETY: the information class matches the initialized output array. Both outputs are
    // writable throughout the call, and bytes is the exact checked size of the array.
    unsafe {
        NtQuerySystemInformation(
            SystemProcessorPerformanceInformation,
            cores.as_mut_ptr().cast(),
            bytes,
            &mut returned,
        )
        .ok()?;
    }
    let stride = size_of::<SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION>();
    ensure!(
        returned <= bytes && (returned as usize).is_multiple_of(stride),
        "unexpected processor information size"
    );
    cores.truncate(returned as usize / stride);
    Ok(cores)
}

fn aggregate() -> Result<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: all three outputs are distinct live FILETIME values.
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user))? };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Ok((ticks(idle), ticks(kernel) + ticks(user)))
}

impl Times {
    fn at(&mut self, index: usize) -> Result<(u64, u64)> {
        if index == 0 {
            if let Some(pair) = self.total {
                return Ok(pair);
            }
            return Ok(*self.total.insert(aggregate()?));
        }
        let cores = match &self.cores {
            Some(cores) => cores,
            None => self.cores.insert(all_cores()?),
        };
        let row = cores.get(index - 1).with_context(|| {
            format!(
                "Processor={index} exceeds {} logical processors",
                cores.len()
            )
        })?;
        Ok((
            row.IdleTime as u64,
            row.KernelTime as u64 + row.UserTime as u64,
        ))
    }
}

pub struct Cpu {
    index: usize,
    previous: Option<(u64, u64)>,
}

impl Cpu {
    pub fn new(index: usize) -> Self {
        Self {
            index,
            previous: None,
        }
    }

    pub fn inherit(&mut self, previous: &Self) {
        if previous.index == self.index {
            self.previous = previous.previous;
        }
    }

    pub fn read(&mut self, snapshot: &mut Times) -> Result<f64> {
        let (idle, total) = snapshot.at(self.index)?;
        let Some((last_idle, last_total)) = self.previous.replace((idle, total)) else {
            return Ok(0.);
        };
        let elapsed = total.saturating_sub(last_total);
        let busy = elapsed.saturating_sub(idle.saturating_sub(last_idle));
        Ok(100. * busy as f64 / elapsed.max(1) as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_topology_uses_each_record_size_and_rejects_truncated_data() -> Result<()> {
        let mut data = [0u8; 40];
        data[4..8].copy_from_slice(&16u32.to_ne_bytes());
        data[20..24].copy_from_slice(&24u32.to_ne_bytes());
        assert_eq!(split_records(&data)?, [&data[..16], &data[16..]]);
        assert!(split_records(&data[..39]).is_err());
        assert!(split_records(&data[..17]).is_err());
        assert!(split_records(&[0; 8]).is_err());
        Ok(())
    }

    #[test]
    fn same_snapshot_with_independent_sampling_intervals() -> Result<()> {
        let (mut fast, mut slow) = (Cpu::new(0), Cpu::new(0));
        let mut sample = Times {
            total: Some((200, 300)),
            ..Times::default()
        };
        assert_eq!(fast.read(&mut sample)?, 0.);
        assert_eq!(slow.read(&mut sample)?, 0.);
        sample.total = Some((275, 400));
        assert_eq!(fast.read(&mut sample)?, 25.);
        sample.total = Some((300, 500));
        assert_eq!(fast.read(&mut sample)?, 75.);
        assert_eq!(slow.read(&mut sample)?, 50.);
        Ok(())
    }

    #[test]
    fn indices_are_one_based_and_use_per_processor_idle_time() -> Result<()> {
        let mut cores = all_cores()?;
        assert!(!cores.is_empty());
        let mut first = Cpu::new(1);
        let mut info = Times {
            cores: Some(cores.clone()),
            ..Times::default()
        };
        assert_eq!(first.read(&mut info)?, 0.);
        cores[0].IdleTime += 30;
        cores[0].KernelTime += 80;
        cores[0].UserTime += 20;
        info.cores = Some(cores);
        assert_eq!(first.read(&mut info)?, 70.);
        assert!(Cpu::new(usize::MAX).read(&mut info).is_err());
        Ok(())
    }
}
