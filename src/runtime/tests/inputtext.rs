use super::*;
use crate::ini::Ini;
use anyhow::Context;

fn fixture(commands: &str) -> Result<Skin> {
    let raw = format!(
        "[Rainmeter]\nUpdate=-1\n[Variables]\nInitial=original\n[Entry]\nMeasure=InputText\nDefaultValue=#Initial#\nDynamicVariables=1\nY=12\n{commands}\n[Label]\nMeter=String\nText=Start"
    );
    let mut skin = Skin::from_ini(Ini::parse(raw.as_bytes())?, Path::new("."))?;
    skin.tick(morning())?;
    Ok(skin)
}

#[test]
fn input_prompts_once_per_command_and_preserves_values_across_dynamic_updates() -> Result<()> {
    let mut skin = fixture(
        r#"Command1=[!SetVariable Stage started]
Command2=[!SetVariable First "$UserInput$"][!SetVariable Copy "$UserInput$"] Password=1 Y=23 DefaultValue="two words"
Command3=[!SetVariable Initial changed][!UpdateMeasure Entry][!SetVariable Saved "[Entry]"]
Command4=[!SetVariable Second "$UserInput$"]
Command5=[!SetVariable Stage finished]"#,
    )?;
    let start = skin.execute(
        r#"[!CommandMeasure Entry "ExecuteBatch All"]"#,
        "label",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("stage"), Some("started"));
    let first = start.editor.context("missing first prompt")?;
    assert_eq!(first.options["defaultvalue"], "two words");
    assert_eq!(first.options["password"], "1");
    assert_eq!(first.options["y"], "23");
    let value = r#"雨 "][!SetVariable Injected yes]"#;
    let next = skin.submit_input(*first, value.into(), morning())?;
    for key in ["first", "copy", "saved"] {
        assert_eq!(skin.ini.variable(key), Some(value), "{key}");
    }
    assert_eq!(skin.ini.variable("injected"), None);
    let second = next.editor.context("missing second prompt")?;
    assert!(!second.options.contains_key("password"));
    assert_eq!(second.options["y"], "12");
    assert_eq!(second.options["defaultvalue"], "changed");
    let done = skin.submit_input(*second, "second".into(), morning())?;
    assert!(done.editor.is_none());
    assert_eq!(skin.ini.variable("stage"), Some("finished"));
    assert_eq!(skin.ini.variable("second"), Some("second"));
    Ok(())
}

#[test]
fn command_only_batches_do_not_prompt_and_cannot_recurse_forever() -> Result<()> {
    let mut skin = fixture(
        "Command1=[!SetVariable Done yes]\nCommand2=[!CommandMeasure Entry \"ExecuteBatch 2\"]",
    )?;
    let result = skin.execute(
        "[!CommandMeasure Entry \"ExecuteBatch 1\"]",
        "label",
        morning(),
    )?;
    assert!(result.editor.is_none());
    assert_eq!(skin.ini.variable("done"), Some("yes"));
    let error = skin
        .execute(
            "[!CommandMeasure Entry \"ExecuteBatch 2\"]",
            "label",
            morning(),
        )
        .err()
        .context("loop not stopped")?;
    assert!(error.to_string().contains("command limit"));
    Ok(())
}
