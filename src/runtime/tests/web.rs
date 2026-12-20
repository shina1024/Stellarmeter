use super::*;
use crate::{
    ini::Ini,
    measure::{Request, Response},
};
use std::sync::Arc;

fn feed() -> Result<(Skin, Arc<Request>)> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/a
JSONPointer=/group
ErrorString=bad json
UpdateRate=60
FinishAction=[!SetVariable State done]
OnConnectErrorAction=[!SetVariable State offline]
OnRegExpErrorAction=[!SetVariable State invalid]
[Child]
Measure=WebParser
URL=[Feed]
JSONPointer=/next
[Title]
Measure=WebParser
URL=[Child]
JSONPointer=/name
[Display]
Meter=String
MeasureName=Title
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    let (_, job) = skin.measures.requests(true).pop().unwrap();
    Ok((skin, job))
}

fn receive(skin: &mut Skin, job: &Arc<Request>, reply: Option<&Response>) -> Result<()> {
    let changes = skin.measures.receive("feed", job, reply)?;
    skin.after_fetch(changes, morning())?;
    Ok(())
}

fn data() -> Response {
    Response::Json(serde_json::json!({"group": {"next": {"name": "Sunset"}}}))
}

#[test]
fn refetch_invalidates_the_running_job_and_waits_for_a_measure_update() -> Result<()> {
    let (mut skin, mut previous) = feed()?;
    for command in ["!WebParser:Refetch Feed", "!CommandMeasure Feed Update"] {
        skin.execute(command, "display", morning())?;
        assert!(skin.measures.request_owner("feed", &previous).is_none());
        assert!(skin.measures.requests(true).is_empty());
        skin.execute("!UpdateMeasure Feed", "display", morning())?;
        let (_, job) = skin.measures.requests(true).pop().unwrap();
        assert!(!Arc::ptr_eq(&previous, &job));
        assert!(
            skin.measures
                .receive("feed", &previous, Some(&data()))?
                .is_empty()
        );
        previous = job;
    }
    receive(&mut skin, &previous, Some(&data()))?;
    assert_eq!(layer(&skin, "display").text, "Sunset");
    Ok(())
}

#[test]
fn clearing_results_stops_at_the_immediate_children_and_preserves_the_rate() -> Result<()> {
    let (mut skin, job) = feed()?;
    for command in ["!WebParser:ClearResults Feed", "!CommandMeasure Feed Reset"] {
        receive(&mut skin, &job, Some(&data()))?;
        skin.execute(command, "display", morning())?;
        for name in ["feed", "child"] {
            assert_eq!(skin.measures.values[name].text.as_deref(), Some(""));
        }
        assert_eq!(
            skin.measures.values["title"].text.as_deref(),
            Some("Sunset")
        );
        skin.tick(morning())?;
        assert!(skin.measures.requests(true).is_empty());
    }
    Ok(())
}

#[test]
fn errors_select_only_their_own_actions_and_disconnection_keeps_last_success() -> Result<()> {
    let (mut skin, job) = feed()?;
    receive(&mut skin, &job, Some(&data()))?;
    assert_eq!(skin.ini.variable("state"), Some("done"));
    receive(&mut skin, &job, None)?;
    assert_eq!(skin.ini.variable("state"), Some("offline"));
    assert_eq!(
        skin.measures.values["title"].text.as_deref(),
        Some("Sunset")
    );
    let invalid = Response::ParseError(anyhow::anyhow!("malformed document"));
    receive(&mut skin, &job, Some(&invalid))?;
    assert_eq!(skin.ini.variable("state"), Some("invalid"));
    assert_eq!(
        skin.measures.values["feed"].text.as_deref(),
        Some("bad json")
    );
    Ok(())
}

#[test]
fn changing_the_url_preserves_the_last_value_and_rate_until_refetched() -> Result<()> {
    let (mut skin, job) = feed()?;
    receive(&mut skin, &job, Some(&data()))?;
    skin.execute(
        "[!SetOption Feed URL https://example.invalid/b][!UpdateMeasure Feed]",
        "display",
        morning(),
    )?;
    assert!(
        !skin.measures.values["feed"]
            .text
            .as_deref()
            .unwrap()
            .is_empty()
    );
    assert!(skin.measures.requests(true).is_empty());
    assert!(skin.measures.request_owner("feed", &job).is_none());
    skin.execute(
        "[!WebParser:Refetch Feed][!UpdateMeasure Feed]",
        "display",
        morning(),
    )?;
    assert_eq!(skin.measures.requests(true).len(), 1);
    Ok(())
}
