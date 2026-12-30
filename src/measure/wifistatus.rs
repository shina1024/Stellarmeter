use crate::ini::Options;
use anyhow::Result;
use core::ffi::c_void;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HANDLE,
    Globalization::{CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar},
    NetworkManagement::WiFi::{
        DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_80211_SHARED_KEY, DOT11_AUTH_ALGO_RSNA,
        DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA, DOT11_AUTH_ALGO_WPA_NONE,
        DOT11_AUTH_ALGO_WPA_PSK, DOT11_AUTH_ALGO_WPA3, DOT11_AUTH_ALGO_WPA3_SAE,
        DOT11_AUTH_ALGORITHM, DOT11_CIPHER_ALGO_BIP, DOT11_CIPHER_ALGO_CCMP,
        DOT11_CIPHER_ALGO_GCMP, DOT11_CIPHER_ALGO_NONE, DOT11_CIPHER_ALGO_TKIP,
        DOT11_CIPHER_ALGO_WEP, DOT11_CIPHER_ALGO_WEP40, DOT11_CIPHER_ALGO_WEP104,
        DOT11_CIPHER_ALGO_WPA_USE_GROUP, DOT11_CIPHER_ALGORITHM, DOT11_PHY_TYPE, WLAN_API_VERSION,
        WLAN_AVAILABLE_NETWORK, WLAN_AVAILABLE_NETWORK_LIST, WLAN_CONNECTION_ATTRIBUTES,
        WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WLAN_INTERFACE_STATE, WlanCloseHandle,
        WlanEnumInterfaces, WlanFreeMemory, WlanGetAvailableNetworkList, WlanOpenHandle,
        WlanQueryInterface, dot11_phy_type_dmg, dot11_phy_type_dsss, dot11_phy_type_eht,
        dot11_phy_type_erp, dot11_phy_type_fhss, dot11_phy_type_he, dot11_phy_type_hrdsss,
        dot11_phy_type_ht, dot11_phy_type_irbaseband, dot11_phy_type_ofdm, dot11_phy_type_vht,
        wlan_interface_state_authenticating, wlan_interface_state_connected,
        wlan_intf_opcode_current_connection,
    },
};

const UPDATE_RATE: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InfoType {
    Unknown,
    Ssid,
    Encryption,
    Auth,
    List,
    Phy,
    Quality,
    TxRate,
    RxRate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Config {
    info_type: InfoType,
    intf_id: i32,
    list_style: u8,
    list_limit: usize,
}

impl Config {
    fn parse(opts: &Options, source: &str) -> Self {
        let info_raw = opts.get("wifiinfotype").map(String::as_str).unwrap_or("");
        let info_type = match info_raw.to_ascii_uppercase().as_str() {
            "SSID" => InfoType::Ssid,
            "ENCRYPTION" => InfoType::Encryption,
            "AUTH" => InfoType::Auth,
            "LIST" => InfoType::List,
            "PHY" => InfoType::Phy,
            "QUALITY" => InfoType::Quality,
            "TXRATE" => InfoType::TxRate,
            "RXRATE" => InfoType::RxRate,
            "" => InfoType::Unknown,
            _ => {
                crate::measure::invalid_enum(source, "WifiInfoType", info_raw);
                InfoType::Unknown
            }
        };
        let intf_id = opts
            .get("wifiintfid")
            .map_or(0, |value| crate::measure::string::read_int(value, 0));
        let list_style_raw = opts
            .get("wifiliststyle")
            .map_or(0, |value| crate::measure::string::read_int(value, 0));
        let list_style = if (0..=7).contains(&list_style_raw) {
            list_style_raw as u8
        } else {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!("WifiStatus: WifiListStyle={list_style_raw} is not valid"),
            );
            0
        };
        let list_limit_raw = opts
            .get("wifilistlimit")
            .map_or(5, |value| crate::measure::string::read_int(value, 5));
        let list_limit = if list_limit_raw > 0 {
            list_limit_raw as usize
        } else {
            crate::debug::push_log(
                "Error",
                source.to_owned(),
                format!("WifiStatus: WifiListLimit={list_limit_raw} is not valid"),
            );
            5
        };
        Self {
            info_type,
            intf_id,
            list_style,
            list_limit,
        }
    }

    fn max_value(&self) -> f64 {
        match self.info_type {
            InfoType::Quality => 100.0,
            InfoType::Ssid | InfoType::Encryption | InfoType::Auth => 0.0,
            _ => 1.0,
        }
    }
}

struct WlanClient(HANDLE);

impl Drop for WlanClient {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: the handle came from WlanOpenHandle and is closed once here.
            unsafe {
                let _ = WlanCloseHandle(self.0, None);
            }
        }
    }
}

struct WlanMemory<T>(*mut T);

impl<T> Drop for WlanMemory<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let pointer: *const c_void = self.0.cast();
            // SAFETY: the pointer came from a WLAN API allocation and is freed once here.
            unsafe {
                WlanFreeMemory(pointer);
            }
        }
    }
}

pub struct WifiStatus {
    config: Config,
    client: Option<WlanClient>,
    interfaces: Vec<WLAN_INTERFACE_INFO>,
    connection: Option<Connection>,
    last_connection: Option<Instant>,
}

impl WifiStatus {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let mut config = Config::parse(opts, source);
        let (client, interfaces) = open_interfaces();
        if client.is_some() {
            validate_intf_id(&mut config, interfaces.len(), source);
        }
        Ok(Self {
            config,
            client,
            interfaces,
            connection: None,
            last_connection: None,
        })
    }

    pub fn read(&mut self, text: &mut Option<String>) -> Result<(f64, f64)> {
        let total = self.config.max_value();
        let Some(client) = self.client.as_ref().map(|client| client.0) else {
            return Ok((0.0, total));
        };
        let Some(interface) = self.interface().copied() else {
            return Ok((0.0, total));
        };
        if self.config.info_type == InfoType::List {
            *text = available_networks(
                client,
                &interface,
                self.config.list_style,
                self.config.list_limit,
            );
            return Ok((0.0, total));
        }
        if self.config.info_type == InfoType::Unknown {
            return Ok((0.0, total));
        }
        self.refresh_connection(client, &interface);
        let (value, output) = connection_value(self.config.info_type, self.connection.as_ref());
        *text = output;
        Ok((value, total))
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        let same_interface = self.config.intf_id == previous.config.intf_id;
        if previous.client.is_some() {
            self.client = previous.client.take();
            self.interfaces = std::mem::take(&mut previous.interfaces);
            if same_interface {
                self.connection = previous.connection.take();
                self.last_connection = previous.last_connection.take();
            }
        }
    }

    fn interface(&self) -> Option<&WLAN_INTERFACE_INFO> {
        let index = usize::try_from(self.config.intf_id)
            .ok()
            .filter(|index| *index < self.interfaces.len())
            .unwrap_or(0);
        self.interfaces.get(index)
    }

    fn refresh_connection(&mut self, client: HANDLE, interface: &WLAN_INTERFACE_INFO) {
        let now = Instant::now();
        if self
            .last_connection
            .is_some_and(|last| now.duration_since(last) < UPDATE_RATE)
        {
            return;
        }
        self.last_connection = Some(now);
        let mut size = 0u32;
        let mut data: *mut c_void = null_mut();
        // SAFETY: client is open, the interface GUID is valid, and size/data are writable outputs.
        let status = unsafe {
            WlanQueryInterface(
                client,
                &interface.InterfaceGuid,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        if status != 0 || data.is_null() {
            self.connection = None;
            return;
        }
        let memory = WlanMemory(data.cast::<WLAN_CONNECTION_ATTRIBUTES>());
        // SAFETY: WlanQueryInterface filled the allocation with WLAN_CONNECTION_ATTRIBUTES.
        self.connection = Some(Connection::from(unsafe { &*memory.0 }));
    }
}

fn validate_intf_id(config: &mut Config, interface_count: usize, source: &str) {
    let count = i32::try_from(interface_count).unwrap_or(i32::MAX);
    if config.intf_id >= count {
        crate::debug::push_log(
            "Error",
            source.to_owned(),
            format!("WifiStatus: WifiIntfID={} is not valid", config.intf_id),
        );
        config.intf_id = 0;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Connection {
    state: WLAN_INTERFACE_STATE,
    ssid: Vec<u8>,
    phy: DOT11_PHY_TYPE,
    signal_quality: u32,
    tx_rate: u32,
    rx_rate: u32,
    cipher: DOT11_CIPHER_ALGORITHM,
    auth: DOT11_AUTH_ALGORITHM,
}

impl From<&WLAN_CONNECTION_ATTRIBUTES> for Connection {
    fn from(attributes: &WLAN_CONNECTION_ATTRIBUTES) -> Self {
        let ssid = &attributes.wlanAssociationAttributes.dot11Ssid;
        let length = usize::try_from(ssid.uSSIDLength)
            .unwrap_or(0)
            .min(ssid.ucSSID.len());
        Self {
            state: attributes.isState,
            ssid: ssid.ucSSID[..length].to_vec(),
            phy: attributes.wlanAssociationAttributes.dot11PhyType,
            signal_quality: attributes.wlanAssociationAttributes.wlanSignalQuality,
            tx_rate: attributes.wlanAssociationAttributes.ulTxRate,
            rx_rate: attributes.wlanAssociationAttributes.ulRxRate,
            cipher: attributes.wlanSecurityAttributes.dot11CipherAlgorithm,
            auth: attributes.wlanSecurityAttributes.dot11AuthAlgorithm,
        }
    }
}

fn open_interfaces() -> (Option<WlanClient>, Vec<WLAN_INTERFACE_INFO>) {
    let mut negotiated = 0u32;
    let mut handle = HANDLE::default();
    // SAFETY: negotiated and handle are writable outputs and no reserved data is passed.
    let status = unsafe { WlanOpenHandle(WLAN_API_VERSION, None, &mut negotiated, &mut handle) };
    if status != 0 || handle.is_invalid() {
        return (None, Vec::new());
    }
    let client = WlanClient(handle);
    let mut list: *mut WLAN_INTERFACE_INFO_LIST = null_mut();
    // SAFETY: client is an open WLAN handle and list is a writable output pointer.
    let status = unsafe { WlanEnumInterfaces(client.0, None, &mut list) };
    if status != 0 || list.is_null() {
        return (None, Vec::new());
    }
    let memory = WlanMemory(list);
    // SAFETY: the list allocation is live and owned by memory.
    let count = usize::try_from(unsafe { (*memory.0).dwNumberOfItems }).unwrap_or(0);
    if count == 0 {
        return (None, Vec::new());
    }
    // SAFETY: the WLAN list contains count contiguous WLAN_INTERFACE_INFO entries.
    let interfaces =
        unsafe { std::slice::from_raw_parts((*memory.0).InterfaceInfo.as_ptr(), count) };
    (Some(client), interfaces.to_vec())
}

fn available_networks(
    client: HANDLE,
    interface: &WLAN_INTERFACE_INFO,
    style: u8,
    limit: usize,
) -> Option<String> {
    let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = null_mut();
    // SAFETY: client is open, the interface GUID is valid, and list is a writable output pointer.
    let status = unsafe {
        WlanGetAvailableNetworkList(client, &interface.InterfaceGuid, 0, None, &mut list)
    };
    if status != 0 || list.is_null() {
        return Some("Error".into());
    }
    let memory = WlanMemory(list);
    // SAFETY: the list allocation is live and owned by memory.
    let count = usize::try_from(unsafe { (*memory.0).dwNumberOfItems }).unwrap_or(0);
    // SAFETY: the WLAN list contains count contiguous WLAN_AVAILABLE_NETWORK entries.
    let networks: Vec<_> =
        unsafe { std::slice::from_raw_parts((*memory.0).Network.as_ptr(), count) }
            .iter()
            .map(Network::from)
            .collect();
    format_networks(&networks, style, limit)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Network {
    ssid: Vec<u8>,
    phy: DOT11_PHY_TYPE,
    cipher: DOT11_CIPHER_ALGORITHM,
    auth: DOT11_AUTH_ALGORITHM,
    quality: u32,
}

impl From<&WLAN_AVAILABLE_NETWORK> for Network {
    fn from(network: &WLAN_AVAILABLE_NETWORK) -> Self {
        let length = usize::try_from(network.dot11Ssid.uSSIDLength)
            .unwrap_or(0)
            .min(network.dot11Ssid.ucSSID.len());
        let phy = if network.uNumberOfPhyTypes > 0 {
            network.dot11PhyTypes[0]
        } else {
            DOT11_PHY_TYPE(0)
        };
        Self {
            ssid: network.dot11Ssid.ucSSID[..length].to_vec(),
            phy,
            cipher: network.dot11DefaultCipherAlgorithm,
            auth: network.dot11DefaultAuthAlgorithm,
            quality: network.wlanSignalQuality,
        }
    }
}

fn format_networks(networks: &[Network], style: u8, limit: usize) -> Option<String> {
    let mut output = String::new();
    let mut printed = 0usize;
    for network in networks {
        if printed == limit {
            break;
        }
        let ssid = decode_acp(&network.ssid);
        if ssid.is_empty() || ssid.starts_with('\0') || output.contains(&ssid) {
            continue;
        }
        printed += 1;
        output.push_str(&ssid);
        if style & 1 != 0 {
            output.push_str(" @");
            output.push_str(phy_name(network.phy));
        }
        if style & 2 != 0 {
            output.push_str(" (");
            output.push_str(cipher_name(network.cipher));
            output.push(':');
            output.push_str(auth_name(network.auth));
            output.push(')');
        }
        if style & 4 != 0 {
            output.push_str(" [");
            output.push_str(&network.quality.to_string());
            output.push(']');
        }
        output.push('\n');
    }
    (!output.is_empty()).then_some(output)
}

fn connection_value(info_type: InfoType, connection: Option<&Connection>) -> (f64, Option<String>) {
    match info_type {
        InfoType::Ssid | InfoType::Phy | InfoType::Encryption | InfoType::Auth => {
            let Some(attributes) = connection else {
                return (0.0, Some("-1".into()));
            };
            let text = match info_type {
                InfoType::Ssid => format!(
                    "{}{}",
                    decode_acp(&attributes.ssid),
                    interface_state_suffix(attributes.state)
                ),
                InfoType::Phy => phy_name(attributes.phy).into(),
                InfoType::Encryption => cipher_name(attributes.cipher).into(),
                InfoType::Auth => auth_name(attributes.auth).into(),
                _ => unreachable!(),
            };
            (0.0, (!text.is_empty()).then_some(text))
        }
        InfoType::Quality => (
            connection.map_or(0.0, |attributes| f64::from(attributes.signal_quality)),
            None,
        ),
        InfoType::TxRate => (
            connection.map_or(0.0, |attributes| f64::from(attributes.tx_rate) * 1000.0),
            None,
        ),
        InfoType::RxRate => (
            connection.map_or(0.0, |attributes| f64::from(attributes.rx_rate) * 1000.0),
            None,
        ),
        InfoType::List | InfoType::Unknown => (0.0, None),
    }
}

fn decode_acp(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // SAFETY: bytes is valid for the duration of the call.
    let length =
        unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if length <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut wide = vec![0u16; length as usize];
    // SAFETY: wide has capacity length and bytes remains valid.
    let written = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
            bytes,
            Some(&mut wide),
        )
    };
    if written <= 0 {
        return String::new();
    }
    wide.truncate(written as usize);
    String::from_utf16_lossy(&wide)
}

fn phy_name(value: DOT11_PHY_TYPE) -> &'static str {
    if value == dot11_phy_type_fhss {
        "FHSS"
    } else if value == dot11_phy_type_dsss {
        "DSSS"
    } else if value == dot11_phy_type_irbaseband {
        "IR-Band"
    } else if value == dot11_phy_type_ofdm {
        "802.11a"
    } else if value == dot11_phy_type_hrdsss {
        "802.11b"
    } else if value == dot11_phy_type_erp {
        "802.11g"
    } else if value == dot11_phy_type_ht {
        "802.11n"
    } else if value == dot11_phy_type_vht {
        "802.11ac"
    } else if value == dot11_phy_type_dmg {
        "802.11ad"
    } else if value == dot11_phy_type_he {
        "802.11ax"
    } else if value == dot11_phy_type_eht {
        "802.11be"
    } else {
        "???"
    }
}

fn cipher_name(value: DOT11_CIPHER_ALGORITHM) -> &'static str {
    if value == DOT11_CIPHER_ALGO_NONE {
        "NONE"
    } else if value == DOT11_CIPHER_ALGO_WEP40 {
        "WEP40"
    } else if value == DOT11_CIPHER_ALGO_TKIP {
        "TKIP"
    } else if value == DOT11_CIPHER_ALGO_CCMP {
        "AES"
    } else if value == DOT11_CIPHER_ALGO_WEP104 {
        "WEP104"
    } else if value == DOT11_CIPHER_ALGO_BIP {
        "BIP"
    } else if value == DOT11_CIPHER_ALGO_GCMP {
        "GCMP"
    } else if value == DOT11_CIPHER_ALGO_WPA_USE_GROUP {
        "WPA-GROUP"
    } else if value == DOT11_CIPHER_ALGO_WEP {
        "WEP"
    } else {
        "???"
    }
}

fn auth_name(value: DOT11_AUTH_ALGORITHM) -> &'static str {
    if value == DOT11_AUTH_ALGO_80211_OPEN {
        "Open"
    } else if value == DOT11_AUTH_ALGO_80211_SHARED_KEY {
        "Shared"
    } else if value == DOT11_AUTH_ALGO_WPA {
        "WPA-Enterprise"
    } else if value == DOT11_AUTH_ALGO_WPA_PSK {
        "WPA-Personal"
    } else if value == DOT11_AUTH_ALGO_WPA_NONE {
        "WPA-NONE"
    } else if value == DOT11_AUTH_ALGO_RSNA {
        "WPA2-Enterprise"
    } else if value == DOT11_AUTH_ALGO_RSNA_PSK {
        "WPA2-Personal"
    } else if value == DOT11_AUTH_ALGO_WPA3 {
        "WPA3-Enterprise"
    } else if value == DOT11_AUTH_ALGO_WPA3_SAE {
        "WPA3-Personal"
    } else {
        "???"
    }
}

fn interface_state_suffix(value: WLAN_INTERFACE_STATE) -> &'static str {
    if value == wlan_interface_state_connected {
        ""
    } else if value == wlan_interface_state_authenticating {
        "(authorizing...)"
    } else {
        "(connecting...)"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(
        ssid: &[u8],
        phy: DOT11_PHY_TYPE,
        cipher: DOT11_CIPHER_ALGORITHM,
        auth: DOT11_AUTH_ALGORITHM,
        quality: u32,
    ) -> Network {
        Network {
            ssid: ssid.to_vec(),
            phy,
            cipher,
            auth,
            quality,
        }
    }

    #[test]
    fn config_parses_types_and_applies_rainmeter_fallbacks() {
        let defaults = Config::parse(&Options::new(), "WifiStatus");
        assert_eq!(defaults.info_type, InfoType::Unknown);
        assert_eq!(defaults.intf_id, 0);
        assert_eq!(defaults.list_style, 0);
        assert_eq!(defaults.list_limit, 5);

        for (value, expected) in [
            ("SSID", InfoType::Ssid),
            ("encryption", InfoType::Encryption),
            ("AUTH", InfoType::Auth),
            ("List", InfoType::List),
            ("PHY", InfoType::Phy),
            ("quality", InfoType::Quality),
            ("TXRATE", InfoType::TxRate),
            ("rxrate", InfoType::RxRate),
            ("unknown", InfoType::Unknown),
        ] {
            let config = Config::parse(
                &Options::from([("wifiinfotype".into(), value.into())]),
                "WifiStatus",
            );
            assert_eq!(config.info_type, expected);
        }

        let invalid = Config::parse(
            &Options::from([
                ("wifiintfid".into(), "-2".into()),
                ("wifiliststyle".into(), "9".into()),
                ("wifilistlimit".into(), "0".into()),
            ]),
            "WifiStatus",
        );
        assert_eq!(invalid.intf_id, -2);
        assert_eq!(invalid.list_style, 0);
        assert_eq!(invalid.list_limit, 5);

        let valid = Config::parse(
            &Options::from([
                ("wifiintfid".into(), "2".into()),
                ("wifiliststyle".into(), "7".into()),
                ("wifilistlimit".into(), "3".into()),
            ]),
            "WifiStatus",
        );
        assert_eq!(valid.intf_id, 2);
        assert_eq!(valid.list_style, 7);
        assert_eq!(valid.list_limit, 3);
    }

    #[test]
    fn invalid_wifi_info_type_falls_back_and_logs() {
        let config = Config::parse(
            &Options::from([("wifiinfotype".into(), "Bogus".into())]),
            "wifi-fallback-test",
        );
        assert_eq!(config.info_type, InfoType::Unknown);
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "wifi-fallback-test" && message == "WifiInfoType=Bogus is not valid"
                })
        );
    }

    #[test]
    fn invalid_wifi_numeric_options_fall_back_and_log() -> Result<()> {
        let invalid = Config::parse(
            &Options::from([
                ("wifiliststyle".into(), "9".into()),
                ("wifilistlimit".into(), "0".into()),
            ]),
            "wifi-numeric-validation-test",
        );
        assert_eq!(invalid.list_style, 0);
        assert_eq!(invalid.list_limit, 5);
        let entries = crate::debug::test_log_entries();
        for expected in [
            "WifiStatus: WifiListStyle=9 is not valid",
            "WifiStatus: WifiListLimit=0 is not valid",
        ] {
            assert!(entries.iter().any(|(source, message)| {
                source == "wifi-numeric-validation-test" && message == expected
            }));
        }

        let mut config = Config::parse(
            &Options::from([("wifiintfid".into(), "2".into())]),
            "wifi-intf-validation-test",
        );
        validate_intf_id(&mut config, 2, "wifi-intf-validation-test");
        assert_eq!(config.intf_id, 0);
        assert!(
            crate::debug::test_log_entries()
                .iter()
                .any(|(source, message)| {
                    source == "wifi-intf-validation-test"
                        && message == "WifiStatus: WifiIntfID=2 is not valid"
                })
        );
        Ok(())
    }

    #[test]
    fn config_reports_rainmeter_max_values() {
        assert_eq!(
            Config::parse(
                &Options::from([("wifiinfotype".into(), "SSID".into())]),
                "WifiStatus"
            )
            .max_value(),
            0.0
        );
        assert_eq!(
            Config::parse(
                &Options::from([("wifiinfotype".into(), "AUTH".into())]),
                "WifiStatus"
            )
            .max_value(),
            0.0
        );
        assert_eq!(
            Config::parse(
                &Options::from([("wifiinfotype".into(), "QUALITY".into())]),
                "WifiStatus"
            )
            .max_value(),
            100.0
        );
        assert_eq!(
            Config::parse(
                &Options::from([("wifiinfotype".into(), "TXRATE".into())]),
                "WifiStatus"
            )
            .max_value(),
            1.0
        );
        assert_eq!(
            Config::parse(
                &Options::from([("wifiinfotype".into(), "PHY".into())]),
                "WifiStatus"
            )
            .max_value(),
            1.0
        );
    }

    #[test]
    fn names_match_rainmeter_algorithm_strings() {
        for (value, expected) in [
            (DOT11_CIPHER_ALGO_NONE, "NONE"),
            (DOT11_CIPHER_ALGO_WEP40, "WEP40"),
            (DOT11_CIPHER_ALGO_TKIP, "TKIP"),
            (DOT11_CIPHER_ALGO_CCMP, "AES"),
            (DOT11_CIPHER_ALGO_WEP104, "WEP104"),
            (DOT11_CIPHER_ALGO_BIP, "BIP"),
            (DOT11_CIPHER_ALGO_GCMP, "GCMP"),
            (DOT11_CIPHER_ALGO_WPA_USE_GROUP, "WPA-GROUP"),
            (DOT11_CIPHER_ALGO_WEP, "WEP"),
            (DOT11_CIPHER_ALGORITHM(99), "???"),
        ] {
            assert_eq!(cipher_name(value), expected);
        }
        for (value, expected) in [
            (DOT11_AUTH_ALGO_80211_OPEN, "Open"),
            (DOT11_AUTH_ALGO_80211_SHARED_KEY, "Shared"),
            (DOT11_AUTH_ALGO_WPA, "WPA-Enterprise"),
            (DOT11_AUTH_ALGO_WPA_PSK, "WPA-Personal"),
            (DOT11_AUTH_ALGO_WPA_NONE, "WPA-NONE"),
            (DOT11_AUTH_ALGO_RSNA, "WPA2-Enterprise"),
            (DOT11_AUTH_ALGO_RSNA_PSK, "WPA2-Personal"),
            (DOT11_AUTH_ALGO_WPA3, "WPA3-Enterprise"),
            (DOT11_AUTH_ALGO_WPA3_SAE, "WPA3-Personal"),
            (DOT11_AUTH_ALGORITHM(99), "???"),
        ] {
            assert_eq!(auth_name(value), expected);
        }
        for (value, expected) in [
            (dot11_phy_type_fhss, "FHSS"),
            (dot11_phy_type_dsss, "DSSS"),
            (dot11_phy_type_irbaseband, "IR-Band"),
            (dot11_phy_type_ofdm, "802.11a"),
            (dot11_phy_type_hrdsss, "802.11b"),
            (dot11_phy_type_erp, "802.11g"),
            (dot11_phy_type_ht, "802.11n"),
            (dot11_phy_type_vht, "802.11ac"),
            (dot11_phy_type_dmg, "802.11ad"),
            (dot11_phy_type_he, "802.11ax"),
            (dot11_phy_type_eht, "802.11be"),
            (DOT11_PHY_TYPE(99), "???"),
        ] {
            assert_eq!(phy_name(value), expected);
        }
        assert_eq!(interface_state_suffix(wlan_interface_state_connected), "");
        assert_eq!(
            interface_state_suffix(wlan_interface_state_authenticating),
            "(authorizing...)"
        );
        assert_eq!(
            interface_state_suffix(WLAN_INTERFACE_STATE(0)),
            "(connecting...)"
        );
    }

    #[test]
    fn network_list_applies_styles_deduplication_and_limit() {
        let networks = [
            network(
                b"Alpha",
                dot11_phy_type_he,
                DOT11_CIPHER_ALGO_CCMP,
                DOT11_AUTH_ALGO_WPA3_SAE,
                80,
            ),
            network(
                b"Alpha",
                dot11_phy_type_ht,
                DOT11_CIPHER_ALGO_TKIP,
                DOT11_AUTH_ALGO_RSNA_PSK,
                50,
            ),
            network(
                b"",
                dot11_phy_type_ht,
                DOT11_CIPHER_ALGO_CCMP,
                DOT11_AUTH_ALGO_RSNA_PSK,
                40,
            ),
            network(
                b"Beta",
                dot11_phy_type_vht,
                DOT11_CIPHER_ALGO_WEP104,
                DOT11_AUTH_ALGO_80211_OPEN,
                65,
            ),
        ];
        assert_eq!(
            format_networks(&networks, 0, 5).as_deref(),
            Some("Alpha\nBeta\n")
        );
        assert_eq!(
            format_networks(&networks, 1, 5).as_deref(),
            Some("Alpha @802.11ax\nBeta @802.11ac\n")
        );
        assert_eq!(
            format_networks(&networks, 2, 5).as_deref(),
            Some("Alpha (AES:WPA3-Personal)\nBeta (WEP104:Open)\n")
        );
        assert_eq!(
            format_networks(&networks, 3, 5).as_deref(),
            Some("Alpha @802.11ax (AES:WPA3-Personal)\nBeta @802.11ac (WEP104:Open)\n")
        );
        assert_eq!(
            format_networks(&networks, 4, 5).as_deref(),
            Some("Alpha [80]\nBeta [65]\n")
        );
        assert_eq!(
            format_networks(&networks, 5, 5).as_deref(),
            Some("Alpha @802.11ax [80]\nBeta @802.11ac [65]\n")
        );
        assert_eq!(
            format_networks(&networks, 6, 5).as_deref(),
            Some("Alpha (AES:WPA3-Personal) [80]\nBeta (WEP104:Open) [65]\n")
        );
        assert_eq!(
            format_networks(&networks, 7, 1).as_deref(),
            Some("Alpha @802.11ax (AES:WPA3-Personal) [80]\n")
        );
        assert_eq!(format_networks(&networks, 0, 0), None);
        assert_eq!(format_networks(&[], 0, 5), None);
    }

    #[test]
    fn connection_values_match_connected_disconnected_and_rate_behavior() {
        let mut attributes = Connection {
            state: wlan_interface_state_connected,
            ssid: b"Test".to_vec(),
            phy: dot11_phy_type_he,
            signal_quality: 80,
            tx_rate: 1200,
            rx_rate: 1300,
            cipher: DOT11_CIPHER_ALGO_CCMP,
            auth: DOT11_AUTH_ALGO_WPA3_SAE,
        };

        assert_eq!(
            connection_value(InfoType::Ssid, Some(&attributes)),
            (0.0, Some("Test".into()))
        );
        assert_eq!(
            connection_value(InfoType::Phy, Some(&attributes)),
            (0.0, Some("802.11ax".into()))
        );
        assert_eq!(
            connection_value(InfoType::Encryption, Some(&attributes)),
            (0.0, Some("AES".into()))
        );
        assert_eq!(
            connection_value(InfoType::Auth, Some(&attributes)),
            (0.0, Some("WPA3-Personal".into()))
        );
        assert_eq!(
            connection_value(InfoType::Quality, Some(&attributes)),
            (80.0, None)
        );
        assert_eq!(
            connection_value(InfoType::TxRate, Some(&attributes)),
            (1_200_000.0, None)
        );
        assert_eq!(
            connection_value(InfoType::RxRate, Some(&attributes)),
            (1_300_000.0, None)
        );

        assert_eq!(
            connection_value(InfoType::Ssid, None),
            (0.0, Some("-1".into()))
        );
        assert_eq!(
            connection_value(InfoType::Phy, None),
            (0.0, Some("-1".into()))
        );
        assert_eq!(connection_value(InfoType::Quality, None), (0.0, None));
        assert_eq!(connection_value(InfoType::TxRate, None), (0.0, None));
        assert_eq!(connection_value(InfoType::List, None), (0.0, None));

        attributes.state = wlan_interface_state_authenticating;
        assert_eq!(
            connection_value(InfoType::Ssid, Some(&attributes)),
            (0.0, Some("Test(authorizing...)".into()))
        );
        attributes.state = WLAN_INTERFACE_STATE(0);
        assert_eq!(
            connection_value(InfoType::Ssid, Some(&attributes)),
            (0.0, Some("Test(connecting...)".into()))
        );
    }

    #[test]
    fn missing_wlan_interface_returns_zero_without_text() -> Result<()> {
        let mut wifi = WifiStatus {
            config: Config::parse(
                &Options::from([("wifiinfotype".into(), "SSID".into())]),
                "WifiStatus",
            ),
            client: None,
            interfaces: Vec::new(),
            connection: None,
            last_connection: None,
        };
        let mut text = None;
        assert_eq!(wifi.read(&mut text)?, (0.0, 0.0));
        assert_eq!(text, None);

        wifi.config.info_type = InfoType::Quality;
        assert_eq!(wifi.read(&mut text)?, (0.0, 100.0));
        assert_eq!(text, None);
        Ok(())
    }
}
