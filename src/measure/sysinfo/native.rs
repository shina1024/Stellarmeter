use anyhow::{Result, ensure};
use windows::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        System::{
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::{
                GetNativeSystemInfo, GetTickCount64, OSVERSIONINFOW, PROCESSOR_ARCHITECTURE_AMD64,
                PROCESSOR_ARCHITECTURE_ARM64, PROCESSOR_ARCHITECTURE_IA64, SYSTEM_INFO,
            },
            Time::{GetTimeZoneInformation, TIME_ZONE_ID_INVALID, TIME_ZONE_INFORMATION},
        },
        UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
    },
    core::w,
};

pub(super) fn bits_and_pagesize() -> (u32, u32) {
    let mut info = SYSTEM_INFO::default();
    // SAFETY: the Windows call populates the live output, including its architecture union.
    let arch = unsafe {
        GetNativeSystemInfo(&mut info);
        info.Anonymous.Anonymous.wProcessorArchitecture
    };
    let bits = if matches!(
        arch,
        PROCESSOR_ARCHITECTURE_AMD64 | PROCESSOR_ARCHITECTURE_ARM64 | PROCESSOR_ARCHITECTURE_IA64
    ) {
        64
    } else {
        32
    };
    (bits, info.dwPageSize)
}

pub(super) fn idle() -> Result<f64> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        ..LASTINPUTINFO::default()
    };
    // SAFETY: cbSize describes this writable structure, and the tick query takes no pointers.
    let now = unsafe {
        GetLastInputInfo(&mut info).ok()?;
        GetTickCount64() as u32
    };
    Ok(f64::from(now.wrapping_sub(info.dwTime) / 1000))
}

pub(super) fn timezone() -> Result<(u32, TIME_ZONE_INFORMATION)> {
    let mut info = TIME_ZONE_INFORMATION::default();
    // SAFETY: the output is local and writable for the duration of the call.
    let status = unsafe { GetTimeZoneInformation(&mut info) };
    ensure!(status != TIME_ZONE_ID_INVALID, "time zone is unavailable");
    Ok((status, info))
}

pub(super) fn string(buf: &[u16]) -> String {
    String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(buf.len())])
}

pub(super) fn version(product: bool) -> Result<String> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
        ..OSVERSIONINFOW::default()
    };
    // SAFETY: the version record is sized and valid until the native query returns.
    unsafe {
        RtlGetVersion(&mut info).ok()?;
    }
    let eleven = info.dwMajorVersion >= 10 && info.dwBuildNumber >= 22000;
    if !product {
        return Ok(if eleven {
            "Windows 11".into()
        } else if info.dwMajorVersion == 10 {
            "Windows 10".into()
        } else {
            format!("Windows {}.{}", info.dwMajorVersion, info.dwMinorVersion)
        });
    }
    let mut name = [0u16; 256];
    let mut bytes = size_of_val(&name) as u32;
    // SAFETY: both keys are terminated constants and bytes is the capacity of the UTF-16 output.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
            w!("ProductName"),
            RRF_RT_REG_SZ,
            None,
            Some(name.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
        .ok()?;
    }
    let value = string(&name);
    Ok(if eleven {
        value.replacen("Windows 10", "Windows 11", 1)
    } else {
        value
    })
}
