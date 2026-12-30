use super::*;
use crate::{measure::Clock, skin::Skin};
use chrono::{Local, Locale};

#[test]
fn refresh_reads_grouped_edits_to_the_skin_and_included_variables() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state.inc");
    let original = "; keep\n[VARIABLES]\n  coUnt  = old\nHelp = x\n\n[Style]\nFontFace=Segoe UI\n";
    fs::write(&state, original)?;
    let path = dir.path().join("Demo.ini");
    fs::write(
        &path,
        r#"[Rainmeter]
@Include=state.inc
OnRefreshAction=[!WriteKeyValue Variables Count "(10 / 3)" "state.inc"][!WriteKeyValue Variables Added "red#CRLF#blue" "state.inc"][!WriteKeyValue NewSection Title "a b" "state.inc"][!WriteKeyValue Variables Local on]
[Variables]
Local=off
[Text]
Meter=String
Text=#Count# / #Local# / #Added#
"#,
    )?;
    let clock = Clock {
        now: Local::now(),
        locale: Locale::en_US,
    };
    let mut skin = Skin::load(&path)?;
    let effects = skin.tick(clock)?;
    assert_eq!(fs::read_to_string(&state)?, original);
    assert_eq!(effects.commands.len(), 4);
    save(
        &skin.ini,
        effects
            .commands
            .into_iter()
            .map(|e| match e {
                crate::runtime::Effect::Write(change) => change,
                _ => panic!("expected write"),
            })
            .collect(),
    );
    assert_eq!(skin.layers[0].text, "old / off / #Added#");
    assert_eq!(
        fs::read_to_string(&state)?,
        "; keep\n[VARIABLES]\n  coUnt  =3.33333\r\nHelp = x\nAdded=red#CRLF#blue\r\n\n[Style]\nFontFace=Segoe UI\n\r\n[NewSection]\r\nTitle=a b\r\n"
    );
    let mut reloaded = Skin::load(&path)?;
    reloaded.tick(clock)?;
    assert_eq!(reloaded.layers[0].text, "3.33333 / on / red\nblue");
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}

#[test]
fn preserves_boms_and_handles_files_without_a_final_newline() -> Result<()> {
    let source = "[Settings]\nLevel=low";
    let expected = "[Settings]\nLevel=low\r\nTitle=日本語\r\n";
    let edit = [Change::new("settings", "Title", "日本語", None)?];
    let utf16 = |s: &str| {
        std::iter::once(0xfeff)
            .chain(s.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    assert_eq!(document::edit(&utf16(source), &edit)?, utf16(expected));
    assert_eq!(
        document::edit(&utf16(source)[2..], &edit)?,
        &utf16(expected)[2..]
    );
    for prefix in ["", "\u{feff}"] {
        let bytes = document::edit(format!("{prefix}{source}").as_bytes(), &edit)?;
        assert_eq!(bytes, format!("{prefix}{expected}").as_bytes());
    }
    assert_eq!(
        document::edit(&[], &edit)?,
        "[settings]\r\nTitle=日本語\r\n".as_bytes()
    );
    assert_eq!(document::ansi("雪", 932)?, [0x90, 0xe1]);
    assert_eq!(document::ansi("café", 1252)?, b"caf\xe9");
    assert!(document::ansi("雪", 1252).is_err());
    Ok(())
}

#[test]
fn only_accepts_regular_existing_local_files_in_allowed_directories() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let suite = temp.path().join("Skins").join("Suite");
    fs::create_dir_all(&suite)?;
    let skin = suite.join("Sample.ini");
    fs::write(&skin, "[Rainmeter]\nUpdate=500")?;
    let outside = temp.path().join("other.inc");
    fs::write(&outside, "untouched")?;
    let ini = Ini::load(&skin, None)?;
    assert_eq!(
        destination(&ini, Path::new("Sample.ini"), true)?,
        skin.canonicalize()?
    );
    for name in [
        "",
        ".",
        "missing.inc",
        r"..\Suite\Sample.ini",
        "Sample.ini:extra",
        r"\\server\share\a.inc",
    ] {
        assert!(destination(&ini, Path::new(name), true).is_err(), "{name}");
    }
    assert!(destination(&ini, &outside, true).is_err());
    assert!(Change::new("Bad]\r\n[Other", "Key", "a", None).is_err());
    assert!(Change::new("Test", "Key\nOther", "a", None).is_err());
    assert!(Change::new("Test", "Key", "a\0b", None).is_err());
    assert_eq!(fs::read_to_string(&outside)?, "untouched");
    Ok(())
}

#[test]
fn preserves_literal_strings_empty_values_and_multiline_input() -> Result<()> {
    let changes = [
        Change::new("A", "First", "(literal text)", None)?,
        Change::new("A", "Second", "", None)?,
        Change::new("A", "Third", "a\r\nb\rc\nd", None)?,
        Change::new("A", "Formula", "(4*5)", None)?,
    ];
    let bytes = document::edit(b"[A]\r\nSecond=before\r\n", &changes)?;
    assert_eq!(
        bytes,
        b"[A]\r\nSecond=\r\nFirst=(literal text)\r\nThird=a#CRLF#b#CRLF#c#CRLF#d\r\nFormula=20\r\n"
    );
    Ok(())
}

#[test]
fn replaces_a_named_section_without_touching_other_sections() -> Result<()> {
    let original = b"[Rainmeter]\r\nA=1\r\n\r\n[GameMode_v1]\r\nold=1\r\n\r\n[Other]\r\nB=2\r\n";
    let entries = vec![
        ("star9".to_owned(), "Quiet".to_owned()),
        ("stop9".to_owned(), "9".to_owned()),
    ];
    let bytes = document::replace_section(original, "GameMode_v1", &entries)?;
    assert_eq!(
        bytes,
        b"[Rainmeter]\r\nA=1\r\n\r\n[Other]\r\nB=2\r\n\r\n[GameMode_v1]\r\nstar9=Quiet\r\nstop9=9\r\n"
    );
    let utf16 = |s: &str| {
        std::iter::once(0xfeff)
            .chain(s.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let original = utf16("[Rainmeter]\nA=1\n[GameMode_v1]\nold=1\n");
    let expected = utf16("[Rainmeter]\nA=1\n\r\n[GameMode_v1]\r\nstar9=Quiet\r\n");
    assert_eq!(
        document::replace_section(&original, "GameMode_v1", &entries[..1])?,
        expected
    );
    Ok(())
}
