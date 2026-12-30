use super::*;
use crate::editor::InputAction;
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
fn single_word_prompt_sets_the_variable_without_executing_input_as_bangs() -> Result<()> {
    let mut skin = fixture("InputLimit=(5*20)")?;
    for (input, expected) in [
        (
            r#"雨 "][!SetVariable Bad yes]"#,
            r#"雨 "][!SetVariable Bad yes]"#,
        ),
        ("(2+3)", "5"),
    ] {
        let effects = skin.execute("[!CommandMeasure Entry SearchTerm]", "label", morning())?;
        let prompt = effects.editor.context("expected variable prompt")?;
        assert_eq!(prompt.options["defaultvalue"], "original");
        let done = skin.submit_input(*prompt, input.into(), morning())?;
        assert!(done.editor.is_none());
        assert_eq!(skin.ini.variable("searchterm"), Some(expected));
        assert_eq!(skin.measures.values["entry"].text.as_deref(), Some(input));
        assert_eq!(skin.ini.variable("bad"), None);
    }
    Ok(())
}

#[test]
fn input_prompts_read_options_when_invoked_without_a_measure_update() -> Result<()> {
    let mut skin = fixture(
        "FontSize=16\nCommand1=[!SetVariable New \"$UserInput$\"] FontSize=0 DefaultValue=\"\"",
    )?;
    let effects = skin.execute(r#"[!SetVariable Initial changed][!SetOption Entry Y 23][!CommandMeasure Entry "ExecuteBatch (3-2)"]"#, "label", morning())?;
    let prompt = effects.editor.context("expected updated prompt")?;
    assert_eq!(prompt.options["defaultvalue"], "changed");
    assert_eq!(prompt.options["fontsize"], "16");
    assert_eq!(prompt.options["y"], "23");
    Ok(())
}

#[test]
fn batch_prompts_accept_mixed_case_tokens_and_formula_ranges() -> Result<()> {
    let mut skin = fixture(
        "Command1=[!SetVariable Skip no]\nCommand2=[!SetVariable Name \"日本語 $uSeRiNpUt$\"]\nCommand3=[!SetVariable Done yes]",
    )?;
    let effects = skin.execute(
        r#"[!CommandMeasure Entry "ExecuteBatch (1+1)-3"]"#,
        "label",
        morning(),
    )?;
    let prompt = effects.editor.context("expected mixed case prompt")?;
    skin.submit_input(*prompt, "テスト".into(), morning())?;
    assert_eq!(skin.ini.variable("name"), Some("日本語 テスト"));
    assert_eq!(skin.ini.variable("skip"), None);
    assert_eq!(skin.ini.variable("done"), Some("yes"));
    Ok(())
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

#[test]
fn bare_execute_batch_prompts_as_a_variable() -> Result<()> {
    let mut skin = fixture("Command1=[!SetVariable Done yes]")?;
    let effects = skin.execute(
        r#"[!CommandMeasure Entry "ExecuteBatch"]"#,
        "label",
        morning(),
    )?;
    let prompt = effects.editor.context("expected variable prompt")?;
    assert!(matches!(
        &prompt.action,
        InputAction::Variable(key) if key == "executebatch"
    ));
    assert_eq!(skin.ini.variable("done"), None);
    let done = skin.submit_input(*prompt, "value".into(), morning())?;
    assert!(done.editor.is_none());
    assert_eq!(skin.ini.variable("executebatch"), Some("value"));
    assert_eq!(skin.ini.variable("done"), None);
    Ok(())
}

#[test]
fn empty_inputtext_command_prompts_without_setting_a_variable() -> Result<()> {
    let mut skin = fixture("")?;
    let effects = skin.execute(r#"[!CommandMeasure Entry ""]"#, "label", morning())?;
    let prompt = effects.editor.context("expected empty variable prompt")?;
    assert!(matches!(
        &prompt.action,
        InputAction::Variable(key) if key.is_empty()
    ));
    let done = skin.submit_input(*prompt, "ignored".into(), morning())?;
    assert!(done.editor.is_none());
    assert_eq!(
        skin.measures.values["entry"].text.as_deref(),
        Some("ignored")
    );
    assert!(!skin.ini.section("variables")?.contains_key(""));
    Ok(())
}

#[test]
fn invalid_batch_ranges_fall_back_to_all() -> Result<()> {
    for range in ["0-2", "2-0", "nope", "(3-2)", "  2-3"] {
        let mut skin =
            fixture("Command1=[!SetVariable First one]\nCommand2=[!SetVariable Second two]")?;
        let effects = skin.execute(
            &format!(r#"[!CommandMeasure Entry "ExecuteBatch {range}"]"#),
            "label",
            morning(),
        )?;
        assert!(effects.editor.is_none(), "{range}");
        assert_eq!(skin.ini.variable("first"), Some("one"), "{range}");
        assert_eq!(skin.ini.variable("second"), Some("two"), "{range}");
    }
    Ok(())
}

#[test]
fn batch_ignores_extra_arguments_and_stops_at_the_first_missing_command() -> Result<()> {
    let mut skin =
        fixture("Command1=[!SetVariable First one]\nCommand2=[!SetVariable Second two]")?;
    skin.execute(
        r#"[!CommandMeasure Entry "ExecuteBatch 2 ignored"]"#,
        "label",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("first"), None);
    assert_eq!(skin.ini.variable("second"), Some("two"));

    let mut skin =
        fixture("Command1=[!SetVariable First one]\nCommand3=[!SetVariable Third three]")?;
    skin.execute(
        r#"[!CommandMeasure Entry "ExecuteBatch All"]"#,
        "label",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("first"), Some("one"));
    assert_eq!(skin.ini.variable("third"), None);
    Ok(())
}

#[test]
fn decreasing_or_unknown_batches_do_nothing() -> Result<()> {
    let mut skin =
        fixture("Command1=[!SetVariable First one]\nCommand2=[!SetVariable Second two]")?;
    for command in ["ExecuteBatch 3-2", "Unknown 1"] {
        let effects = skin.execute(
            &format!(r#"[!CommandMeasure Entry "{command}"]"#),
            "label",
            morning(),
        )?;
        assert!(effects.editor.is_none(), "{command}");
        assert_eq!(skin.ini.variable("first"), None, "{command}");
        assert_eq!(skin.ini.variable("second"), None, "{command}");
    }
    Ok(())
}
