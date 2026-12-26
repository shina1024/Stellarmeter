use super::{Select, Traffic, wide};
use crate::ini::Options;
use anyhow::{Result, bail};
use windows::Win32::NetworkManagement::{
    IpHelper::{IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2},
    Ndis,
};

enum Property {
    Alias,
    Description,
    Guid,
    Type,
    State,
    Status,
    NetStatus,
    NetAdapterType,
    Receive,
    Transmit,
    Mac,
    Address(super::addresses::Kind),
}

pub struct Adapter {
    property: Property,
    interface: Select,
}

impl Adapter {
    pub fn active_net(kind: &str, name: &str) -> Option<Self> {
        let property = match kind {
            "netinterfacename" => Property::Alias,
            "netinterfaceid" => Property::Guid,
            "netadaptertype" => Property::NetAdapterType,
            "netstatus" => Property::NetStatus,
            _ => return None,
        };
        Some(Self {
            property,
            interface: Select::Name(name.to_owned()),
        })
    }

    pub fn parse(key: &str, opts: &Options) -> Result<Self> {
        let property = match key {
            "adapter_alias" => Property::Alias,
            "adapter_description" => Property::Description,
            "adapter_guid" => Property::Guid,
            "adapter_type" => Property::Type,
            "adapter_state" => Property::State,
            "adapter_status" => Property::Status,
            "adapter_receive_speed" => Property::Receive,
            "adapter_transmit_speed" => Property::Transmit,
            "mac_address" => Property::Mac,
            "ip_address" => Property::Address(super::addresses::Kind::Ip),
            "net_mask" => Property::Address(super::addresses::Kind::Mask),
            "gateway_address" | "gateway_address_v4" => {
                Property::Address(super::addresses::Kind::Gateway4)
            }
            "gateway_address_v6" => Property::Address(super::addresses::Kind::Gateway6),
            _ => bail!("unsupported SysInfoType {key}"),
        };
        let interface = match opts.get("sysinfodata").map(String::as_str) {
            None | Some("0" | "-1") => Select::Best,
            Some(s) => Select::parse(s),
        };
        Ok(Self {
            property,
            interface,
        })
    }

    pub fn read(&self, snapshot: &mut Option<Traffic>, text: &mut Option<String>) -> Result<f64> {
        let traffic = Traffic::snapshot(snapshot)?;
        let Some(row) = traffic.interfaces.iter().find(|r| {
            !matches!(&self.interface, Select::Name(name) if name.is_empty())
                && self.interface.matches(r, traffic.best)
        }) else {
            if matches!(
                self.property,
                Property::NetStatus | Property::NetAdapterType
            ) {
                *text = Some("Unknown".into());
                return Ok(if matches!(self.property, Property::NetStatus) {
                    4.
                } else {
                    1.
                });
            }
            if !matches!(self.property, Property::Receive | Property::Transmit) {
                *text = Some(String::new());
            }
            return Ok(0.);
        };
        let (number, label) = self.value(row, traffic);
        *text = label;
        Ok(number)
    }

    fn value(&self, row: &MIB_IF_ROW2, traffic: &Traffic) -> (f64, Option<String>) {
        let label = |s: String| (0., Some(s));
        let status = |n: i32, s: &str| (f64::from(n), Some(s.to_owned()));
        match self.property {
            Property::Address(kind) => label(
                traffic
                    .addresses
                    .get_or_init(super::addresses::load)
                    .get(&row.InterfaceIndex)
                    .map(|a| a.value(kind))
                    .unwrap_or_default(),
            ),
            Property::Alias => label(wide(&row.Alias)),
            Property::Description => label(wide(&row.Description)),
            Property::Guid => label(format!("{{{:?}}}", row.InterfaceGuid)),
            Property::Mac => label(
                row.PhysicalAddress
                    .iter()
                    .take(row.PhysicalAddressLength as usize)
                    .map(|v| format!("{v:02X}"))
                    .collect::<Vec<_>>()
                    .join("-"),
            ),
            Property::Receive => (row.ReceiveLinkSpeed as f64, None),
            Property::Transmit => (row.TransmitLinkSpeed as f64, None),
            Property::Type => (
                f64::from(row.Type),
                Some(
                    match row.Type {
                        IF_TYPE_ETHERNET_CSMACD => "Ethernet",
                        IF_TYPE_IEEE80211 => "Wireless",
                        _ => "Other",
                    }
                    .into(),
                ),
            ),
            Property::State => match row.MediaConnectState {
                Ndis::MediaConnectStateConnected => status(1, "Connected"),
                Ndis::MediaConnectStateDisconnected => status(-1, "Disconnected"),
                _ => status(0, "Unknown"),
            },
            Property::NetStatus => match row.OperStatus {
                Ndis::IfOperStatusUp => status(1, "Up"),
                Ndis::IfOperStatusDown => status(2, "Down"),
                Ndis::IfOperStatusTesting => status(3, "Testing"),
                Ndis::IfOperStatusDormant => status(5, "Dormant"),
                Ndis::IfOperStatusNotPresent => status(6, "NotPresent"),
                Ndis::IfOperStatusLowerLayerDown => status(7, "LowerLayerDown"),
                _ => status(4, "Unknown"),
            },
            Property::NetAdapterType => {
                let label = match row.Type {
                    IF_TYPE_ETHERNET_CSMACD => "Ethernet",
                    IF_TYPE_IEEE80211 => "Wireless80211",
                    23 => "Ppp",
                    24 => "Loopback",
                    131 => "Tunnel",
                    243 => "Wwanpp",
                    244 => "Wwanpp2",
                    _ => "Unknown",
                };
                (f64::from(row.Type), Some(label.into()))
            }
            Property::Status => match row.OperStatus {
                Ndis::IfOperStatusNotPresent => status(-3, "Not Present"),
                Ndis::IfOperStatusLowerLayerDown => status(-2, "Lower Layer Down"),
                Ndis::IfOperStatusDown => status(-1, "Down"),
                Ndis::IfOperStatusUp => status(1, "Up"),
                Ndis::IfOperStatusDormant => status(2, "Dormant"),
                Ndis::IfOperStatusTesting => status(3, "Testing"),
                _ => status(0, "Unknown"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn disconnected_adapter_remains_queryable_by_name_index_and_best_route() -> Result<()> {
        let mut row = MIB_IF_ROW2 {
            InterfaceIndex: 8,
            Type: 71,
            MediaConnectState: Ndis::MediaConnectStateDisconnected,
            OperStatus: Ndis::IfOperStatusLowerLayerDown,
            PhysicalAddressLength: 6,
            ReceiveLinkSpeed: 1000000,
            TransmitLinkSpeed: 1234,
            ..Default::default()
        };
        row.Alias[..5].copy_from_slice(&"Wi-Fi".encode_utf16().collect::<Vec<_>>());
        row.Description[..4].copy_from_slice(&"Test".encode_utf16().collect::<Vec<_>>());
        row.PhysicalAddress[..6].copy_from_slice(&[1, 255, 0, 8, 10, 23]);
        let mut snapshot = Some(Traffic {
            when: Instant::now(),
            best: 8,
            addresses: Default::default(),
            interfaces: vec![MIB_IF_ROW2::default(), row],
        });
        for (key, selector, value, label) in [
            ("adapter_type", "Best", 71., Some("Wireless")),
            ("adapter_state", "8", -1., Some("Disconnected")),
            ("adapter_status", "test", -2., Some("Lower Layer Down")),
            ("adapter_alias", "wi-fi", 0., Some("Wi-Fi")),
            ("adapter_description", "0", 0., Some("Test")),
            (
                "adapter_guid",
                "8",
                0.,
                Some("{00000000-0000-0000-0000-000000000000}"),
            ),
            ("mac_address", "Best", 0., Some("01-FF-00-08-0A-17")),
            ("adapter_receive_speed", "8", 1000000., None),
            ("adapter_transmit_speed", "8", 1234., None),
            ("adapter_alias", "missing", 0., Some("")),
        ] {
            let adapter = Adapter::parse(
                key,
                &Options::from([("sysinfodata".into(), selector.into())]),
            )?;
            let mut text = None;
            assert_eq!(adapter.read(&mut snapshot, &mut text)?, value, "{key}");
            assert_eq!(text.as_deref(), label, "{key}");
        }
        for (kind, value, label) in [
            ("netstatus", 7., "LowerLayerDown"),
            ("netadaptertype", 71., "Wireless80211"),
            ("netinterfacename", 0., "Wi-Fi"),
            (
                "netinterfaceid",
                0.,
                "{00000000-0000-0000-0000-000000000000}",
            ),
        ] {
            let adapter = Adapter::active_net(kind, "test").unwrap();
            let mut text = None;
            assert_eq!(adapter.read(&mut snapshot, &mut text)?, value, "{kind}");
            assert_eq!(text.as_deref(), Some(label), "{kind}");
        }
        Ok(())
    }
}
