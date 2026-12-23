use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
};
use windows::Win32::{
    Foundation::ERROR_BUFFER_OVERFLOW,
    NetworkManagement::IpHelper::{
        GAA_FLAG_INCLUDE_GATEWAYS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    },
    Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
    },
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Ip,
    Mask,
    Gateway4,
    Gateway6,
}

#[derive(Default)]
pub(super) struct AddressesForInterface {
    local: Option<(Ipv4Addr, u8)>,
    gateway4: Option<Ipv4Addr>,
    gateway6: Option<Ipv6Addr>,
}

pub(super) type Addresses = HashMap<u32, AddressesForInterface>;

impl AddressesForInterface {
    pub fn value(&self, kind: Kind) -> String {
        match kind {
            Kind::Ip => self.local.map(|(ip, _)| ip.to_string()),
            Kind::Mask => self.local.map(|(_, prefix)| {
                Ipv4Addr::from(
                    u32::MAX
                        .checked_shl(32 - u32::from(prefix.min(32)))
                        .unwrap_or_default(),
                )
                .to_string()
            }),
            Kind::Gateway4 => self.gateway4.map(|ip| ip.to_string()),
            Kind::Gateway6 => self.gateway6.map(|ip| ip.to_string()),
        }
        .unwrap_or_default()
    }
}

pub(super) fn load() -> Addresses {
    let mut bytes = 15 * 1024u32;
    for _ in 0..3 {
        if bytes == 0 || bytes > 32 * 1024 * 1024 {
            break;
        }
        let mut buffer = vec![
            IP_ADAPTER_ADDRESSES_LH::default();
            (bytes as usize).div_ceil(size_of::<IP_ADAPTER_ADDRESSES_LH>())
        ];
        let mut cursor = buffer.as_mut_ptr();
        // SAFETY: The allocation has the required alignment and at least the supplied byte length.
        let status = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0.into(),
                GAA_FLAG_INCLUDE_GATEWAYS,
                None,
                Some(cursor),
                &mut bytes,
            )
        };
        if status == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if status != 0 {
            break;
        }
        let mut output = HashMap::new();
        // SAFETY: All list links and socket addresses come from a successful synchronous call.
        // The buffer stays fixed and alive until the last address is copied into an owned value.
        unsafe {
            let address = |socket: SOCKET_ADDRESS| {
                let length = usize::try_from(socket.iSockaddrLength).ok()?;
                if socket.lpSockaddr.is_null() || length < size_of::<u16>() {
                    return None;
                }
                match socket.lpSockaddr.cast::<u16>().read_unaligned() {
                    x if x == AF_INET.0 && length >= size_of::<SOCKADDR_IN>() => {
                        let v = socket.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned();
                        Some(IpAddr::V4(Ipv4Addr::from(
                            v.sin_addr.S_un.S_addr.to_ne_bytes(),
                        )))
                    }
                    x if x == AF_INET6.0 && length >= size_of::<SOCKADDR_IN6>() => {
                        let v = socket.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned();
                        Some(IpAddr::V6(Ipv6Addr::from(v.sin6_addr.u.Byte)))
                    }
                    _ => None,
                }
            };
            while let Some(row) = cursor.as_ref() {
                let mut data = AddressesForInterface::default();
                let mut local = row.FirstUnicastAddress;
                while let Some(item) = local.as_ref() {
                    if let Some(IpAddr::V4(ip)) = address(item.Address)
                        && data.local.is_none_or(|(prev, _)| ip < prev)
                    {
                        data.local = Some((ip, item.OnLinkPrefixLength));
                    }
                    local = item.Next;
                }
                let mut gateway = row.FirstGatewayAddress;
                while let Some(item) = gateway.as_ref() {
                    match address(item.Address) {
                        Some(IpAddr::V4(ip)) => {
                            data.gateway4.get_or_insert(ip);
                        }
                        Some(IpAddr::V6(ip)) => {
                            data.gateway6.get_or_insert(ip);
                        }
                        None => {}
                    }
                    gateway = item.Next;
                }
                output.insert(row.Anonymous1.Anonymous.IfIndex, data);
                cursor = row.Next;
            }
        }
        return output;
    }
    HashMap::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_lengths_and_dual_stack_gateways_are_independent() {
        let mut data = AddressesForInterface {
            local: None,
            gateway4: Some(Ipv4Addr::new(192, 0, 2, 1)),
            gateway6: Some(Ipv6Addr::LOCALHOST),
        };
        for (prefix, expected) in [
            (0, "0.0.0.0"),
            (21, "255.255.248.0"),
            (32, "255.255.255.255"),
        ] {
            data.local = Some((Ipv4Addr::LOCALHOST, prefix));
            assert_eq!(data.value(Kind::Mask), expected);
        }
        assert_eq!(data.value(Kind::Gateway4), "192.0.2.1");
        assert_eq!(data.value(Kind::Gateway6), "::1");
    }
    #[test]
    fn windows_loopback_address_uses_network_byte_order() {
        let all = load();
        assert!(
            all.values()
                .any(|a| a.local.is_some_and(|(ip, _)| ip.is_loopback()))
        );
    }
}
