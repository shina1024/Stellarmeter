mod native;
mod session;
mod system_network;

use crate::{displays::Displays, ini::Options};
use anyhow::{Result, bail};
use std::env;

pub enum SysInfo {
    Text(String),
    Constant(f64),
    Display(String, Option<usize>),
    Zone(String),
    Idle,
    PowerEvent { logon: u64, wake: bool },
    Adapter(super::network::Adapter),
    Connectivity(i32),
    NetworkName(String),
    Unknown,
}

impl SysInfo {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let raw = opts.get("sysinfotype").map_or("", |value| value.trim());
        let kind = raw.to_ascii_lowercase();
        let environment = |key| Self::Text(env::var(key).unwrap_or_default());
        Ok(match kind.as_str() {
            "user_name" => environment("USERNAME"),
            "user_sid" => Self::Text(session::sid()?),
            "user_logontime" | "user_logon_time" => {
                Self::Constant(session::seconds(session::logon().unwrap_or_default()))
            }
            "last_sleep_time" | "last_wake_time" => Self::PowerEvent {
                logon: session::logon().unwrap_or_default(),
                wake: kind == "last_wake_time",
            },
            "computer_name" => environment("COMPUTERNAME"),
            "host_name" | "domain_name" | "dns_server" => Self::NetworkName(kind),
            "domain_workgroup" | "domainworkgroup" => Self::Text(system_network::workgroup()),
            _ if let Some(mask) = system_network::mask(&kind) => Self::Connectivity(mask),
            "os_version" | "os_product_name" => {
                Self::Text(native::version(kind == "os_product_name")?)
            }
            "os_bits" => Self::Constant(native::bits_and_pagesize().0.into()),
            "pagesize" => Self::Constant(native::bits_and_pagesize().1.into()),
            "idle_time" => Self::Idle,
            "num_monitors"
            | "screen_size"
            | "screen_width"
            | "screen_height"
            | "virtual_screen_top"
            | "virtual_screen_left"
            | "virtual_screen_width"
            | "virtual_screen_height"
            | "work_area"
            | "work_area_top"
            | "work_area_left"
            | "work_area_width"
            | "work_area_height" => {
                let data = opts
                    .get("sysinfodata")
                    .map_or(-1, |raw| crate::measure::string::read_int(raw, -1));
                let number = if data == -1 {
                    None
                } else if data > 0 {
                    Some(data as usize)
                } else {
                    Some(usize::MAX)
                };
                Self::Display(kind, number)
            }
            "timezone_isdst"
            | "timezone_bias"
            | "timezone_standard_bias"
            | "timezone_standard_name"
            | "timezone_daylight_bias"
            | "timezone_daylight_name" => Self::Zone(kind),
            _ if is_adapter_type(&kind) => {
                log_adapter_data(opts, source, raw);
                Self::Adapter(super::network::Adapter::parse(&kind, opts)?)
            }
            _ => {
                crate::debug::push_log(
                    "Error",
                    source.to_owned(),
                    format!("SysInfo: SysInfoType={raw} is not valid."),
                );
                Self::Unknown
            }
        })
    }

    pub fn read(
        &self,
        displays: &Displays,
        text: &mut Option<String>,
        sample: &mut crate::metrics::Sample,
    ) -> Result<f64> {
        let mut label = |s: String| {
            *text = Some(s);
            0.
        };
        Ok(match self {
            Self::Text(value) => label(value.clone()),
            Self::Constant(value) => *value,
            Self::Adapter(adapter) => adapter.read(&mut sample.traffic, text)?,
            Self::NetworkName(name) => label(system_network::parameter(name)),
            Self::Connectivity(mask) => {
                let flags = *sample
                    .connectivity
                    .get_or_insert_with(system_network::connectivity);
                if flags & mask != 0 { 1. } else { -1. }
            }
            Self::Idle => native::idle()?,
            Self::PowerEvent { logon, wake } => session::power_time(*logon, *wake),
            Self::Unknown => 0.,
            Self::Display(key, number) => {
                if key == "num_monitors" {
                    return Ok(displays.count() as f64);
                }
                let Some(screen) = displays.get(*number) else {
                    return Ok(0.);
                };
                let bounds = screen.bounds.logical(screen.factor);
                let work = screen.work.logical(screen.factor);
                let desktop = displays.virtual_screen(false);
                match key.as_str() {
                    "screen_size" => label(format!("{} x {}", screen.bounds.w, screen.bounds.h)),
                    "screen_width" => bounds.w.into(),
                    "screen_height" => bounds.h.into(),
                    "work_area" => label(format!("{} x {}", screen.work.w, screen.work.h)),
                    "work_area_top" => work.y.into(),
                    "work_area_left" => work.x.into(),
                    "work_area_width" => work.w.into(),
                    "work_area_height" => work.h.into(),
                    "virtual_screen_left" => if number.is_some() {
                        bounds.x
                    } else {
                        desktop.x
                    }
                    .into(),
                    "virtual_screen_top" => if number.is_some() {
                        bounds.y
                    } else {
                        desktop.y
                    }
                    .into(),
                    "virtual_screen_width" => desktop.w.into(),
                    "virtual_screen_height" => desktop.h.into(),
                    _ => bail!("invalid display value"),
                }
            }
            Self::Zone(key) => {
                let (status, zone) = native::timezone()?;
                match key.as_str() {
                    "timezone_isdst" => f64::from(status) - 1.,
                    "timezone_bias" => zone.Bias.into(),
                    "timezone_standard_name" => label(native::string(&zone.StandardName)),
                    "timezone_standard_bias" => zone.StandardBias.into(),
                    "timezone_daylight_name" => label(native::string(&zone.DaylightName)),
                    "timezone_daylight_bias" => zone.DaylightBias.into(),
                    _ => bail!("invalid time zone"),
                }
            }
        })
    }
}

fn is_adapter_type(kind: &str) -> bool {
    matches!(
        kind,
        "adapter_alias"
            | "adapter_description"
            | "adapter_guid"
            | "adapter_type"
            | "adapter_state"
            | "adapter_status"
            | "adapter_receive_speed"
            | "adapter_transmit_speed"
            | "mac_address"
            | "ip_address"
            | "net_mask"
            | "gateway_address"
            | "gateway_address_v4"
            | "gateway_address_v6"
    )
}

fn log_adapter_data(opts: &Options, source: &str, kind: &str) {
    let Some(raw) = opts.get("sysinfodata") else {
        return;
    };
    let raw = raw.trim();
    if !raw.is_empty() && !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return;
    }
    let data = crate::measure::string::read_int(raw, 0);
    if data <= 0 {
        crate::debug::push_log(
            "Notice",
            source.to_owned(),
            format!(
                "SysInfo: SysInfoData={data} is not valid for SysInfoType={kind}, using \"Best\" interface."
            ),
        );
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod display_tests {
    use super::*;
    use crate::{
        ini::Ini,
        measure::{Clock, Measures},
    };
    use chrono::{Local, Locale};

    #[test]
    fn native_and_plugin_aliases_share_display_metrics_and_typed_results() -> Result<()> {
        let mut ini = Ini::parse(
            br"[Screen]
Measure=SysInfo
SysInfoType=SCREEN_WIDTH
[Work]
Measure=Plugin
Plugin=Plugins\SysInfo.dll
SysInfoType=WORK_AREA_HEIGHT
[Bits]
Measure=SysInfo
SysInfoType=OS_BITS
[Pages]
Measure=SysInfo
SysInfoType=PAGESIZE
[Product]
Measure=SysInfo
SysInfoType=OS_PRODUCT_NAME
[Idle]
Measure=SysInfo
SysInfoType=IDLE_TIME
[Zone]
Measure=SysInfo
SysInfoType=TIMEZONE_BIAS",
        )?;
        ini.displays = Displays::load()?;
        let primary = ini.displays.get(None).unwrap();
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
        assert_eq!(
            values["screen"].value,
            f64::from(primary.bounds.logical(primary.factor).w)
        );
        assert_eq!(
            values["work"].value,
            f64::from(primary.work.logical(primary.factor).h)
        );
        assert!(matches!(values["bits"].value, 32. | 64.));
        assert!(values["pages"].value >= 1024.);
        assert!(
            values["product"]
                .text
                .as_ref()
                .is_some_and(|s| !s.is_empty())
        );
        assert!(values["idle"].value >= 0.);
        assert!(values["zone"].value.abs() <= 1440.);
        Ok(())
    }

    #[test]
    fn unknown_plugin_is_never_loaded() -> Result<()> {
        let ini = Ini::parse(b"[M]\nMeasure=Plugin\nPlugin=Missing.dll")?;
        let error = Measures::parse(&ini)?.validate_plugins().unwrap_err();
        assert!(format!("{error:#}").contains("unsupported plugin Missing.dll"));
        Ok(())
    }
}
