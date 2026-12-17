use std::process::{Command, Output};

fn run(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_Stellarmeter"))
        .args(arguments)
        .output()
        .unwrap()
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
