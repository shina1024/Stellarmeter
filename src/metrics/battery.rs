use crate::com::Com;
use anyhow::Result;
use windows::{
    Win32::System::{
        Com::{
            CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE,
            RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
        },
        Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
        Variant::{VARIANT, VariantClear, VariantToString, VariantToUInt32},
        Wmi::{
            IWbemClassObject, IWbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
            WbemLocator,
        },
    },
    core::{BSTR, PCWSTR, w},
};

#[derive(Default)]
pub(crate) struct Battery {
    pub instance: String,
    pub millivolts: u32,
    pub charge: u32,
    pub discharge: u32,
    pub remaining: u32,
}

pub(super) fn device_name() -> Result<String> {
    let names = query(r"ROOT\CIMV2", "SELECT Name FROM Win32_Battery", |row| {
        string(row, w!("Name"))
    })?;
    Ok(names.into_iter().next().unwrap_or_default())
}

pub(super) fn status() -> Result<Vec<Battery>> {
    query(
        r"ROOT\WMI",
        "SELECT InstanceName, Voltage, ChargeRate, DischargeRate, RemainingCapacity FROM BatteryStatus",
        |row| Battery {
            instance: string(row, w!("InstanceName")),
            millivolts: number(row, w!("Voltage")),
            charge: number(row, w!("ChargeRate")),
            discharge: number(row, w!("DischargeRate")),
            remaining: number(row, w!("RemainingCapacity")),
        },
    )
}

fn query<T>(
    namespace: &str,
    statement: &str,
    read: impl Fn(&IWbemClassObject) -> T,
) -> Result<Vec<T>> {
    let _com = Com::enter()?;
    query_in_apartment(namespace, statement, read).map_err(|err| anyhow::anyhow!("{err}"))
}

fn query_in_apartment<T>(
    namespace: &str,
    statement: &str,
    read: impl Fn(&IWbemClassObject) -> T,
) -> windows::core::Result<Vec<T>> {
    let empty = BSTR::new();
    let mut results = Vec::new();
    // SAFETY: all COM interfaces stay in this apartment. Next receives one writable slot and a live count.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services = locator.ConnectServer(
            &BSTR::from(namespace),
            &empty,
            &empty,
            &empty,
            0,
            &empty,
            None,
        )?;
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        let rows = services.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(statement),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        loop {
            let mut slot = [None];
            let mut count = 0;
            rows.Next(500, &mut slot, &mut count).ok()?;
            let [Some(row)] = slot else { break };
            results.push(read(&row));
        }
    }
    Ok(results)
}

fn property<T: Default>(
    row: &IWbemClassObject,
    name: PCWSTR,
    read: impl FnOnce(&VARIANT) -> T,
) -> T {
    let mut value = VARIANT::default();
    // SAFETY: name is a static wide string. The property is copied before clearing its owned VARIANT.
    unsafe {
        if row.Get(name, 0, &mut value, None, None).is_err() {
            return T::default();
        }
        let result = read(&value);
        let _ = VariantClear(&mut value);
        result
    }
}

fn string(row: &IWbemClassObject, name: PCWSTR) -> String {
    property(row, name, |value| {
        let mut buffer = [0; 1024];
        // SAFETY: the input VARIANT is live and the buffer length is passed with the slice.
        if unsafe { VariantToString(value, &mut buffer) }.is_err() {
            return String::new();
        }
        let len = buffer
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..len])
    })
}

fn number(row: &IWbemClassObject, name: PCWSTR) -> u32 {
    property(row, name, |value| {
        // SAFETY: the property VARIANT remains valid for the duration of this conversion.
        unsafe { VariantToUInt32(value) }.unwrap_or_default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_wmi_class_returns_an_error_after_com_cleanup() {
        let error =
            query(r"ROOT\WMI", "SELECT * FROM StellarmeterAbsentClass", |_| ()).unwrap_err();
        assert!(!error.to_string().is_empty());
    }

    #[test]
    fn local_wmi_reads_text_and_unsigned_properties() -> Result<()> {
        let rows = query(
            r"ROOT\CIMV2",
            "SELECT Caption, NumberOfProcesses FROM Win32_OperatingSystem",
            |row| {
                (
                    string(row, w!("Caption")),
                    number(row, w!("NumberOfProcesses")),
                )
            },
        )?;
        assert!(
            rows.iter()
                .any(|(name, count)| !name.is_empty() && *count > 0)
        );
        Ok(())
    }
}
