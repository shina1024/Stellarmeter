use super::*;

fn file_action_path<'a>(effects: &'a Effects, expected: &str) -> &'a Path {
    match (expected, effects.commands.as_slice()) {
        ("Open", [Effect::Open(args)]) => Path::new(&args[0]),
        ("Properties", [Effect::Properties(path)])
        | ("ContextMenu", [Effect::ContextMenu(path)]) => Path::new(path),
        _ => panic!("expected a single {expected} action"),
    }
}

fn directory(extra: &str) -> Result<(TempDir, Skin)> {
    let mut config = format!(
        r#"
[Main]
Measure=Plugin
Plugin=Plugins\FileView.dll
Path=#CURRENTPATH#data
Count=2
FinishAction=[!SetVariable Finished "done"]
{extra}
"#
    );
    for (name, kind, index, fixed) in [
        ("name", "FileName", 1, 0),
        ("second", "FileName", 2, 0),
        ("wrap", "FileName", 3, 0),
        ("absolute", "FileName", 3, 1),
        ("count", "FileCount", 1, 0),
        ("folders", "FolderCount", 1, 0),
        ("bytes", "FolderSize", 1, 0),
        ("size", "FileSize", 1, 0),
        ("path", "FilePath", 1, 0),
        ("dir", "PathToFile", 1, 0),
        ("ext", "FileType", 2, 0),
        ("date", "FileDate", 1, 0),
    ] {
        config.push_str(&format!(
            "[{name}]\nMeasure=FileView\nPath=[MAIN]\nType={kind}\nIndex={index}\nIgnoreCount={fixed}\n"
        ));
    }
    config.push_str(
        "[Output]\nMeter=String\nText=[name]|[second]|[wrap]|[absolute]\nDynamicVariables=1",
    );
    sample(&config)
}

fn run(skin: &mut Skin, measure: &str, command: &str) -> Result<Effects> {
    skin.execute(
        &format!(r#"[!CommandMeasure {measure} "{command}"]"#),
        "output",
        morning(),
    )
}

fn counts(skin: &Skin) -> [u64; 3] {
    ["count", "folders", "bytes"].map(|key| skin.measures.values[key].value as u64)
}

#[test]
fn file_measures_evaluate_recursive_filters_and_absolute_index_formulas() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[All]
Measure=FileView
Path=data
Count=(1+1)
Recursive=(1+1)
SortType=Size
SortAscending=(1-1)
HideExtensions=-1
[Top]
Measure=FileView
Path=[All]
Type=FileName
[Third]
Measure=FileView
Path=[All]
Type=FileName
Index=(1+2)
IgnoreCount=(2)
[Folder]
Measure=FolderInfo
Folder=data
IncludeSubFolders=(1)
[Quote]
Measure=Quote
PathName=data
FileFilter=*.csv
Subfolders=(2-1)
[Output]
Meter=String
DynamicVariables=1
Text=[Top]|[Third]|[Folder]
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "output").text, "log|list|4");
    assert!(
        skin.measures.values["quote"]
            .text
            .as_deref()
            .unwrap()
            .ends_with("log.csv")
    );
    run(&mut skin, "All", "PageDown")?;
    assert_eq!(layer(&skin, "output").text, "list|list|4");
    Ok(())
}

#[test]
fn fileview_navigation_clamps_pages_and_preserves_absolute_indexes() -> Result<()> {
    let (dir, mut skin) = directory("")?;
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("finished"), Some("done"));
    assert_eq!(counts(&skin), [2, 1, 7]);
    assert_eq!(layer(&skin, "output").text, "..|nested|..|alpha.txt");
    assert_eq!(skin.measures.values["size"].text, None);
    assert_eq!(skin.measures.values["size"].value, 0.);
    assert_eq!(
        skin.measures.values["path"].text,
        skin.measures.values["main"].text
    );
    for (cmd, expected) in [
        ("PageDown", "alpha.txt|list.TXT|alpha.txt|alpha.txt"),
        ("IndexDown 12", "alpha.txt|list.TXT|alpha.txt|alpha.txt"),
        ("IndexUp", "nested|alpha.txt|nested|alpha.txt"),
        ("PageUp", "..|nested|..|alpha.txt"),
        ("IndexDown 2", "alpha.txt|list.TXT|alpha.txt|alpha.txt"),
    ] {
        run(&mut skin, "Main", cmd)?;
        assert_eq!(layer(&skin, "output").text, expected, "{cmd}");
    }
    let values = &skin.measures.values;
    assert_eq!(values["ext"].text.as_deref(), Some("TXT"));
    assert_eq!(values["size"].value, 3.);
    assert_eq!(values["size"].text, None);
    assert!(values["date"].value > 11_644_473_600.);
    assert!(!values["date"].text.as_deref().unwrap().is_empty());
    assert_eq!(values["dir"].text, values["main"].text);
    let path = dir.path().join("data/alpha.txt");
    assert_eq!(Path::new(values["path"].text.as_deref().unwrap()), path);
    for command in ["FollowPath", "Open"] {
        let effects = run(&mut skin, "name", command)?;
        assert_eq!(file_action_path(&effects, "Open"), path);
    }
    let effects = run(&mut skin, "name", "Properties")?;
    assert_eq!(file_action_path(&effects, "Properties"), path);
    let effects = run(&mut skin, "name", "ContextMenu")?;
    assert_eq!(file_action_path(&effects, "ContextMenu"), path);
    let effects = run(&mut skin, "Main", "Properties")?;
    assert_eq!(
        file_action_path(&effects, "Properties"),
        dir.path().join("data")
    );
    let effects = run(&mut skin, "Main", "ContextMenu")?;
    assert_eq!(
        file_action_path(&effects, "ContextMenu"),
        dir.path().join("data")
    );
    let manual = dir.path().join("data/Some Folder/Some File.txt");
    fs::create_dir_all(manual.parent().unwrap())?;
    fs::write(&manual, "manual")?;
    let effects = run(
        &mut skin,
        "Main",
        &format!("Properties {}", manual.display()),
    )?;
    assert_eq!(file_action_path(&effects, "Properties"), manual);
    let effects = run(
        &mut skin,
        "Main",
        &format!("ContextMenu {}", manual.display()),
    )?;
    assert_eq!(file_action_path(&effects, "ContextMenu"), manual);
    Ok(())
}

#[test]
fn fileview_unknown_commands_log_rainmeter_warnings() -> Result<()> {
    let (_dir, mut skin) = directory("")?;
    skin.tick(morning())?;
    run(&mut skin, "Main", "Bogus")?;
    run(&mut skin, "Main", "Bogus path")?;
    run(&mut skin, "name", "Bogus")?;
    let messages = crate::debug::test_log_messages();
    assert!(
        messages
            .iter()
            .any(|message| message == "!CommandMeasure: Unknown path: path")
    );
    assert!(
        messages
            .iter()
            .any(|message| message == "!CommandMeasure: Unknown command: Bogus")
    );
    Ok(())
}

#[test]
fn fileview_commands_run_while_parent_is_disabled_or_paused() -> Result<()> {
    let (dir, mut skin) = directory("")?;
    skin.tick(morning())?;
    for state in ["!DisableMeasure Main", "!PauseMeasure Main"] {
        skin.execute(state, "output", morning())?;
        let effects = run(&mut skin, "name", "Open")?;
        assert_eq!(file_action_path(&effects, "Open"), dir.path(), "{state}");
        let effects = run(&mut skin, "Main", "Properties")?;
        assert_eq!(
            file_action_path(&effects, "Properties"),
            dir.path().join("data"),
            "{state}"
        );
    }
    Ok(())
}

#[test]
fn fileview_follows_folders_and_refreshes_on_explicit_update() -> Result<()> {
    let (dir, mut skin) = directory("")?;
    skin.tick(morning())?;
    let effects = run(&mut skin, "Second", "FollowPath")?;
    assert!(effects.commands.is_empty());
    assert_eq!(layer(&skin, "output").text, "..|empty|..|log.csv");
    assert_eq!(counts(&skin), [2, 1, 9]);
    fs::write(dir.path().join("data/nested/new.txt"), "new")?;
    skin.tick(morning())?;
    assert_eq!(counts(&skin), [2, 1, 9]);
    run(&mut skin, "Main", "Update")?;
    assert_eq!(counts(&skin), [3, 1, 12]);
    run(&mut skin, "Name", "FollowPath")?;
    assert_eq!(layer(&skin, "output").text, "..|nested|..|alpha.txt");
    run(&mut skin, "Second", "FollowPath")?;
    run(&mut skin, "Main", "PreviousFolder")?;
    assert_eq!(counts(&skin), [2, 1, 7]);
    Ok(())
}

#[test]
fn fileview_commands_match_rainmeter_parent_child_and_unknown_rules() -> Result<()> {
    let (dir, mut skin) = directory("")?;
    skin.tick(morning())?;
    let parent = dir.path();
    let effects = run(&mut skin, "name", "Open")?;
    assert_eq!(file_action_path(&effects, "Open"), parent);
    let effects = run(&mut skin, "name", "Properties")?;
    assert_eq!(file_action_path(&effects, "Properties"), parent);
    let effects = run(&mut skin, "name", "ContextMenu")?;
    assert_eq!(file_action_path(&effects, "ContextMenu"), parent);

    for (measure, command) in [
        ("name", "Open extra"),
        ("name", "IndexUpfoo"),
        ("Main", "Unknown"),
        ("Main", "PageUp extra"),
        ("Main", "PreviousFolder extra"),
    ] {
        let effects = run(&mut skin, measure, command)?;
        assert!(effects.commands.is_empty(), "{command}");
        assert_eq!(
            layer(&skin, "output").text,
            "..|nested|..|alpha.txt",
            "{command}"
        );
    }

    run(&mut skin, "Main", "PageDown")?;
    run(&mut skin, "Main", "IndexUp 1abc")?;
    assert_eq!(
        layer(&skin, "output").text,
        "nested|alpha.txt|nested|alpha.txt"
    );
    run(&mut skin, "Main", "IndexDown 1abc")?;
    assert_eq!(
        layer(&skin, "output").text,
        "alpha.txt|list.TXT|alpha.txt|alpha.txt"
    );
    Ok(())
}

#[test]
fn fileview_filters_sorting_and_recursion_follow_the_parent_settings() -> Result<()> {
    for (extra, totals, text) in [
        (
            "Recursive=1\nExtensions=TXT",
            [4, 2, 16],
            "..|nested|..|alpha.txt",
        ),
        (
            "Recursive=2\nExtensions=txt\nShowFile=0",
            [3, 0, 11],
            "alpha.txt|list.TXT|alpha.txt|雪.txt",
        ),
        (
            "Recursive=2\nSortType=Size\nSortAscending=0\nHideExtensions=1\nWildcardSearch=*.csv",
            [1, 0, 5],
            "log||log|",
        ),
        (
            "ShowDotDot=0\nShowFolder=0\nSortType=Type\nSortAscending=0",
            [2, 0, 7],
            "list.TXT|alpha.txt|list.TXT|",
        ),
        (
            "Extensions=TXT\nExcludeExtensions=txt\nShowDotDot=0",
            [2, 1, 7],
            "nested|alpha.txt|nested|list.TXT",
        ),
        (
            "Extensions=\nExcludeExtensions=txt\nShowDotDot=0",
            [2, 1, 7],
            "nested|alpha.txt|nested|list.TXT",
        ),
        ("ExcludeExtensions=txt", [0, 1, 0], "..|nested|..|"),
        (
            "Recursive=1\nShowFolder=0\nWildcardSearch=*.TXT",
            [2, 0, 7],
            "..|alpha.txt|..|list.TXT",
        ),
    ] {
        let (_dir, mut skin) = directory(extra)?;
        skin.tick(morning())?;
        assert_eq!(counts(&skin), totals, "{extra}");
        assert_eq!(layer(&skin, "output").text, text, "{extra}");
    }
    Ok(())
}

#[test]
fn empty_fileview_path_lists_drives_without_a_parent_entry() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[Drives]
Measure=FileView
Path=
ShowDotDot=1
[First]
Measure=FileView
Path=[Drives]
Type=FileName
Index=1
[Text]
Meter=String
Text=[First]
DynamicVariables=1
"#,
    )?;
    skin.tick(morning())?;
    let first = skin.measures.values["first"].text.as_deref().unwrap();
    assert_ne!(first, "..");
    assert!(
        first.len() == 3 && first.ends_with(":\\") && first.as_bytes()[0].is_ascii_uppercase(),
        "{first}"
    );
    Ok(())
}

#[test]
fn fileview_scan_publishes_finish_action_and_child_values_together() -> Result<()> {
    let (_dir, mut skin) = directory("ShowDotDot=0")?;
    skin.measures.background_updates = true;
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("finished"), None);
    let (name, job) = skin.measures.scans().pop().unwrap();
    let updates = skin.measures.scanned(&skin.ini, &name, &job, job.run()?)?;
    skin.after_fetch(updates, morning())?;
    assert_eq!(skin.ini.variable("finished"), Some("done"));
    assert_eq!(
        layer(&skin, "output").text,
        "nested|alpha.txt|nested|list.TXT"
    );
    assert!(skin.measures.scans().is_empty());
    run(&mut skin, "Main", "IndexDown")?;
    assert_eq!(
        layer(&skin, "output").text,
        "alpha.txt|list.TXT|alpha.txt|list.TXT"
    );
    run(&mut skin, "Main", "Update")?;
    assert_eq!(skin.measures.scans().len(), 1);
    Ok(())
}

#[test]
fn dynamic_image_can_be_empty_between_fileview_results() -> Result<()> {
    let (_dir, mut skin) = sample(
        r#"
[Root]
Measure=FileView
Path=data
ShowDotDot=0
[Item]
Measure=FileView
Path=[Root]
Type=Icon
IgnoreCount=1
Index=99
[Picture]
Meter=Image
ImageName=[Item]
DynamicVariables=1
"#,
    )?;
    let has_image = |skin: &Skin| matches!(&layer(skin, "picture").meter.kind, crate::meter::Kind::Image(picture) if picture.image.is_some());
    skin.tick(morning())?;
    assert!(!has_image(&skin));
    skin.execute("[!SetOption Item Index 1][!Update]", "picture", morning())?;
    assert!(has_image(&skin));
    skin.execute("[!SetOption Item Index 99][!Update]", "picture", morning())?;
    assert!(!has_image(&skin));
    Ok(())
}

#[test]
fn fileview_shell_icons_bind_to_meters_without_writing_ico_files() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[Root]
Measure=FileView
Path=data
ShowDotDot=0
Count=2
[Image]
Measure=FileView
Path=[Root]
Type=Icon
IconSize=Small
[File]
Measure=FileView
Path=[Root]
Type=Icon
Index=2
IconSize=Large
[Bound]
Meter=Image
MeasureName=Image
[Dynamic]
Meter=Image
ImageName=[File]
DynamicVariables=1
"#,
    )?;
    skin.tick(morning())?;
    for (measure, name, size) in [("image", "bound", 1), ("file", "dynamic", 2)] {
        let icon = skin.measures.values[measure].text.as_ref().unwrap();
        assert!(
            icon.starts_with("SystemImage:") && icon.ends_with(&format!(",{size}")),
            "{icon}"
        );
        let (w, h) = layer(&skin, name).meter.content_size();
        assert_eq!(w, h);
        assert!(w >= 16.);
    }
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}
#[test]
fn icon_export_requires_permission_and_follows_page_changes() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[Root]
Measure=FileView
Path=data
ShowDotDot=0
[Icon]
Measure=FileView
Path=[Root]
Type=Icon
IconSize=Medium
IconPath=preview.ico
[Art]
Meter=Image
MeasureName=Icon
"#,
    )?;
    let file = dir.path().join("preview.ico");
    skin.tick(morning())?;
    assert!(!file.exists());
    assert!(
        skin.measures.values["icon"]
            .text
            .as_ref()
            .unwrap()
            .starts_with("SystemImage:")
    );
    skin.measures.permissions.allow_write = true;
    skin.tick(morning())?;
    assert_eq!(
        Path::new(skin.measures.values["icon"].text.as_ref().unwrap()),
        file
    );
    let folder = fs::read(&file)?;
    assert_eq!(&folder[..4], &[0, 0, 1, 0]);
    let image = image::open(&file)?;
    assert!(image.width() > 0);
    assert_eq!(image.width(), image.height());
    run(&mut skin, "Root", "PageDown")?;
    assert_ne!(fs::read(&file)?, folder);
    run(&mut skin, "Root", "PageUp")?;
    assert_eq!(fs::read(&file)?, folder);
    assert_eq!(fs::read_dir(dir.path())?.count(), 3);
    Ok(())
}

#[test]
fn icon_export_rejects_paths_that_could_replace_the_skin() -> Result<()> {
    let (dir, mut skin) = sample(
        r#"
[View]
Measure=FileView
Path=data
Type=Icon
IconPath=Sample.ini
[Text]
Meter=String
Text=Hello
"#,
    )?;
    let file = dir.path().join("Sample.ini");
    let before = fs::read(&file)?;
    skin.measures.permissions.allow_write = true;
    let error = skin.tick(morning()).err().unwrap();
    assert!(format!("{error:#}").contains(".ico"));
    assert_eq!(fs::read(&file)?, before);
    Ok(())
}
