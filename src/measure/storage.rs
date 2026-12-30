use crate::ini::Options;
use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW},
        UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW},
    },
    core::{HSTRING, PCWSTR},
};

pub enum Storage {
    Disk(Disk),
    Unassigned { kind: bool, label: bool },
    Count,
    Size,
}

pub struct Disk {
    root: HSTRING,
    total: bool,
    label: bool,
    kind: bool,
    quota: bool,
    ignore_removable: bool,
}

impl Storage {
    pub fn disk(options: &Options) -> Result<Self> {
        let raw = options.get("drive").map_or("C:", String::as_str);
        let drive = raw.trim_end_matches(['\\', '/']).trim_end_matches(':');
        if drive.is_empty() {
            return Ok(Self::Unassigned {
                kind: !raw.is_empty() && crate::section::enabled(options, "type"),
                label: crate::section::enabled(options, "label"),
            });
        }
        ensure!(
            drive.len() == 1 && drive.starts_with(|c: char| c.is_ascii_alphabetic()),
            "expected a drive letter, got {raw}"
        );
        let enabled = |key, default| crate::section::enabled_or(options, key, default);
        Ok(Self::Disk(Disk {
            root: HSTRING::from(format!("{drive}:\\")),
            total: enabled("total", false),
            label: enabled("label", false),
            kind: enabled("type", false),
            quota: enabled("diskquota", true),
            ignore_removable: enabled("ignoreremovable", true),
        }))
    }

    pub fn recycle(options: &Options, source: &str) -> Self {
        let raw = options.get("recycletype").map(String::as_str).unwrap_or("");
        match raw.to_ascii_lowercase().as_str() {
            "" | "count" => Self::Count,
            "size" => Self::Size,
            _ => {
                super::invalid_enum(source, "RecycleType", raw);
                Self::Count
            }
        }
    }

    pub fn read(
        &self,
        bin: &mut Option<SHQUERYRBINFO>,
        text: &mut Option<String>,
    ) -> Result<(f64, f64)> {
        match self {
            Self::Disk(disk) => disk.read(text),
            Self::Unassigned { kind: true, .. } => {
                *text = Some("Removed".into());
                Ok((1., 7.))
            }
            Self::Unassigned { kind: false, label } => {
                *text = label.then(String::new);
                Ok((0., 0.))
            }
            Self::Count | Self::Size => {
                let info = if let Some(info) = bin {
                    info
                } else {
                    let mut info = SHQUERYRBINFO {
                        cbSize: size_of::<SHQUERYRBINFO>() as u32,
                        ..Default::default()
                    };
                    // SAFETY: a null root selects all drives. The sized output remains live during the query.
                    unsafe {
                        SHQueryRecycleBinW(PCWSTR::null(), &mut info)?;
                    }
                    bin.insert(info)
                };
                let raw = if matches!(self, Self::Count) {
                    info.i64NumItems
                } else {
                    info.i64Size
                };
                Ok((raw as f64, 1.))
            }
        }
    }
}

impl Disk {
    fn read(&self, text: &mut Option<String>) -> Result<(f64, f64)> {
        // SAFETY: root owns the terminated UTF-16 path. Each synchronous Win32 call
        // receives distinct initialized outputs or a slice with its actual length.
        unsafe {
            let kind = GetDriveTypeW(&self.root);
            if self.kind {
                let (name, code) = match kind {
                    0 | 1 => ("Removed", 1.),
                    2 => ("Removable", 3.),
                    3 => ("Fixed", 4.),
                    4 => ("Network", 5.),
                    5 => ("CDRom", 6.),
                    6 => ("Ram", 7.),
                    _ => ("Error", 0.),
                };
                *text = Some(name.into());
                return Ok((code, 7.));
            }
            if kind <= 1 || (self.ignore_removable && kind == 2) {
                return Ok((0., 0.));
            }
            if self.label {
                let mut name = [0u16; 261];
                GetVolumeInformationW(&self.root, Some(&mut name), None, None, None, None)?;
                let len = name.iter().position(|c| *c == 0).unwrap_or(name.len());
                *text = Some(String::from_utf16_lossy(&name[..len]));
            }
            if kind == 5 {
                return Ok((0., 0.));
            }
            let (mut available, mut total, mut free) = (0, 0, 0);
            GetDiskFreeSpaceExW(
                &self.root,
                Some(&mut available),
                Some(&mut total),
                Some(&mut free),
            )?;
            let value = if self.total {
                total
            } else if self.quota {
                available
            } else {
                free
            };
            Ok((value as f64, total as f64))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_recycle_type_falls_back_and_logs() {
        let storage = Storage::recycle(
            &Options::from([("recycletype".into(), "Bogus".into())]),
            "recycle-fallback-test",
        );
        assert!(matches!(storage, Storage::Count));
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "recycle-fallback-test" && message == "RecycleType=Bogus is not valid"
                })
        );
    }
}
