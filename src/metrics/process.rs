use super::Sample;
use anyhow::Result;
use std::collections::HashSet;
use windows::{
    Win32::{
        Foundation::ERROR_NO_MORE_FILES,
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    },
    core::Owned,
};

fn snapshot() -> Result<HashSet<String>> {
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut names = HashSet::new();
    // SAFETY: the snapshot is newly owned, closed once by Owned, and the sized entry
    // remains writable and in scope for every synchronous enumeration call.
    unsafe {
        let snapshot = Owned::new(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
        let mut next = Process32FirstW(*snapshot, &mut entry);
        loop {
            match next {
                Ok(()) => {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    names.insert(String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase());
                }
                Err(error) if error.code() == ERROR_NO_MORE_FILES.to_hresult() => break,
                Err(error) => return Err(error.into()),
            }
            next = Process32NextW(*snapshot, &mut entry);
        }
    }
    Ok(names)
}

impl Sample {
    pub fn process_running(&mut self, name: &str) -> Result<bool> {
        if self.processes.is_none() {
            self.processes = Some(snapshot()?);
        }
        Ok(self
            .processes
            .as_ref()
            .is_some_and(|names| names.contains(name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_snapshot_is_reused_for_the_same_update() -> Result<()> {
        let mut sample = Sample::default();
        let exe = std::env::current_exe()?;
        let name = exe.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(sample.process_running(&name)?);
        sample.processes.as_mut().unwrap().remove(&name);
        assert!(!sample.process_running(&name)?);
        assert!(Sample::default().process_running(&name)?);
        Ok(())
    }
}
