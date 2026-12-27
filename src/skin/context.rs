use crate::ini::{Ini, Options};
use anyhow::Result;

pub(super) fn resolve_config(ini: &Ini) -> Result<Options> {
    let mut config = ini.resolve("rainmeter")?;
    for (key, value) in &mut config {
        if !key
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .ends_with("action")
            && (value.contains("[$") || value.contains("[#"))
        {
            *value = crate::section::expand_in("rainmeter", value, &Default::default(), ini);
        }
    }
    Ok(config)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextEntry {
    pub title: String,
    pub action: String,
    pub separator: bool,
}

const MAX_CONTEXT_ITEMS: usize = 25;

fn is_separator(title: &str) -> bool {
    title.chars().all(|c| c == '-')
}

fn truncate_title(title: &str) -> String {
    if title.chars().count() <= 30 {
        return title.to_owned();
    }
    let mut out: String = title.chars().take(29).collect();
    out.push('…');
    out
}

pub(super) fn context_entries(ini: &Ini) -> Result<Vec<ContextEntry>> {
    let config = resolve_config(ini)?;
    let mut entries = Vec::new();
    for index in 1..=MAX_CONTEXT_ITEMS {
        let title_key = if index == 1 {
            "contexttitle".to_owned()
        } else {
            format!("contexttitle{index}")
        };
        let action_key = if index == 1 {
            "contextaction".to_owned()
        } else {
            format!("contextaction{index}")
        };
        let title = config.get(&title_key).map_or("", String::as_str);
        let action = config.get(&action_key).map_or("", String::as_str);
        if title.is_empty() {
            break;
        }
        let separator = is_separator(title);
        if action.is_empty() && !separator {
            break;
        }
        entries.push(ContextEntry {
            title: if separator {
                title.to_owned()
            } else {
                truncate_title(title)
            },
            action: action.to_owned(),
            separator,
        });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ini::Ini;

    fn entries(raw: &str) -> Result<Vec<ContextEntry>> {
        let ini = Ini::parse(format!("[Rainmeter]\n{raw}\n").as_bytes())?;
        context_entries(&ini)
    }

    #[test]
    fn numbered_titles_and_actions_build_custom_entries() -> Result<()> {
        let items = entries(
            "ContextTitle=Open\nContextAction=[!Refresh]\n\
             ContextTitle2=---\n\
             ContextTitle3=Close\nContextAction3=[!DeactivateConfig]",
        )?;
        assert_eq!(items.len(), 3);
        assert_eq!(
            (items[0].title.as_str(), items[0].action.as_str()),
            ("Open", "[!Refresh]")
        );
        assert!(items[1].separator);
        assert!(items[1].action.is_empty());
        assert_eq!(
            (items[2].title.as_str(), items[2].action.as_str()),
            ("Close", "[!DeactivateConfig]")
        );
        Ok(())
    }

    #[test]
    fn stops_at_missing_actions_and_truncates_long_titles() -> Result<()> {
        let items = entries(
            "ContextTitle=This title is definitely longer than thirty characters\n\
             ContextAction=[!Refresh]\nContextTitle2=Ignored\n",
        )?;
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title.chars().count(), 30);
        assert!(items[0].title.ends_with('…'));
        assert!(
            entries("ContextTitle=No action\nContextTitle2=Later\nContextAction2=[!Refresh]")?
                .is_empty()
        );
        let separator = entries("ContextTitle=---\nContextAction=[!Refresh]")?;
        assert_eq!(separator.len(), 1);
        assert!(separator[0].separator);
        Ok(())
    }

    #[test]
    fn variables_are_expanded_when_the_menu_is_built() -> Result<()> {
        let mut ini = Ini::parse(
            b"[Variables]\nLabel=Refresh\n[Rainmeter]\nContextTitle=#Label#\nContextAction=[!Refresh]\n",
        )?;
        ini.section_mut("variables")
            .insert("label".into(), "Reload".into());
        let items = context_entries(&ini)?;
        assert_eq!(items[0].title, "Reload");
        Ok(())
    }
}
