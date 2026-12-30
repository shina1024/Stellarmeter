use std::process::{Command, Output};

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_Stellarmeter"))
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn explicit_plugin_directory_loads_a_skin_without_a_rainmeter_header() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Plugin.ini");
    let dll = "StellarmeterFixtureOld";
    std::fs::copy(
        std::path::Path::new(env!("OUT_DIR")).join("plugin_old.dll"),
        dir.path().join(format!("{dll}.dll")),
    )
    .unwrap();
    std::fs::write(&path, format!(
        "[Old]\nMeasure=Plugin\nPlugin=Plugins\\{dll}.dll\nLabel=old-import\n[Text]\nMeter=String\nMeasureName=Old"
    )).unwrap();
    let check = |with_dir: bool, allowed: bool| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_Stellarmeter"));
        command.env_remove("STELLARMETER_PLUGIN_DIR");
        if with_dir {
            command.env("STELLARMETER_PLUGIN_DIR", dir.path());
        }
        if allowed {
            command.arg("--allow-plugins");
        }
        command.arg("--check").arg(&path).output().unwrap()
    };
    let missing = check(false, false);
    assert!(!missing.status.success());
    assert!(
        String::from_utf8_lossy(&missing.stdout).contains(dll),
        "{missing:?}"
    );
    let blocked = check(true, false);
    assert_eq!(blocked.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&blocked.stdout).contains("--allow-plugins"));
    let found = check(true, true);
    assert!(found.status.success(), "{found:?}");
}

#[test]
fn reports_each_unavailable_plugin_once_in_skin_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Plugin.ini");
    std::fs::write(dir.path().join("BadBinary.dll"), b"not a DLL").unwrap();
    std::fs::write(
        &path,
        "[First]\nMeasure=Plugin\nPlugin=BadBinary\n\
         [Second]\nMeasure=Plugin\nPlugin=StellarmeterAbsent\n\
         [Repeat]\nMeasure=Plugin\nPlugin=Plugins\\stellarmeterabsent.dll\n\
         [Text]\nMeter=String\nText=ok",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_Stellarmeter"))
        .env("STELLARMETER_PLUGIN_DIR", dir.path())
        .arg("--allow-plugins")
        .arg("--check")
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("BadBinary.dll"), "{text}");
    assert!(
        text.contains("[second] unsupported plugin StellarmeterAbsent"),
        "{text}"
    );
    assert!(
        text.find("[first]").unwrap() < text.find("[second]").unwrap(),
        "{text}"
    );
    assert!(!text.contains("[repeat]"), "{text}");
}

#[test]
fn startup_setoption_does_not_replace_the_loaded_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Startup.ini");
    std::fs::write(&path,
        "[Rainmeter]\nOnRefreshAction=[!SetOption Slot Plugin StellarmeterAbsent][!UpdateMeasure Slot]\n\
         [Slot]\nMeasure=Plugin\nPlugin=Process\nProcessName=Stellarmeter.exe\n\
         [Text]\nMeter=String\nText=ok"
    ).unwrap();
    let output = run(&["--check", path.to_str().unwrap()]);
    assert!(output.status.success(), "{output:?}");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("StellarmeterAbsent"));
}

#[test]
fn malformed_static_calc_still_fails_validation_with_the_section_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Calc.ini");
    std::fs::write(
        &path,
        "[Broken]\nMeasure=Calc\nFormula=1 + )\n[Live]\nMeter=String\nText=ok",
    )
    .unwrap();
    let output = run(&["--check", path.to_str().unwrap()]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("[broken]"), "{text}");
}

#[test]
fn checks_examples_in_directory_order() {
    let output = run(&["--check", "examples"]);
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("OK    Clock.ini"));
    assert!(text.find("Agenda.ini").unwrap() < text.find("Focus.ini").unwrap());
    assert!(!text.contains("FAIL"));
}

#[test]
fn skips_resource_and_vault_folders_and_checks_after_a_failure() {
    let output = run(&["--check", "tests/fixtures/scan"]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("FAIL  Broken.ini  [broken]"), "{text}");
    assert!(text.contains("unknown measure missing"), "{text}");
    assert!(text.contains(r"OK    Sub\Clock.INI"), "{text}");
    assert!(text.contains("Initialized 1/2 skins."), "{text}");
}

#[test]
fn accepts_an_explicit_file_and_reports_empty_or_missing_inputs() {
    let output = run(&["--check", "examples/Agenda.ini"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("Initialized 1/1 skins.")
    );
    for input in ["tests/fixtures/scan/Missing.ini", "src/skin"] {
        assert!(!run(&["--check", input]).status.success());
    }
}
