use super::string::NumberFormat;
use crate::ini::Options;
use anyhow::{Result, bail};
use std::fmt::Write;
use windows_registry::{
    CLASSES_ROOT, CURRENT_CONFIG, CURRENT_USER, Key, LOCAL_MACHINE, Type, USERS, Value,
};

pub struct Registry {
    root: &'static Key,
    path: String,
    output: Output,
    delimiter: String,
    number: NumberFormat,
}

enum Output {
    Value(String),
    SubKeys,
    Values,
}

impl Registry {
    pub fn parse(opts: &Options) -> Result<Self> {
        let root = opts
            .get("reghkey")
            .map_or("HKEY_CURRENT_USER", String::as_str);
        let root = match root.to_ascii_uppercase().as_str() {
            "HKEY_CURRENT_USER" | "HKCU" => CURRENT_USER,
            "HKEY_LOCAL_MACHINE" | "HKLM" => LOCAL_MACHINE,
            "HKEY_CLASSES_ROOT" | "HKCR" => CLASSES_ROOT,
            "HKEY_CURRENT_CONFIG" | "HKCC" => CURRENT_CONFIG,
            "HKEY_USERS" | "HKU" => USERS,
            _ => bail!("unsupported RegHKey {root}"),
        };
        let output = opts.get("outputtype").map_or("Value", String::as_str);
        let output = match output.to_ascii_lowercase().as_str() {
            "value" => Output::Value(opts.get("regvalue").cloned().unwrap_or_default()),
            "subkeylist" => Output::SubKeys,
            "valuelist" => Output::Values,
            _ => bail!("invalid OutputType {output}"),
        };
        Ok(Self {
            root,
            output,
            path: opts.get("regkey").cloned().unwrap_or_default(),
            delimiter: opts
                .get("outputdelimiter")
                .cloned()
                .unwrap_or_else(|| "\n".into()),
            number: NumberFormat::parse(opts)?,
        })
    }

    pub fn read(&self) -> (f64, Option<String>) {
        let (number, text) = self.query().unwrap_or_default();
        (number, (!text.is_empty()).then_some(text))
    }

    fn query(&self) -> Result<(f64, String)> {
        let key = self.root.open(&self.path)?;
        let names = match &self.output {
            Output::Value(name) => return self.decode(key.get_value(name)?),
            Output::SubKeys => key.keys()?.collect::<Vec<_>>(),
            Output::Values => key.values()?.map(|(name, _)| name).collect(),
        };
        Ok((0., names.join(&self.delimiter)))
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
        let reg = Registry::parse(&Options::new())?;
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
        let mut reg = Registry::parse(&Options::new())?;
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
        let (_, keys) = Registry::parse(&opts)?.query()?;
        assert!(keys.split('|').any(|s| s == "CurrentVersion"));
        opts.insert(
            "regkey".into(),
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion".into(),
        );
        opts.insert("outputtype".into(), "ValueList".into());
        let (_, names) = Registry::parse(&opts)?.query()?;
        assert!(names.split('|').any(|s| s == "ProductName"));
        opts.remove("outputtype");
        opts.insert("regvalue".into(), "CurrentBuildNumber".into());
        let (number, text) = Registry::parse(&opts)?.query()?;
        assert!(number > 0.);
        assert_eq!(number, text.parse::<f64>()?);
        opts.insert("regvalue".into(), "StellarmeterMissingValue".into());
        assert_eq!(Registry::parse(&opts)?.read(), (0., None));
        opts.insert("regkey".into(), r"SOFTWARE\StellarmeterMissingKey".into());
        assert_eq!(Registry::parse(&opts)?.read(), (0., None));
        Ok(())
    }
}
