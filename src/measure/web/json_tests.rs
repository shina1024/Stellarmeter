use super::*;
use crate::{
    ini::Ini,
    measure::{Clock, Measures},
};
use chrono::{Local, Locale};
use std::fs;

fn setup(path: &std::path::Path) -> Result<(Measures, Arc<Request>)> {
    let url = Url::from_file_path(path).map_err(|()| anyhow::anyhow!("file URL"))?;
    let ini = Ini::parse(
        format!(
            r#"
[First]
Measure=WebParser
URL=[Item]
JSONPointer=/name
ErrorString=bad
[Root]
Measure=WebParser
URL={url}
JSONPointer=1
FinishAction=[!Redraw]
ErrorString=error
[Relay]
Measure=WebParser
URL=[ROOT]
JSONPointer=1
[Item]
Measure=WebParser
URL=[Relay]
JSONPointer=/items/0
ErrorString=missing
[Pressure]
Measure=WebParser
URL=[Item]
JSONPointer=/a~1b~0
StringIndex=999
[Case]
Measure=WebParser
URL=[Item]
JSONPointer=/Name
ErrorString=wrong case
[Disabled]
Measure=WebParser
URL=[Item]
JSONPointer=/name
Disabled=1
"#
        )
        .as_bytes(),
    )?;
    let mut measures = Measures::parse(&ini)?;
    measures.update(
        &ini,
        Clock {
            now: Local::now(),
            locale: Locale::en_US,
        },
        None,
    )?;
    measures.permissions.allow_web = false;
    let mut requests = measures.requests();
    assert_eq!(requests.len(), 1);
    let request = requests.pop().unwrap().1;
    Ok((measures, request))
}

#[test]
fn one_local_fetch_resolves_descendants_even_if_declared_before_the_parent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("data.json");
    fs::write(
        &path,
        "\u{feff}{\"items\":[{\"name\":\"東京\",\"a/b~\":99.5}]}",
    )?;
    let (mut measures, job) = setup(&path)?;
    let response = job.fetch()?;
    let updated = measures.receive(&Ini::default(), "root", &job, Some(&response))?;
    assert_eq!(updated.len(), 6);
    assert_eq!(updated[0].actions, ["[!Redraw]"]);
    for (name, text) in [
        ("root", ""),
        ("relay", ""),
        ("item", r#"{"name":"東京","a/b~":99.5}"#),
        ("first", "東京"),
        ("pressure", "99.5"),
        ("case", "wrong case"),
    ] {
        assert_eq!(measures.values[name].text.as_deref(), Some(text));
    }
    assert_eq!(measures.values["pressure"].value, 99.5);
    assert!(measures.values["disabled"].text.is_none());
    Ok(())
}

#[test]
fn stale_response_and_unresolved_parents_do_not_overwrite_child_values() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("data.json");
    let (_, stale) = setup(&path)?;
    let (mut measures, job) = setup(&path)?;
    let full = job.parse(r#"{"items":[{"name":"North"}]}"#)?;
    assert!(
        measures
            .receive(&Ini::default(), "root", &stale, Some(&full))?
            .is_empty()
    );
    measures.receive(&Ini::default(), "root", &job, Some(&full))?;
    let empty = job.parse(r#"{"items":[]}"#)?;
    let updated = measures.receive(&Ini::default(), "root", &job, Some(&empty))?;
    assert_eq!(updated.len(), 3);
    assert_eq!(measures.values["item"].text.as_deref(), Some("missing"));
    assert_eq!(measures.values["first"].text.as_deref(), Some("North"));
    assert!(
        measures
            .receive(&Ini::default(), "root", &job, None)?
            .is_empty()
    );
    assert_eq!(measures.values["item"].text.as_deref(), Some("missing"));
    fs::write(&path, "{not-json")?;
    let failed = measures.receive(&Ini::default(), "root", &job, Some(&job.fetch()?))?;
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].actions, ["[!Redraw]"]);
    assert_eq!(measures.values["root"].text.as_deref(), Some("error"));
    Ok(())
}

#[test]
fn regexp_takes_precedence_over_json_and_scalars_render_as_text() -> Result<()> {
    let mut options = Options::from([
        ("url".into(), "https://example.invalid/".into()),
        ("jsonpointer".into(), "/nested".into()),
        ("regexp".into(), "(abc)".into()),
    ]);
    let mut web = Web::parse(&options)?;
    web.tick();
    let job = web.take_request(true).unwrap();
    assert!(matches!(job.parse("abc")?, Response::Captures(_)));
    options.remove("regexp");
    let mut web = Web::parse(&options)?;
    for (raw, expected) in [
        (r#"{"nested":false}"#, "false"),
        (r#"{"nested":null}"#, "null"),
    ] {
        let json = serde_json::from_str(raw)?;
        assert!(web.apply_json(Some(&json)).is_some());
        assert_eq!(web.value, expected);
    }
    Ok(())
}
