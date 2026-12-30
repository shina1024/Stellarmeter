use anyhow::{Result, ensure};

pub(crate) fn lookup(name: &str) -> Option<String> {
    if name.is_empty() || name.contains(['\0', '=']) || name.len() > 32_767 {
        return None;
    }
    std::env::var(name).ok()
}

fn expand_mode(input: &str, non_bracketed: bool, bracketed_allowed: bool) -> Result<String> {
    let mut output = String::new();
    let mut copied = 0;
    for (i, _) in input.match_indices('%') {
        if i < copied {
            continue;
        }
        let bracketed = input[..i].ends_with('[');
        if bracketed && !bracketed_allowed || !bracketed && !non_bracketed {
            continue;
        }
        let tail = &input[i + 1..];
        let Some(end) = tail.find(['%', '[', ']']) else {
            break;
        };
        let delimiter = if bracketed { b']' } else { b'%' };
        if tail.as_bytes()[end] != delimiter {
            continue;
        }
        if let Some(value) = lookup(&tail[..end]) {
            let start = i - usize::from(bracketed);
            output.push_str(&input[copied..start]);
            output.push_str(&value);
            ensure!(output.len() <= 1_048_576, "environment expansion limit");
            copied = i + end + 2;
        }
    }
    output.push_str(&input[copied..]);
    Ok(output)
}

pub(super) fn expand(input: &str, legacy: bool) -> Result<String> {
    expand_mode(input, legacy, true)
}

pub(super) fn expand_legacy(input: &str) -> Result<String> {
    expand_mode(input, true, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ini::Ini, section, skin::Skin};
    use anyhow::Context;
    use std::{fs, path::Path};

    #[test]
    fn legacy_names_coexist_with_format_codes_bindings_and_unknown_names() -> Result<()> {
        let env = std::env::var("SystemDrive")?;
        let input = "%H:%M:%S   %1   55%   %SystemDrive%%systemdrive%  [%SystemDrive] [%Missing_x8s] %Missing_x8s%";
        assert_eq!(
            expand(input, true)?,
            format!("%H:%M:%S   %1   55%   {env}{env}  {env} [%Missing_x8s] %Missing_x8s%")
        );
        assert_eq!(expand(input, false)?, input.replace("[%SystemDrive]", &env));
        assert_eq!(
            expand("[*%SystemDrive*] [%%] % %", true)?,
            "[*%SystemDrive*] [%%] % %"
        );
        Ok(())
    }

    #[test]
    fn syntax_version_selects_environment_forms_and_text_metrics() -> Result<()> {
        let env = std::env::var("SystemDrive")?;
        for version in [1, 2] {
            let data = format!(
                "[Rainmeter]\nSyntaxVersion={version}\nAccurateText=0\n\
                [Variables]\nKey=SystemDrive\nEnv=%systemdrive%\n\
                [Title]\nMeter=String\nText=%SystemDrive% / [%#Key#] / [%[#Key]] / #Env# / [*%SystemDrive*]"
            );
            let ini = Ini::parse(data.as_bytes())?;
            let opts = ini.resolve("title")?;
            let out = section::expand(&opts["text"], &Default::default(), &ini);
            let first = if version == 1 {
                env.as_str()
            } else {
                "%SystemDrive%"
            };
            assert_eq!(
                out,
                format!("{first} / {env} / {env} / {env} / [%SystemDrive]")
            );
            assert_eq!(
                Skin::from_ini(ini, Path::new("."))?.accurate_text(),
                version == 2
            );
        }
        assert!(Ini::parse(b"[Rainmeter]\nSyntaxVersion=3").is_err());
        Ok(())
    }

    #[test]
    fn app_version_accepts_supported_versions_and_rejects_newer_requirements() -> Result<()> {
        for version in [
            "0",
            "4.5.28",
            "5.0",
            "5.0.3",
            "5.0.3.5430",
            "5000000",
            "5000003",
            "(5000000)",
            "5abc",
            "5000003abc",
            "5abc.0",
            "invalid",
        ] {
            Ini::parse(format!("[Rainmeter]\nAppVersion={version}\n").as_bytes())
                .with_context(|| format!("expected {version} to be accepted"))?;
        }
        for version in [
            "5.0.3.5431",
            "5.0.4",
            "5.1",
            "6.0",
            "5001000",
            "6000000",
            "(6000000)",
            "6000000abc",
        ] {
            assert!(
                Ini::parse(format!("[Rainmeter]\nAppVersion={version}\n").as_bytes()).is_err(),
                "expected {version} to be rejected"
            );
        }
        Ok(())
    }

    #[test]
    fn environment_works_in_include_names_and_legacy_image_directories() -> Result<()> {
        let temp = tempfile::tempdir_in(std::env::var("TEMP")?)?;
        let name = temp.path().file_name().unwrap().to_string_lossy();
        let path = temp.path().join("Demo.ini");
        fs::write(
            temp.path().join("test.inc"),
            "[Variables]\nName=from include",
        )?;
        for version in [1, 2] {
            fs::write(
                &path,
                format!(
                    "[Rainmeter]\nSyntaxVersion={version}\n@Include=[%TEMP]\\{name}\\test.inc\n\
                [Icon]\nMeter=Image\nPath=legacy\n[Modern]\nMeter=Image\nPath=legacy\nImagePath=modern"
                ),
            )?;
            let ini = Ini::load(&path, None)?;
            assert_eq!(ini.variable("name"), Some("from include"));
            let expected = if version == 1 {
                temp.path().join("legacy")
            } else {
                temp.path().to_owned()
            };
            assert_eq!(Path::new(&ini.resolve("icon")?["imagepath"]), expected);
            assert_eq!(
                Path::new(&ini.resolve("modern")?["imagepath"]),
                temp.path().join("modern")
            );
        }
        Ok(())
    }

    #[test]
    fn webparser_downloadfile_resolves_under_skin_download_folder_and_rejects_escapes() -> Result<()>
    {
        let temp = tempfile::tempdir_in(std::env::var("TEMP")?)?;
        let path = temp.path().join("Demo.ini");
        fs::write(
            &path,
            "[Good]\nMeasure=WebParser\nURL=https://example.invalid/\nDownload=1\nDownloadFile=images\\pic.png\n\
            [Bad]\nMeasure=WebParser\nURL=https://example.invalid/\nDownload=1\nDownloadFile=..\\escape.png\n\
            [Absolute]\nMeasure=WebParser\nURL=https://example.invalid/\nDownload=1\nDownloadFile=C:\\escape.png\n",
        )?;
        let ini = Ini::load(&path, None)?;
        let good = ini.resolve("good")?;
        assert_eq!(
            Path::new(&good["downloadfile"]),
            temp.path()
                .join("DownloadFile")
                .join("images")
                .join("pic.png")
        );
        assert_eq!(
            Path::new(&good["$skinpath"]).join("WebParserDump.txt"),
            temp.path().join("WebParserDump.txt")
        );
        assert!(ini.resolve("bad").is_err());
        assert!(ini.resolve("absolute").is_err());
        Ok(())
    }

    #[test]
    fn rainmeter_data_webparser_settings_use_current_section_and_legacy_fallback() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("Rainmeter.data");
        fs::write(
            &path,
            "[WebParser]\nUserAgent=Current Agent\n[WebParser.dll]\nUserAgent=Legacy Agent\nProxyServer=legacy:8080\n",
        )?;
        let settings = super::super::load_webparser_settings(&path).expect("settings");
        assert_eq!(settings.user_agent.as_deref(), Some("Current Agent"));
        assert_eq!(settings.proxy_server.as_deref(), Some("legacy:8080"));

        let mut ini = Ini::parse(b"[Feed]\nMeasure=WebParser\nURL=https://example.invalid/\n")?;
        ini.builtins
            .insert("currentpath".into(), "C:\\Demo\\".into());
        ini.builtins
            .insert("$webparseruseragent".into(), "Current Agent".into());
        ini.builtins
            .insert("$webparserproxyserver".into(), "legacy:8080".into());
        let opts = ini.resolve("feed")?;
        assert_eq!(opts["$webparseruseragent"], "Current Agent");
        assert_eq!(opts["$webparserproxyserver"], "legacy:8080");
        Ok(())
    }
}
