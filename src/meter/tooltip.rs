use super::numeric::NumericFormat;
use crate::{formula::number, ini::Options, measure::Readings};
use anyhow::Result;

#[derive(PartialEq)]
pub struct Tooltip {
    pub text: String,
    pub title: String,
    pub icon: String,
    pub width: i32,
    pub balloon: bool,
}

pub fn resolve(opts: &Options, values: &Readings, hidden: bool) -> Result<Option<Tooltip>> {
    let Some(template) = opts.get("tooltiptext").filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if opts.get("tooltiphidden").map_or(hidden, |s| s == "1") {
        return Ok(None);
    }
    let mut text = template.clone();
    let mut title = opts.get("tooltiptitle").cloned().unwrap_or_default();
    if text.contains('%') || title.contains('%') {
        let limit = match opts.get("meter").map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("string" | "line" | "image") => opts.len(),
            Some("histogram") => 2,
            _ => 1,
        };
        let format = NumericFormat::tooltip();
        let mut bound = Vec::new();
        for i in 1..=limit {
            let key = if i == 1 {
                "measurename".into()
            } else {
                format!("measurename{i}")
            };
            let Some(name) = opts.get(&key).filter(|s| !s.is_empty()) else {
                break;
            };
            bound.push(values.get(&name.to_ascii_lowercase()));
        }
        for (index, value) in bound.into_iter().enumerate().rev() {
            if let Some(reading) = value {
                let token = format!("%{}", index + 1);
                let value = format.format(reading)?;
                text = text.replace(&token, &value);
                title = title.replace(&token, &value);
            }
        }
    }
    if text.is_empty() {
        return Ok(None);
    }
    let width = opts.get("tooltipwidth").map_or(Ok(1000.), |s| number(s))? as i32;
    Ok(Some(Tooltip {
        text,
        title: title.lines().next().unwrap_or_default().into(),
        icon: opts.get("tooltipicon").cloned().unwrap_or_default(),
        width,
        balloon: opts.get("tooltiptype").is_some_and(|s| s == "1"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::Reading;

    #[test]
    fn tooltip_has_its_own_numeric_format_and_meter_visibility_overrides_skin_defaults()
    -> Result<()> {
        let mut opts = Options::from([
            ("meter".into(), "String".into()),
            ("measurename".into(), "Bytes".into()),
            ("measurename2".into(), "Name".into()),
            ("tooltiptext".into(), "%2\r\n%1B & %1B".into()),
            ("tooltiptitle".into(), "Disk %2".into()),
            ("numofdecimals".into(), "3".into()),
            ("percentual".into(), "1".into()),
            ("tooltipwidth".into(), "(100+20)".into()),
        ]);
        let mut values = Readings::from([
            (
                "bytes".into(),
                Reading {
                    value: 2048.,
                    ..Default::default()
                },
            ),
            (
                "name".into(),
                Reading {
                    text: Some("雨".into()),
                    ..Default::default()
                },
            ),
        ]);
        assert!(resolve(&opts, &values, true)?.is_none());
        opts.insert("tooltiphidden".into(), "0".into());
        let tip = resolve(&opts, &values, true)?.unwrap();
        assert_eq!(tip.title, "Disk 雨");
        assert_eq!(tip.text, "雨\r\n2 kB & 2 kB");
        assert_eq!(tip.width, 120);
        values.get_mut("bytes").unwrap().value = 3_145_728.;
        assert_eq!(
            resolve(&opts, &values, false)?.unwrap().text,
            "雨\r\n3 MB & 3 MB"
        );
        opts.insert("tooltiphidden".into(), "1".into());
        assert!(resolve(&opts, &values, false)?.is_none());
        Ok(())
    }
}
