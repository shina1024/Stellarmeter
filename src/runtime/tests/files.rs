mod view;
use super::*;
use std::fs;
use tempfile::TempDir;

fn sample(options: &str) -> Result<(TempDir, Skin)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("data");
    fs::create_dir_all(root.join("nested").join("empty"))?;
    for (file, bytes) in [
        ("alpha.txt", "one"),
        ("list.TXT", "two!"),
        ("nested/log.csv", "a,b,c"),
        ("nested/雪.txt", "snow"),
    ] {
        fs::write(root.join(file), bytes)?;
    }
    let path = dir.path().join("Sample.ini");
    fs::write(
        &path,
        format!("[Rainmeter]\nUpdate=-1\nAccurateText=1\n{options}"),
    )?;
    let skin = Skin::load(&path)?;
    Ok((dir, skin))
}

#[test]
fn folder_info_shares_recursive_filtered_totals_and_honors_the_scan_interval() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[Top]
Measure=FolderInfo
Folder=data
[Root]
Measure=Plugin
Plugin=Plugins\FolderInfo.dll
Folder=#CURRENTPATH#data
IncludeSubFolders=1
RegExpFilter=(?i)\.txt$
[Dirs]
Measure=FolderInfo
Folder=[ROOT]
InfoType=FolderCountStr
[Size]
Measure=FolderInfo
Folder=[Root]
InfoType=FolderSize
[Text]
Meter=String
DynamicVariables=1
Text=[Top] / [Root] / [Dirs] / [Size]
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "2 / 3 / 2 / 11");
    fs::write(dir.path().join("data/extra.txt"), "123")?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "2 / 3 / 2 / 11");
    skin.execute(
        r#"[!SetOption Root RegExpFilter "\.txt$"][!Update]"#,
        "text",
        morning(),
    )?;
    assert_eq!(layer(&skin, "text").text, "2 / 3 / 2 / 10");
    Ok(())
}

#[test]
fn file_scan_ignores_late_results_and_refreshes_dependents_without_a_timer() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[Root]
Measure=FolderInfo
Folder=data
IfEqualValue=0
IfEqualAction=[!SetVariable SawEmpty 1]
[Size]
Measure=FolderInfo
Folder=[Root]
InfoType=FolderSizeStr
[Text]
Meter=String
MeasureName=Size
Text=%1 bytes
"#,
    )?;
    skin.measures.background_updates = true;
    skin.tick(morning())?;
    let (name, old) = skin.measures.scans().pop().unwrap();
    assert!(skin.measures.scans().is_empty());
    assert_eq!(skin.ini.variable("sawempty"), None);
    skin.execute(
        r#"[!SetOption Root Folder "data\nested"][!Update]"#,
        "text",
        morning(),
    )?;
    let (_, next) = skin.measures.scans().pop().unwrap();
    assert!(
        skin.measures
            .scanned(&skin.ini, &name, &old, old.run()?)?
            .is_empty()
    );
    let updates = skin
        .measures
        .scanned(&skin.ini, &name, &next, next.run()?)?;
    assert_eq!(updates.len(), 2);
    assert!(skin.after_fetch(updates, morning())?.redraw);
    assert_eq!(layer(&skin, "text").text, "9 bytes");
    assert_eq!(skin.ini.variable("sawempty"), None);
    assert!(
        skin.measures
            .scanned(&skin.ini, &name, &next, next.run()?)?
            .is_empty()
    );
    Ok(())
}

#[test]
fn quote_updates_changed_text_files_and_supports_plugin_paths_and_substitutions() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[Entry]
Measure=Plugin
Plugin=Plugins\QuotePlugin.dll
PathName=data\alpha.txt
Substitute="one":"First"
[Text]
Meter=String
MeasureName=Entry
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "First");
    assert_eq!(skin.measures.values["entry"].value, 0.);
    let utf16: Vec<u8> = "\u{feff}冬の月"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    fs::write(dir.path().join("data/alpha.txt"), utf16)?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "冬の月");
    Ok(())
}

#[test]
fn quote_file_filters_preserve_empty_semicolon_entries() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[Empty]
Measure=Quote
PathName=data
FileFilter=
[EmptySegments]
Measure=Quote
PathName=data
FileFilter=";"
[Text]
Meter=String
DynamicVariables=1
Text=[EmptySegments]|[Empty]
"#,
    )?;
    skin.measures.background_updates = true;
    skin.tick(morning())?;
    let jobs = skin.measures.scans();
    assert_eq!(jobs.len(), 2);
    for (name, job) in jobs {
        let updates = skin.measures.scanned(&skin.ini, &name, &job, job.run()?)?;
        skin.after_fetch(updates, morning())?;
    }
    assert_eq!(
        skin.measures.values["emptysegments"].text.as_deref(),
        Some("")
    );
    assert!(
        !skin.measures.values["empty"]
            .text
            .as_deref()
            .unwrap_or("")
            .is_empty()
    );
    Ok(())
}

#[test]
fn folder_info_ignores_invalid_regexp_filters() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[Broken]
Measure=FolderInfo
Folder=data
RegExpFilter=(
[Text]
Meter=String
DynamicVariables=1
Text=[Broken]
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "text").text, "2");
    Ok(())
}

#[test]
fn asynchronous_quote_binds_a_filtered_image_and_subfolders_can_be_disabled() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[Pick]
Measure=Quote
PathName=data
FileFilter=*.jpg;pic?.png
[Flat]
Measure=Quote
PathName=data
FileFilter=*.PNG
Subfolders=0
[Art]
Meter=Image
MeasureName=Pick
"#,
    )?;
    let source = dir.path().join("data/nested/pic8.PNG");
    image::RgbaImage::new(18, 9).save(&source)?;
    skin.measures.background_updates = true;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["pick"].text.as_deref(), Some(""));
    let jobs = skin.measures.scans();
    assert_eq!(jobs.len(), 2);
    for (name, job) in jobs {
        let updates = skin.measures.scanned(&skin.ini, &name, &job, job.run()?)?;
        skin.after_fetch(updates, morning())?;
    }
    assert_eq!(skin.measures.values["flat"].text.as_deref(), Some(""));
    let picked = skin.measures.values["pick"].text.as_ref().unwrap();
    assert_eq!(Path::new(picked), source);
    assert_eq!(layer(&skin, "art").meter.content_size(), (18., 9.));
    Ok(())
}
