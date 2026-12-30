use super::shared_memory;
use crate::ini::Options;
use anyhow::Result;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, INFINITE, ReleaseMutex, WaitForSingleObject},
    },
    core::PCWSTR,
};

const MAPPING: &str = "CoreTempMappingObjectEx";
const MUTEX: &str = "CoreTempMutexObject";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Temperature,
    MaxTemperature,
    TjMax,
    Load,
    Vid,
    CpuSpeed,
    BusSpeed,
    BusMultiplier,
    CpuName,
    CoreSpeed,
    CoreBusMultiplier,
    Tdp,
    Power,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CoreTempSharedDataEx {
    ui_load: [u32; 256],
    ui_tj_max: [u32; 128],
    ui_core_count: u32,
    ui_cpu_count: u32,
    f_temp: [f32; 256],
    f_vid: f32,
    f_cpu_speed: f32,
    f_fsb_speed: f32,
    f_multiplier: f32,
    s_cpu_name: [u8; 100],
    uc_fahrenheit: u8,
    uc_delta_to_tj_max: u8,
    uc_tdp_supported: u8,
    uc_power_supported: u8,
    ui_struct_version: u32,
    ui_tdp: [u32; 128],
    f_power: [f32; 128],
    f_multipliers: [f32; 256],
}

impl Default for CoreTempSharedDataEx {
    fn default() -> Self {
        Self {
            ui_load: [0; 256],
            ui_tj_max: [0; 128],
            ui_core_count: 0,
            ui_cpu_count: 0,
            f_temp: [0.0; 256],
            f_vid: 0.0,
            f_cpu_speed: 0.0,
            f_fsb_speed: 0.0,
            f_multiplier: 0.0,
            s_cpu_name: [0; 100],
            uc_fahrenheit: 0,
            uc_delta_to_tj_max: 0,
            uc_tdp_supported: 0,
            uc_power_supported: 0,
            ui_struct_version: 0,
            ui_tdp: [0; 128],
            f_power: [0.0; 128],
            f_multipliers: [0.0; 256],
        }
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle came from CreateMutexW and is closed once here.
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct MutexGuard(HANDLE);

impl Drop for MutexGuard {
    fn drop(&mut self) {
        // SAFETY: WaitForSingleObject granted ownership and the mutex is released once here.
        unsafe {
            let _ = ReleaseMutex(self.0);
        }
    }
}

pub struct CoreTemp {
    kind: Kind,
    index: usize,
}

impl CoreTemp {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let kind = match opts.get("coretemptype") {
            None => Kind::Temperature,
            Some(raw) => {
                let raw = raw.trim();
                match raw.to_ascii_lowercase().as_str() {
                    "temperature" => Kind::Temperature,
                    "maxtemperature" => Kind::MaxTemperature,
                    "tjmax" => Kind::TjMax,
                    "load" => Kind::Load,
                    "vid" => Kind::Vid,
                    "cpuspeed" => Kind::CpuSpeed,
                    "busspeed" => Kind::BusSpeed,
                    "busmultiplier" => Kind::BusMultiplier,
                    "cpuname" => Kind::CpuName,
                    "corespeed" => Kind::CoreSpeed,
                    "corebusmultiplier" => Kind::CoreBusMultiplier,
                    "tdp" => Kind::Tdp,
                    "power" => Kind::Power,
                    _ => {
                        crate::debug::push_log(
                            "Warning",
                            source.to_owned(),
                            format!("CoreTemp: CoreTempType={raw} is not valid"),
                        );
                        Kind::Temperature
                    }
                }
            }
        };
        let index = opts
            .get("coretempindex")
            .map(|value| crate::measure::string::read_int(value, 0))
            .and_then(|value| usize::try_from(value).ok())
            .unwrap_or(0);
        Ok(Self { kind, index })
    }

    pub fn read(&self) -> (f64, f64, Option<String>) {
        let Some(data) = read_shared() else {
            let (value, text) = missing(self.kind);
            return (value, 1.0, text);
        };
        let (value, text) = value(self.kind, self.index, &data);
        (value, 1.0, text)
    }
}

fn read_shared() -> Option<CoreTempSharedDataEx> {
    let name: Vec<u16> = MUTEX.encode_utf16().chain([0]).collect();
    // SAFETY: name is a live NUL-terminated UTF-16 string.
    let mutex = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }.ok()?;
    let mutex = OwnedHandle(mutex);
    // SAFETY: mutex is a live handle and INFINITE waits for ownership.
    let wait = unsafe { WaitForSingleObject(mutex.0, INFINITE) };
    if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
        return None;
    }
    let _guard = MutexGuard(mutex.0);
    shared_memory::read::<CoreTempSharedDataEx>(MAPPING)
}

fn missing(kind: Kind) -> (f64, Option<String>) {
    let text = match kind {
        Kind::Vid => Some("0.0000".into()),
        Kind::CpuName => Some(String::new()),
        _ => None,
    };
    (0.0, text)
}

fn value(kind: Kind, index: usize, data: &CoreTempSharedDataEx) -> (f64, Option<String>) {
    match kind {
        Kind::Temperature => (
            f64::from(data.f_temp.get(index).copied().unwrap_or(0.0)),
            None,
        ),
        Kind::MaxTemperature => (f64::from(highest_temp(data)), None),
        Kind::TjMax => (
            f64::from(data.ui_tj_max.get(index).copied().unwrap_or(0)),
            None,
        ),
        Kind::Load => (
            f64::from(data.ui_load.get(index).copied().unwrap_or(0)),
            None,
        ),
        Kind::Vid => (
            f64::from(data.f_vid),
            Some(format!("{:.4}", f64::from(data.f_vid))),
        ),
        Kind::CpuSpeed => (f64::from(data.f_cpu_speed), None),
        Kind::BusSpeed => (f64::from(data.f_fsb_speed), None),
        Kind::BusMultiplier => (f64::from(data.f_multiplier), None),
        Kind::CpuName => (0.0, Some(cpu_name(&data.s_cpu_name))),
        Kind::CoreSpeed => {
            let multiplier = data.f_multipliers.get(index).copied().unwrap_or(0.0);
            (f64::from(multiplier * data.f_fsb_speed), None)
        }
        Kind::CoreBusMultiplier => (
            f64::from(data.f_multipliers.get(index).copied().unwrap_or(0.0)),
            None,
        ),
        Kind::Tdp => (
            f64::from(data.ui_tdp.get(index).copied().unwrap_or(0)),
            None,
        ),
        Kind::Power => (
            f64::from(data.f_power.get(index).copied().unwrap_or(0.0)),
            None,
        ),
    }
}

fn highest_temp(data: &CoreTempSharedDataEx) -> f32 {
    let mut temp = -255.0f32;
    let count = usize::try_from(data.ui_core_count)
        .unwrap_or(0)
        .min(data.f_temp.len());
    for core in &data.f_temp[..count] {
        if temp < *core {
            temp = *core;
        }
    }
    temp
}

fn cpu_name(bytes: &[u8; 100]) -> String {
    let length = bytes
        .iter()
        .position(|&byte| byte == 0)
        .unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..length]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    fn array<T: Copy + Default, const N: usize>(items: &[(usize, T)]) -> [T; N] {
        let mut values = [T::default(); N];
        for &(index, value) in items {
            values[index] = value;
        }
        values
    }

    fn name_array(name: &[u8]) -> [u8; 100] {
        let mut values = [0u8; 100];
        values[..name.len()].copy_from_slice(name);
        values
    }

    fn sample() -> CoreTempSharedDataEx {
        CoreTempSharedDataEx {
            ui_load: array(&[(1, 25)]),
            ui_tj_max: array(&[(1, 100)]),
            ui_core_count: 2,
            f_temp: array(&[(0, 42.5), (1, 55.0)]),
            f_vid: 1.23456,
            f_cpu_speed: 3600.0,
            f_fsb_speed: 100.0,
            f_multiplier: 36.0,
            s_cpu_name: name_array(b"Test CPU"),
            ui_tdp: array(&[(1, 65)]),
            f_power: array(&[(1, 33.5)]),
            f_multipliers: array(&[(1, 8.5)]),
            ..Default::default()
        }
    }

    #[test]
    fn coretemp_layout_matches_the_shared_memory_structure() {
        assert_eq!(size_of::<CoreTempSharedDataEx>(), 4740);
    }

    #[test]
    fn coretemp_parses_types_and_defaults_to_temperature() {
        let defaults = CoreTemp::parse(&Options::new(), "CoreTemp").unwrap();
        assert_eq!(defaults.kind, Kind::Temperature);
        assert_eq!(defaults.index, 0);

        for (value, expected) in [
            ("Temperature", Kind::Temperature),
            ("MaxTemperature", Kind::MaxTemperature),
            ("TjMax", Kind::TjMax),
            ("Load", Kind::Load),
            ("Vid", Kind::Vid),
            ("CpuSpeed", Kind::CpuSpeed),
            ("BusSpeed", Kind::BusSpeed),
            ("BusMultiplier", Kind::BusMultiplier),
            ("CpuName", Kind::CpuName),
            ("CoreSpeed", Kind::CoreSpeed),
            ("CoreBusMultiplier", Kind::CoreBusMultiplier),
            ("Tdp", Kind::Tdp),
            ("Power", Kind::Power),
            ("unknown", Kind::Temperature),
        ] {
            let opts = Options::from([
                ("coretemptype".into(), value.into()),
                ("coretempindex".into(), "2".into()),
            ]);
            let measure = CoreTemp::parse(&opts, "CoreTemp").unwrap();
            assert_eq!(measure.kind, expected);
            assert_eq!(measure.index, 2);
        }
    }

    #[test]
    fn coretemp_invalid_type_falls_back_and_logs() {
        let invalid = CoreTemp::parse(
            &Options::from([("coretemptype".into(), "Bogus".into())]),
            "coretemp-validation-test",
        )
        .unwrap();
        assert_eq!(invalid.kind, Kind::Temperature);
        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "coretemp-validation-test"
                && message == "CoreTemp: CoreTempType=Bogus is not valid"
        }));

        let empty = CoreTemp::parse(
            &Options::from([("coretemptype".into(), "".into())]),
            "coretemp-empty-validation-test",
        )
        .unwrap();
        assert_eq!(empty.kind, Kind::Temperature);
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "coretemp-empty-validation-test"
                        && message == "CoreTemp: CoreTempType= is not valid"
                })
        );

        let absent = CoreTemp::parse(&Options::new(), "coretemp-default-validation-test").unwrap();
        assert_eq!(absent.kind, Kind::Temperature);
        assert!(
            !crate::debug::test_log_entries()
                .iter()
                .any(|(source, _)| { source == "coretemp-default-validation-test" })
        );
    }

    #[test]
    fn coretemp_reads_all_values_and_formats_text() {
        let data = sample();
        assert_eq!(value(Kind::Temperature, 0, &data), (42.5, None));
        assert_eq!(value(Kind::MaxTemperature, 0, &data), (55.0, None));
        assert_eq!(value(Kind::TjMax, 1, &data), (100.0, None));
        assert_eq!(value(Kind::Load, 1, &data), (25.0, None));
        assert_eq!(
            value(Kind::Vid, 0, &data),
            (1.2345600128173828, Some("1.2346".into()))
        );
        assert_eq!(value(Kind::CpuSpeed, 0, &data), (3600.0, None));
        assert_eq!(value(Kind::BusSpeed, 0, &data), (100.0, None));
        assert_eq!(value(Kind::BusMultiplier, 0, &data), (36.0, None));
        assert_eq!(
            value(Kind::CpuName, 0, &data),
            (0.0, Some("Test CPU".into()))
        );
        assert_eq!(value(Kind::CoreSpeed, 1, &data), (850.0, None));
        assert_eq!(value(Kind::CoreBusMultiplier, 1, &data), (8.5, None));
        assert_eq!(value(Kind::Tdp, 1, &data), (65.0, None));
        assert_eq!(value(Kind::Power, 1, &data), (33.5, None));

        assert_eq!(value(Kind::Temperature, 300, &data), (0.0, None));
        assert_eq!(value(Kind::TjMax, 200, &data), (0.0, None));
        assert_eq!(value(Kind::CoreSpeed, 300, &data), (0.0, None));
    }

    #[test]
    fn coretemp_handles_empty_cores_and_missing_process_data() {
        let data = CoreTempSharedDataEx::default();
        assert_eq!(value(Kind::MaxTemperature, 0, &data), (-255.0, None));
        assert_eq!(missing(Kind::Vid), (0.0, Some("0.0000".into())));
        assert_eq!(missing(Kind::CpuName), (0.0, Some(String::new())));
        assert_eq!(missing(Kind::Temperature), (0.0, None));
    }
}
