use super::string::NumberFormat;
use crate::ini::Options;
use anyhow::Result;
use std::fmt::Write;
use windows::{
    Win32::{
        Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS},
        System::Registry::{HKEY_PERFORMANCE_DATA, REG_VALUE_TYPE, RegQueryValueExW},
    },
    core::PCWSTR,
};
use windows_registry::{
    CLASSES_ROOT, CURRENT_CONFIG, CURRENT_USER, Key, LOCAL_MACHINE, Type, Value,
};

const MAX_PERFORMANCE_DATA_SIZE: u32 = 64 * 1024 * 1024;

pub struct Registry {
    root: RegistryRoot,
    path: String,
    output: Output,
    delimiter: String,
    number: NumberFormat,
}

enum RegistryRoot {
    Standard(&'static Key),
    PerformanceData,
    DynData,
}

enum Output {
    Value(String),
    SubKeys,
    Values,
}

impl Registry {
    pub fn parse(opts: &Options, source: &str) -> Result<Self> {
        let root_raw = opts.get("reghkey").map(String::as_str).unwrap_or("");
        let root = match root_raw.to_ascii_uppercase().as_str() {
            "" | "HKEY_CURRENT_USER" => RegistryRoot::Standard(CURRENT_USER),
            "HKEY_LOCAL_MACHINE" => RegistryRoot::Standard(LOCAL_MACHINE),
            "HKEY_CLASSES_ROOT" => RegistryRoot::Standard(CLASSES_ROOT),
            "HKEY_CURRENT_CONFIG" => RegistryRoot::Standard(CURRENT_CONFIG),
            "HKEY_PERFORMANCE_DATA" => RegistryRoot::PerformanceData,
            "HKEY_DYN_DATA" => RegistryRoot::DynData,
            _ => {
                super::invalid_enum(source, "RegHKey", root_raw);
                RegistryRoot::Standard(CURRENT_USER)
            }
        };
        let output_raw = opts.get("outputtype").map(String::as_str).unwrap_or("");
        let output = match output_raw.to_ascii_lowercase().as_str() {
            "" | "value" => Output::Value(opts.get("regvalue").cloned().unwrap_or_default()),
            "subkeylist" => Output::SubKeys,
            "valuelist" => Output::Values,
            _ => {
                super::invalid_enum(source, "OutputType", output_raw);
                Output::Value(opts.get("regvalue").cloned().unwrap_or_default())
            }
        };
        Ok(Self {
            root,
            output,
            path: opts.get("regkey").cloned().unwrap_or_default(),
            delimiter: opts
                .get("outputdelimiter")
                .cloned()
                .unwrap_or_else(|| "\n".into()),
            number: NumberFormat::parse(opts, source)?,
        })
    }

    pub fn read(&self) -> (f64, Option<String>) {
        let (number, text) = self.query().unwrap_or_default();
        (number, (!text.is_empty()).then_some(text))
    }

    fn query(&self) -> Result<(f64, String)> {
        match self.root {
            RegistryRoot::Standard(root) => {
                let key = root.open(&self.path)?;
                let names = match &self.output {
                    Output::Value(name) => return self.decode(key.get_value(name)?),
                    Output::SubKeys => key.keys()?.collect::<Vec<_>>(),
                    Output::Values => key.values()?.map(|(name, _)| name).collect(),
                };
                Ok((0., names.join(&self.delimiter)))
            }
            RegistryRoot::PerformanceData => self.query_performance_data(),
            RegistryRoot::DynData => Ok(Default::default()),
        }
    }

    fn query_performance_data(&self) -> Result<(f64, String)> {
        let name = match &self.output {
            Output::Value(name) if !name.is_empty() => name.as_str(),
            Output::Value(_) if !self.path.is_empty() => self.path.as_str(),
            _ => return Ok(Default::default()),
        };
        let _com = crate::com::Com::enter()?;
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut buffer_size: u32 = 128;
        let mut buffer = vec![0u8; buffer_size as usize];

        loop {
            let mut result_size = buffer_size;
            let mut value_type = REG_VALUE_TYPE(0);
            // SAFETY: wide is NUL-terminated UTF-16; buffer is writable for buffer_size bytes;
            // result_size and value_type are valid output pointers for this synchronous call.
            let result = unsafe {
                RegQueryValueExW(
                    HKEY_PERFORMANCE_DATA,
                    PCWSTR(wide.as_ptr()),
                    None,
                    Some(&mut value_type as *mut REG_VALUE_TYPE),
                    Some(buffer.as_mut_ptr()),
                    Some(&mut result_size as *mut u32),
                )
            };
            if result == ERROR_SUCCESS {
                buffer.truncate(result_size.min(buffer_size) as usize);
                let mut value = Value::from(buffer.as_slice());
                value.set_ty(Type::from(value_type.0));
                return self.decode(value);
            }
            if result != ERROR_MORE_DATA {
                return Ok(Default::default());
            }
            if buffer_size >= MAX_PERFORMANCE_DATA_SIZE {
                return Ok(Default::default());
            }
            buffer_size = (buffer_size * 2).min(MAX_PERFORMANCE_DATA_SIZE);
            buffer.resize(buffer_size as usize, 0);
        }
    }

    fn decode(&self, value: Value) -> Result<(f64, String)> {
        match value.ty() {
            Type::U32 => Ok((u32::try_from(value)? as f64, String::new())),
            Type::U64 => Ok((u64::try_from(value)? as i64 as f64, String::new())),
            Type::String | Type::ExpandString => {
                let text = String::try_from(value)?;
                Ok((self.number.convert(&text), text))
            }
            Type::MultiString => {
                let lines = Vec::<String>::try_from(value)?;
                let number = lines.first().map_or(0., |s| self.number.convert(s));
                Ok((number, lines.join(&self.delimiter)))
            }
            Type::Bytes => {
                let mut text = String::with_capacity(value.len() * 2);
                for byte in value.iter() {
                    write!(text, "{byte:02X}")?;
                }
                Ok((0., text))
            }
            Type::Other(_) => Ok(Default::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_binary_numeric_and_unexpanded_strings() -> Result<()> {
        let reg = Registry::parse(&Options::new(), "Registry")?;
        assert!(matches!(&reg.output, Output::Value(name) if name.is_empty()));
        assert_eq!(reg.decode(u32::MAX.into())?, (4294967295., String::new()));
        assert_eq!(
            reg.decode((1_u64 << 40).into())?,
            (1099511627776., String::new())
        );
        assert_eq!(reg.decode(u64::MAX.into())?, (-1., String::new()));
        assert_eq!(
            reg.decode(Value::from(&[0, 10, 175, 255][..]))?,
            (0., "000AAFFF".into())
        );
        let mut raw = Value::from(r"%SystemRoot%\System32");
        raw.set_ty(Type::ExpandString);
        assert_eq!(reg.decode(raw)?, (0., r"%SystemRoot%\System32".into()));
        assert_eq!(reg.decode(" -5.7 ms".into())?, (-5.7, " -5.7 ms".into()));
        Ok(())
    }

    #[test]
    fn registry_multi_string_converts_only_the_first_item() -> Result<()> {
        let mut reg = Registry::parse(&Options::new(), "Registry")?;
        let data: Vec<_> = "1,25\0日本語\x003\0\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let mut value = Value::from(data.as_slice());
        value.set_ty(Type::MultiString);
        reg.number = NumberFormat::Locale {
            decimal: ",".into(),
            group: ".".into(),
        };
        assert_eq!(reg.decode(value.clone())?, (1.25, "1,25\n日本語\n3".into()));
        reg.delimiter = "・".into();
        assert_eq!(reg.decode(value)?, (1.25, "1,25・日本語・3".into()));
        Ok(())
    }

    #[test]
    fn registry_current_version_and_missing_values_are_read_only() -> Result<()> {
        let mut opts = Options::from([
            ("reghkey".into(), "hkey_local_machine".into()),
            ("regkey".into(), r"SOFTWARE\Microsoft\Windows NT".into()),
            ("outputtype".into(), "SubKeyList".into()),
            ("outputdelimiter".into(), "|".into()),
        ]);
        let (_, keys) = Registry::parse(&opts, "Registry")?.query()?;
        assert!(keys.split('|').any(|s| s == "CurrentVersion"));
        opts.insert(
            "regkey".into(),
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion".into(),
        );
        opts.insert("outputtype".into(), "ValueList".into());
        let (_, names) = Registry::parse(&opts, "Registry")?.query()?;
        assert!(names.split('|').any(|s| s == "ProductName"));
        opts.remove("outputtype");
        opts.insert("regvalue".into(), "CurrentBuildNumber".into());
        let (number, text) = Registry::parse(&opts, "Registry")?.query()?;
        assert!(number > 0.);
        assert_eq!(number, text.parse::<f64>()?);
        opts.insert("regvalue".into(), "StellarmeterMissingValue".into());
        assert_eq!(Registry::parse(&opts, "Registry")?.read(), (0., None));
        opts.insert("regkey".into(), r"SOFTWARE\StellarmeterMissingKey".into());
        assert_eq!(Registry::parse(&opts, "Registry")?.read(), (0., None));
        Ok(())
    }

    #[test]
    fn registry_performance_and_dynamic_roots_are_supported() -> Result<()> {
        let performance = Registry::parse(
            &Options::from([("reghkey".into(), "HKEY_PERFORMANCE_DATA".into())]),
            "Registry",
        )?;
        assert!(matches!(performance.root, RegistryRoot::PerformanceData));
        let dynamic = Registry::parse(
            &Options::from([("reghkey".into(), "HKEY_DYN_DATA".into())]),
            "Registry",
        )?;
        assert!(matches!(dynamic.root, RegistryRoot::DynData));
        Ok(())
    }

    #[test]
    fn registry_invalid_enum_values_fall_back_and_log() -> Result<()> {
        let reg = Registry::parse(
            &Options::from([
                ("reghkey".into(), "HKLM".into()),
                ("outputtype".into(), "Bogus".into()),
                ("regvalue".into(), "CurrentBuildNumber".into()),
            ]),
            "registry-fallback-test",
        )?;
        assert!(matches!(reg.root, RegistryRoot::Standard(_)));
        assert!(matches!(reg.output, Output::Value(ref name) if name == "CurrentBuildNumber"));
        let entries = crate::debug::test_log_entries();
        assert!(entries.iter().any(|(source, message)| {
            source == "registry-fallback-test" && message == "RegHKey=HKLM is not valid"
        }));
        assert!(entries.iter().any(|(source, message)| {
            source == "registry-fallback-test" && message == "OutputType=Bogus is not valid"
        }));
        Ok(())
    }

    #[test]
    fn registry_performance_data_queries_global() -> Result<()> {
        let opts = Options::from([
            ("reghkey".into(), "HKEY_PERFORMANCE_DATA".into()),
            ("regvalue".into(), "Global".into()),
        ]);
        let (number, text) = Registry::parse(&opts, "Registry")?.query()?;
        assert_eq!(number, 0.);
        assert!(
            text.starts_with("5000450052004600"),
            "unexpected prefix {:?}",
            text.get(..32)
        );
        Ok(())
    }

    #[test]
    fn registry_dynamic_data_returns_default() -> Result<()> {
        let opts = Options::from([
            ("reghkey".into(), "HKEY_DYN_DATA".into()),
            ("regvalue".into(), "PerfData".into()),
        ]);
        let reg = Registry::parse(&opts, "Registry")?;
        assert_eq!(reg.query()?, (0., String::new()));
        assert_eq!(reg.read(), (0., None));
        Ok(())
    }
}
