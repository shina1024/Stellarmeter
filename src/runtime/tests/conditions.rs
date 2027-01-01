use super::*;
use crate::ini::Ini;

fn fixture(source: &str) -> Result<Skin> {
    let ini = Ini::parse(source.as_bytes())?;
    Skin::from_ini(ini, Path::new("."))
}

#[test]
fn incomplete_trailing_action_does_not_run_nested_commands() -> Result<()> {
    let mut skin = fixture(
        r#"
[Locale]
Measure=String
String=en
IfMatch=^fr$
IfNotMatchAction=[!SetVariable Done 1][!SetVariable Name "[Locale]"[!SetVariable Restart 1]
[Live]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Live
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("done"), Some("1"));
    assert_eq!(skin.ini.variable("name"), None);
    assert_eq!(skin.ini.variable("restart"), None);
    assert_eq!(layer(&skin, "label").text, "1");
    Ok(())
}

#[test]
fn unavailable_condition_skips_both_actions_and_preserves_transitions() -> Result<()> {
    let mut skin = fixture(
        r#"
[Variables]
Hit=initial
[Probe]
Measure=Calc
Formula=1
DynamicVariables=1
IfCondition=(#Restart# = 1)
IfTrueAction=[!SetVariable Hit yes]
IfFalseAction=[!SetVariable Hit no]
IfCondition2=Probe=1
IfTrueAction2=[!SetVariable Ready yes]
[Live]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Live
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("hit"), Some("initial"));
    assert_eq!(skin.ini.variable("ready"), Some("yes"));
    for (value, expected) in [("1", "yes"), ("", "wait"), ("1", "wait"), ("0", "no")] {
        let vars = skin.ini.section_mut("variables");
        vars.insert("restart".into(), value.into());
        vars.insert("hit".into(), "wait".into());
        skin.tick(morning())?;
        assert_eq!(skin.ini.variable("hit"), Some(expected));
    }
    assert_eq!(layer(&skin, "label").text, "5");
    Ok(())
}

#[test]
fn disabled_conditions_can_wait_for_values_supplied_at_runtime() -> Result<()> {
    let mut skin = fixture(
        "[Rainmeter]\n[Variables]\nTarget=\n[Probe]\nMeasure=Calc\nDisabled=(1=1)\nDynamicVariables=1\nFormula=7\nIfCondition=(Probe = #Target#)\nIfTrueAction=[!SetVariable Hit yes]\n[Label]\nMeter=String",
    )?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["probe"].value, 0.);
    skin.execute(
        "[!SetVariable Target 7][!EnableMeasure Probe][!UpdateMeasure Probe]",
        "label",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("hit"), Some("yes"));
    Ok(())
}

#[test]
fn disabling_measures_resets_condition_state_like_rainmeter() -> Result<()> {
    let mut skin = fixture(
        r#"
[Variables]
Cond=no
EqNonZero=no
EqZero=no
AbovePositive=no
AboveZero=no
BelowZero=no
BelowNegative=no
[Cond]
Measure=Calc
Formula=5
IfCondition=1
IfTrueAction=[!SetVariable Cond yes]
[EqNonZero]
Measure=Calc
Formula=1
IfEqualValue=1
IfEqualAction=[!SetVariable EqNonZero yes]
[EqZero]
Measure=Calc
Formula=0
IfEqualValue=0
IfEqualAction=[!SetVariable EqZero yes]
[AbovePositive]
Measure=Calc
Formula=6
IfAboveValue=5
IfAboveAction=[!SetVariable AbovePositive yes]
[AboveZero]
Measure=Calc
Formula=1
IfAboveValue=0
IfAboveAction=[!SetVariable AboveZero yes]
[BelowZero]
Measure=Calc
Formula=-1
IfBelowValue=0
IfBelowAction=[!SetVariable BelowZero yes]
[BelowNegative]
Measure=Calc
Formula=-2
IfBelowValue=-1
IfBelowAction=[!SetVariable BelowNegative yes]
[Label]
Meter=String
"#,
    )?;
    let names = [
        "cond",
        "eqnonzero",
        "eqzero",
        "abovepositive",
        "abovezero",
        "belowzero",
        "belownegative",
    ];
    skin.tick(morning())?;
    for name in names {
        assert_eq!(skin.ini.variable(name), Some("yes"), "{name}");
        skin.ini
            .section_mut("variables")
            .insert(name.into(), "no".into());
    }
    let disable = names
        .iter()
        .map(|name| format!("[!DisableMeasure {name}]"))
        .collect::<String>();
    skin.execute(&disable, "label", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.values["cond"].value, 0.);
    let enable = names
        .iter()
        .map(|name| format!("[!EnableMeasure {name}][!UpdateMeasure {name}]"))
        .collect::<String>();
    skin.execute(&enable, "label", morning())?;
    for (name, expected) in [
        ("cond", "yes"),
        ("eqnonzero", "yes"),
        ("eqzero", "no"),
        ("abovepositive", "no"),
        ("abovezero", "yes"),
        ("belowzero", "yes"),
        ("belownegative", "no"),
    ] {
        assert_eq!(skin.ini.variable(name), Some(expected), "{name}");
    }
    Ok(())
}

#[test]
fn calc_waits_for_dynamic_text_to_become_a_formula_and_recovers() -> Result<()> {
    let mut skin = fixture(
        r#"
[Variables]
Input=
[Field]
Measure=String
String=#Input#
DynamicVariables=1
RegExpSubstitute=1
Substitute="^([^|]*).*$":"\1"
[Reading]
Measure=Calc
Formula=([Field] > 0 ? [Field] : 0)
DynamicVariables=1
[Live]
Measure=Calc
Formula=Counter
[Label]
Meter=String
MeasureName=Reading
MeasureName2=Live
Text=%1 / %2
"#,
    )?;
    for (input, expected) in [
        ("", "0 / 1"),
        ("16|x", "16 / 2"),
        ("", "16 / 3"),
        ("24|x", "24 / 4"),
    ] {
        skin.ini
            .section_mut("variables")
            .insert("input".into(), input.into());
        skin.tick(morning())?;
        assert_eq!(layer(&skin, "label").text, expected);
    }
    Ok(())
}

#[test]
fn calc_recovers_from_empty_or_zero_inputs_without_stalling_other_measures() -> Result<()> {
    let mut skin = fixture(
        "[Rainmeter]\n[Variables]\nInput=\n[Denominator]\nMeasure=Calc\nFormula=#Input#\nDynamicVariables=1\n[Ratio]\nMeasure=Calc\nFormula=12/Denominator\n[Live]\nMeasure=Calc\nFormula=Counter\n[Label]\nMeter=String\nMeasureName=Ratio\nMeasureName2=Live\nText=%1 / %2",
    )?;
    for (input, expected) in [
        ("", "0 / 1"),
        ("3", "4 / 2"),
        ("0", "4 / 3"),
        ("2", "6 / 4"),
    ] {
        skin.ini
            .section_mut("variables")
            .insert("input".into(), input.into());
        skin.tick(morning())?;
        assert_eq!(layer(&skin, "label").text, expected);
    }
    Ok(())
}

#[test]
fn punctuation_in_measure_names_works_in_formulas_and_conditions() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
[@CurrentTemperature]
Measure=Calc
Formula=12
[@Hourly.Temp1]
Measure=Calc
Formula=7
[Low]
Measure=Calc
Formula=Min(@currenttemperature,@Hourly.Temp1)
IfCondition=(@CurrentTemperature-@Hourly.Temp1 > 4)
IfTrueAction=[!SetVariable Forecast cold]
[Result]
Meter=String
MeasureName=Low
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "7");
    assert_eq!(skin.ini.variable("forecast"), Some("cold"));
    Ok(())
}

#[test]
fn formula_flags_apply_to_measure_values_and_repeated_conditions() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
[VariableValue]
Measure=Calc
Formula=3
MaxValue=10
InvertMeasure=(1+1)
IfCondition=VariableValue > 0
IfConditionMode=-1
IfTrueAction=[!SetVariable Trigger fired]
[Word]
Measure=String
String=abc123
RegExpSubstitute=(1)
Substitute="([a-z]+)([0-9]+)":"\2-\1"
[Result]
Meter=String
MeasureName=VariableValue
MeasureName2=Word
Text=%1 %2
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "7 123-abc");
    skin.execute("[!SetVariable Trigger reset]", "result", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.ini.variable("trigger"), Some("fired"));
    Ok(())
}

#[test]
fn conditional_effects_precede_later_measures_and_meters() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
Update=-1
[Variables]
State=0
[First]
Measure=Calc
Formula=First + 1
IfCondition=First > 1
IfTrueAction=[!SetVariable State 7]
IfFalseAction=[!SetVariable State 4]
[Second]
Measure=Calc
Formula=#State# * 10
DynamicVariables=1
[Result]
Meter=String
W=60
H=20
MeasureName=Second
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "40");
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "70");
    skin.execute("!SetVariable State 2", "first", morning())?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "20");
    skin.execute(
        "[!SetOption First IfConditionMode 1][!Update]",
        "first",
        morning(),
    )?;
    assert_eq!(layer(&skin, "result").text, "70");
    Ok(())
}

#[test]
fn on_change_ignores_first_read_and_numbered_conditions_keep_separate_state() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
[Probe]
Measure=Calc
Formula=Probe+1
IfCondition=Probe=1
IfTrueAction=[!SetVariable A [Probe]]
IfCondition2=Probe>=2
IfTrueAction2=[!SetVariable B [Probe]]
IfAboveValue=2
IfAboveAction=[!SetVariable Above [Probe]]
IfEqualValue=2
IfEqualAction=[!SetVariable Equal [Probe]]
IfBelowValue=3
IfBelowAction=[!SetVariable Below [Probe]]
OnChangeAction=[!SetVariable Changed [Probe]]
[Text]
Meter=String
Text=Value
W=60
H=20
"#,
    )?;
    skin.tick(morning())?;
    assert!(!skin.ini.section("variables")?.contains_key("changed"));
    for _ in 0..3 {
        skin.tick(morning())?;
    }
    let opts = skin.ini.section("variables")?;
    for (name, expected) in [
        ("a", "1"),
        ("b", "2"),
        ("above", "3"),
        ("equal", "2"),
        ("below", "1"),
        ("changed", "4"),
    ] {
        assert_eq!(opts[name], expected, "{name}");
    }
    Ok(())
}

#[test]
fn if_match_uses_only_string_values_and_conditions_resolve_dollar_variables() -> Result<()> {
    let mut ini = Ini::parse(
        r#"
[Rainmeter]
[Variables]
CalcMatched=no
CalcNotMatched=no
CalcEmpty=no
StringMatched=no
Builtin=no
[Calc]
Measure=Calc
Formula=5
IfMatch=^5$
IfMatchAction=[!SetVariable CalcMatched yes]
IfNotMatchAction=[!SetVariable CalcNotMatched yes]
[CalcEmpty]
Measure=Calc
Formula=5
IfMatch=^$
IfMatchAction=[!SetVariable CalcEmpty yes]
[Text]
Measure=String
String=5
IfMatch=^5$
IfMatchAction=[!SetVariable StringMatched yes]
[Condition]
Measure=Calc
Formula=1
IfCondition=$SkinDpiFactor = 1
IfTrueAction=[!SetVariable Builtin yes]
[Label]
Meter=String
"#
        .as_bytes(),
    )?;
    ini.window_position(Default::default());
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let vars = skin.ini.section("variables")?;
    assert_eq!(vars["calcmatched"], "no");
    assert_eq!(vars["calcnotmatched"], "yes");
    assert_eq!(vars["calcempty"], "yes");
    assert_eq!(vars["stringmatched"], "yes");
    assert_eq!(vars["builtin"], "yes");
    Ok(())
}

#[test]
fn invalid_conditions_and_missing_action_pairs_are_ignored_like_rainmeter() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
[Variables]
InvalidCond=no
InvalidMatch=no
First=no
Second=no
Third=no
BadAbove=no
EmptyBelow=no
BadFormulaAbove=no
EqualBad=no
[BadCondition]
Measure=Calc
Formula=1
IfCondition=1+
IfTrueAction=[!SetVariable InvalidCond yes]
[BadMatch]
Measure=String
String=abc
IfMatch=(
IfMatchAction=[!SetVariable InvalidMatch yes]
[MissingActions]
Measure=Calc
Formula=1
IfCondition=1
IfTrueAction=[!SetVariable First yes]
IfCondition2=1
IfCondition3=1
IfTrueAction3=[!SetVariable Third yes]
[MissingBaseActions]
Measure=Calc
Formula=1
IfCondition=1
IfCondition2=1
IfTrueAction2=[!SetVariable Second yes]
[BadAbove]
Measure=Calc
Formula=5
IfAboveValue=abc
IfAboveAction=[!SetVariable BadAbove yes]
[EmptyBelow]
Measure=Calc
Formula=-1
IfBelowValue=
IfBelowAction=[!SetVariable EmptyBelow yes]
[BadFormulaAbove]
Measure=Calc
Formula=5
IfAboveValue=(1+
IfAboveAction=[!SetVariable BadFormulaAbove yes]
[EqualBad]
Measure=Calc
Formula=0
IfEqualValue=abc
IfEqualAction=[!SetVariable EqualBad yes]
[IgnoredEmptyAction]
Measure=Calc
Formula=5
IfAboveValue=abc
IfAboveAction=
[Label]
Meter=String
"#,
    )?;
    skin.tick(morning())?;
    let vars = skin.ini.section("variables")?;
    assert_eq!(vars["invalidcond"], "no");
    assert_eq!(vars["invalidmatch"], "no");
    assert_eq!(vars["first"], "yes");
    assert_eq!(vars["second"], "no");
    assert_eq!(vars["third"], "no");
    assert_eq!(vars["badabove"], "yes");
    assert_eq!(vars["emptybelow"], "yes");
    assert_eq!(vars["badformulaabove"], "yes");
    assert_eq!(vars["equalbad"], "yes");
    Ok(())
}

#[test]
fn matching_text_and_skin_callbacks_respect_order_and_refresh_once() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
OnRefreshAction=[!SetVariable Last Refresh]
OnUpdateAction=[!SetVariable Last Update]
[Clock]
Measure=Time
Format=%H:%M
IfMatch=^06:
IfMatchAction=[!SetVariable Morning Yes]
IfNotMatchAction=[!SetVariable Morning No]
OnUpdateAction=[!SetVariable Stage measure]
[Text]
Meter=String
MeasureName=Clock
W=100
H=20
OnUpdateAction=[!SetVariable Stage meter]
"#,
    )?;
    skin.tick(morning())?;
    let vars = skin.ini.section("variables")?;
    assert_eq!(vars["morning"], "Yes");
    assert_eq!(vars["last"], "Refresh");
    assert_eq!(vars["stage"], "meter");
    let mut later = morning();
    later.now += chrono::Duration::hours(6);
    skin.tick(later)?;
    let vars = skin.ini.section("variables")?;
    assert_eq!(vars["morning"], "No");
    assert_eq!(vars["last"], "Update");
    Ok(())
}

#[test]
fn recursive_callback_is_bounded_and_does_not_poison_next_command() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
[V]
Measure=Calc
Formula=1
IfCondition=V=1
IfConditionMode=1
IfTrueAction=[!UpdateMeasure V]
[T]
Meter=String
W=100
H=20
"#,
    )?;
    assert!(skin.tick(morning()).is_err());
    skin.execute(r#"[!SetOption V IfTrueAction ""][!Update]"#, "v", morning())?;
    Ok(())
}
#[test]
fn asynchronous_change_and_finish_actions_run_without_advancing_time() -> Result<()> {
    let mut skin = fixture(
        r#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/
OnChangeAction=[!SetOption Result Text "Received [Feed]"]
FinishAction=[!UpdateMeter Result][!Redraw]
[Result]
Meter=String
Text=Pending
W=100
H=20
"#,
    )?;
    skin.tick(morning())?;
    assert_eq!(layer(&skin, "result").text, "Pending");
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    let response = crate::measure::Response::Captures(vec!["42".into()]);
    let received = skin
        .measures
        .receive(&skin.ini, "feed", &job, Some(&response))?;
    skin.after_fetch(received, morning())?;
    assert_eq!(layer(&skin, "result").text, "Received 42");
    assert_eq!(skin.measures.counter, 1);
    Ok(())
}
