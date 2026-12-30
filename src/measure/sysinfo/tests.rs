use crate::{
    ini::Ini,
    measure::{Clock, Measures},
};
use anyhow::Result;
use chrono::{Local, Locale};

#[test]
fn documented_types_initialize_and_share_network_samples_across_plugin_and_native_measures()
-> Result<()> {
    let mut raw = String::new();
    for kind in [
        "COMPUTER_NAME",
        "USER_NAME",
        "USER_SID",
        "USER_LOGONTIME",
        "LAST_SLEEP_TIME",
        "LAST_WAKE_TIME",
        "OS_PRODUCT_NAME",
        "OS_VERSION",
        "OS_BITS",
        "PAGESIZE",
        "IDLE_TIME",
        "HOST_NAME",
        "DOMAIN_NAME",
        "DOMAIN_WORKGROUP",
        "DOMAINWORKGROUP",
        "DNS_SERVER",
        "ADAPTER_DESCRIPTION",
        "ADAPTER_TYPE",
        "ADAPTER_ALIAS",
        "ADAPTER_GUID",
        "ADAPTER_STATE",
        "ADAPTER_STATUS",
        "ADAPTER_TRANSMIT_SPEED",
        "ADAPTER_RECEIVE_SPEED",
        "MAC_ADDRESS",
        "NET_MASK",
        "IP_ADDRESS",
        "GATEWAY_ADDRESS",
        "GATEWAY_ADDRESS_V4",
        "GATEWAY_ADDRESS_V6",
        "LAN_CONNECTIVITY",
        "LAN_CONNECTIVITY_V4",
        "LAN_CONNECTIVITY_V6",
        "INTERNET_CONNECTIVITY",
        "INTERNET_CONNECTIVITY_V4",
        "INTERNET_CONNECTIVITY_V6",
        "NUM_MONITORS",
        "SCREEN_SIZE",
        "SCREEN_WIDTH",
        "SCREEN_HEIGHT",
        "VIRTUAL_SCREEN_TOP",
        "VIRTUAL_SCREEN_LEFT",
        "VIRTUAL_SCREEN_WIDTH",
        "VIRTUAL_SCREEN_HEIGHT",
        "WORK_AREA",
        "WORK_AREA_TOP",
        "WORK_AREA_LEFT",
        "WORK_AREA_WIDTH",
        "WORK_AREA_HEIGHT",
        "TIMEZONE_ISDST",
        "TIMEZONE_BIAS",
        "TIMEZONE_STANDARD_NAME",
        "TIMEZONE_STANDARD_BIAS",
        "TIMEZONE_DAYLIGHT_NAME",
        "TIMEZONE_DAYLIGHT_BIAS",
    ] {
        raw.push_str(&format!(
            "[{kind}]\nMeasure=Plugin\nPlugin=SysInfo.dll\nSysInfoType={kind}\n"
        ));
    }
    raw.push_str("[Native]\nMeasure=SysInfo\nSysInfoType=ADAPTER_ALIAS\nSysInfoData=Best");
    let mut ini = Ini::parse(raw.as_bytes())?;
    ini.displays = crate::displays::Displays::load()?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    let values = measures.values;
    assert!(
        values["user_sid"]
            .text
            .as_deref()
            .is_some_and(|s| s.starts_with("S-1-"))
    );
    assert!(values["user_logontime"].value > 11_644_473_600.);
    assert!(
        values["host_name"]
            .text
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(values["native"].text, values["adapter_alias"].text);
    for (key, reading) in &values {
        if key.contains("connectivity") {
            assert!(matches!(reading.value, -1. | 1.), "{key}");
        }
    }
    assert_eq!(
        values["internet_connectivity"].value,
        values["internet_connectivity_v4"]
            .value
            .max(values["internet_connectivity_v6"].value)
    );
    Ok(())
}

#[test]
fn invalid_type_and_adapter_data_log_and_fall_back() -> Result<()> {
    let mut ini = Ini::parse(
        br#"
[missingtype]
Measure=SysInfo
[bogustype]
Measure=SysInfo
SysInfoType=Bogus
[adapterzero]
Measure=SysInfo
SysInfoType=ADAPTER_ALIAS
SysInfoData=0
[adapterempty]
Measure=SysInfo
SysInfoType=ADAPTER_ALIAS
SysInfoData=
[adapterbest]
Measure=SysInfo
SysInfoType=ADAPTER_ALIAS
SysInfoData=BEST
[adaptername]
Measure=SysInfo
SysInfoType=ADAPTER_ALIAS
SysInfoData=NoSuchAdapter
"#,
    )?;
    ini.displays = crate::displays::Displays::load()?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;

    let entries = crate::debug::test_log_entries();
    assert!(entries.iter().any(|(source, message)| {
        source == "missingtype" && message == "SysInfo: SysInfoType= is not valid."
    }));
    assert!(entries.iter().any(|(source, message)| {
        source == "bogustype" && message == "SysInfo: SysInfoType=Bogus is not valid."
    }));
    for source in ["adapterzero", "adapterempty"] {
        assert!(entries.iter().any(|(entry_source, message)| {
            entry_source == source
                && message
                    == "SysInfo: SysInfoData=0 is not valid for SysInfoType=ADAPTER_ALIAS, using \"Best\" interface."
        }));
    }
    assert!(
        !entries
            .iter()
            .any(|(source, _)| source == "adapterbest" || source == "adaptername")
    );
    assert_eq!(measures.values["missingtype"].value, 0.);
    assert_eq!(measures.values["bogustype"].value, 0.);
    Ok(())
}
