use crate::com::Com;
use windows::Win32::{
    Foundation::ERROR_BUFFER_OVERFLOW,
    NetworkManagement::{
        IpHelper::{FIXED_INFO_W2KSP1, GetNetworkParams},
        NetManagement::{NetApiBufferFree, NetWkstaGetInfo, WKSTA_INFO_100},
    },
    Networking::NetworkListManager::{
        INetworkListManager, NLM_CONNECTIVITY_IPV4_INTERNET, NLM_CONNECTIVITY_IPV4_LOCALNETWORK,
        NLM_CONNECTIVITY_IPV6_INTERNET, NLM_CONNECTIVITY_IPV6_LOCALNETWORK, NetworkListManager,
    },
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};

pub(super) fn mask(name: &str) -> Option<i32> {
    Some(match name {
        "internet_connectivity" => {
            NLM_CONNECTIVITY_IPV4_INTERNET.0 | NLM_CONNECTIVITY_IPV6_INTERNET.0
        }
        "internet_connectivity_v4" => NLM_CONNECTIVITY_IPV4_INTERNET.0,
        "internet_connectivity_v6" => NLM_CONNECTIVITY_IPV6_INTERNET.0,
        "lan_connectivity" => -1,
        "lan_connectivity_v4" => NLM_CONNECTIVITY_IPV4_LOCALNETWORK.0,
        "lan_connectivity_v6" => NLM_CONNECTIVITY_IPV6_LOCALNETWORK.0,
        _ => return None,
    })
}

pub(super) fn connectivity() -> i32 {
    let Ok(_apartment) = Com::enter() else {
        return 0;
    };
    // SAFETY: The COM apartment outlives the local manager and its synchronous query.
    unsafe {
        let manager: windows::core::Result<INetworkListManager> =
            CoCreateInstance(&NetworkListManager, None, CLSCTX_ALL);
        manager
            .and_then(|m| m.GetConnectivity())
            .map_or(0, |flags| flags.0)
    }
}

pub(super) fn workgroup() -> String {
    let mut ptr = std::ptr::null_mut();
    // SAFETY: Level 100 returns a WKSTA_INFO_100. Copy the string before releasing its NetAPI buffer.
    unsafe {
        if NetWkstaGetInfo(None, 100, Some(&mut ptr)) != 0 || ptr.is_null() {
            return String::new();
        }
        let group = (*ptr.cast::<WKSTA_INFO_100>()).wki100_langroup;
        let name = if group.is_null() {
            String::new()
        } else {
            String::from_utf16_lossy(group.as_wide())
        };
        NetApiBufferFree(Some(ptr.cast()));
        name
    }
}

pub(super) fn parameter(key: &str) -> String {
    let mut bytes = size_of::<FIXED_INFO_W2KSP1>() as u32;
    for _ in 0..3 {
        if bytes == 0 || bytes > 1024 * 1024 {
            break;
        }
        let mut buffer = vec![
            FIXED_INFO_W2KSP1::default();
            (bytes as usize).div_ceil(size_of::<FIXED_INFO_W2KSP1>())
        ];
        // SAFETY: The aligned buffer covers the requested byte count. Its DNS pointers remain valid until it drops.
        unsafe {
            let status = GetNetworkParams(Some(buffer.as_mut_ptr()), &mut bytes);
            if status == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if status.0 != 0 {
                break;
            }
            let info = &buffer[0];
            let field: &[i8] = match key {
                "host_name" => &info.HostName,
                "domain_name" => &info.DomainName,
                _ => {
                    &info
                        .CurrentDnsServer
                        .as_ref()
                        .unwrap_or(&info.DnsServerList)
                        .IpAddress
                        .String
                }
            };
            let data = field
                .iter()
                .take_while(|&&v| v != 0)
                .map(|&v| v as u8)
                .collect::<Vec<_>>();
            return String::from_utf8_lossy(&data).into_owned();
        }
    }
    String::new()
}
