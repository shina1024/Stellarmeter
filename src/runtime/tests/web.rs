use super::*;
use crate::{
    ini::Ini,
    measure::{Request, Response},
};
use std::sync::Arc;

fn download_response(job: &Request, root: &std::path::Path, allow_web: bool) -> Result<Response> {
    let permissions = stellarmeter_policy::Permissions {
        allow_write: true,
        allow_web,
        ..Default::default()
    };
    Ok(job.prepare(permissions, root)?.publish())
}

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
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    Ok((skin, job))
}

fn receive(skin: &mut Skin, job: &Arc<Request>, reply: Option<&Response>) -> Result<()> {
    let changes = skin.measures.receive(&skin.ini, "feed", job, reply)?;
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
        skin.measures.permissions.allow_web = true;
        assert!(skin.measures.requests().is_empty());
        skin.execute("!UpdateMeasure Feed", "display", morning())?;
        let (_, job) = skin.measures.requests().pop().unwrap();
        assert!(!Arc::ptr_eq(&previous, &job));
        assert!(
            skin.measures
                .receive(&skin.ini, "feed", &previous, Some(&data()))?
                .is_empty()
        );
        previous = job;
    }
    receive(&mut skin, &previous, Some(&data()))?;
    assert_eq!(layer(&skin, "display").text, "Sunset");
    skin.execute(
        r#"[!CommandMeasure Feed "Nope"][!SetVariable After yes]"#,
        "display",
        morning(),
    )?;
    assert_eq!(skin.ini.variable("after"), Some("yes"));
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
        skin.measures.permissions.allow_web = true;
        assert!(skin.measures.requests().is_empty());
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
fn missing_substrings_clear_results_without_regexp_error_actions() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/a
RegExp=(one)(two)
StringIndex=2
LogSubstringErrors=0
FinishAction=[!SetVariable State finished]
OnRegExpErrorAction=[!SetVariable State invalid]
[Child]
Measure=WebParser
URL=[Feed]
StringIndex=2
FinishAction=[!SetVariable ChildState finished]
OnRegExpErrorAction=[!SetVariable ChildState invalid]
[Nested]
Measure=WebParser
URL=[Feed]
StringIndex=1
RegExp=temp:(\d+)
StringIndex2=1
ErrorString=nested error
OnRegExpErrorAction=[!SetVariable NestedState invalid]
[Display]
Meter=String
MeasureName=Feed
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec!["whole".into(), "one".into()])),
    )?;
    assert_eq!(skin.ini.variable("state"), Some("finished"));
    assert_eq!(skin.measures.values["feed"].text.as_deref(), Some(""));
    assert_eq!(skin.measures.values["child"].text.as_deref(), Some(""));
    assert_eq!(
        skin.measures.values["nested"].text.as_deref(),
        Some("nested error")
    );
    assert_eq!(skin.ini.variable("childstate"), None);
    assert_eq!(skin.ini.variable("nestedstate"), Some("invalid"));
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
    skin.measures.permissions.allow_web = true;
    assert!(skin.measures.requests().is_empty());
    assert!(skin.measures.request_owner("feed", &job).is_none());
    skin.execute(
        "[!WebParser:Refetch Feed][!UpdateMeasure Feed]",
        "display",
        morning(),
    )?;
    assert_eq!(skin.measures.requests().len(), 1);
    Ok(())
}

#[test]
fn disabled_download_waits_for_a_url_then_fetches_only_on_request() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("Skin.ini");
    let source = dir.path().join("source.txt");
    std::fs::write(&source, "local content")?;
    let url = url::Url::from_file_path(&source).map_err(|()| anyhow::anyhow!("file URL"))?;
    std::fs::write(
        &path,
        "[Rainmeter]\n[Download]\nMeasure=WebParser\nURL=\nDisabled=1\nDynamicVariables=1\nDownload=1\nDownloadFile=local.txt\nUpdateRate=-1\n[Display]\nMeter=String\nMeasureName=Download",
    )?;
    let mut skin = Skin::load(&path)?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    assert!(skin.measures.requests().is_empty());
    skin.execute(
        "[!EnableMeasure Download][!UpdateMeasure Download]",
        "display",
        morning(),
    )?;
    assert!(skin.measures.requests().is_empty());
    skin.execute(
        &format!("[!SetOption Download URL \"{url}\"][!UpdateMeasure Download]"),
        "display",
        morning(),
    )?;
    skin.measures.permissions.allow_web = false;
    let (name, job) = skin.measures.requests().pop().unwrap();
    let response = download_response(&job, dir.path(), false)?;
    let changes = skin
        .measures
        .receive(&skin.ini, &name, &job, Some(&response))?;
    skin.after_fetch(changes, morning())?;
    assert_eq!(
        std::fs::read_to_string(dir.path().join("DownloadFile/local.txt"))?,
        "local content"
    );
    for _ in 0..3 {
        skin.tick(morning())?;
        assert!(skin.measures.requests().is_empty());
    }
    skin.execute("[!CommandMeasure Download Update]", "display", morning())?;
    skin.tick(morning())?;
    assert_eq!(skin.measures.requests().len(), 1);
    Ok(())
}

#[test]
fn formula_downloads_use_the_same_skin_folder_as_literal_downloads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source.bin");
    std::fs::write(&source, b"download body")?;
    let url = url::Url::from_file_path(&source).map_err(|()| anyhow::anyhow!("file URL"))?;
    let path = dir.path().join("Skin.ini");
    for (flag, file) in [("(1+1)", "folder/test.bin"), ("-1", "other.bin")] {
        std::fs::write(
            &path,
            format!(
                "[Rainmeter]\n[D]\nMeasure=WebParser\nURL={url}\nDownload={flag}\nDownloadFile={file}\n[Label]\nMeter=String\nMeasureName=D"
            ),
        )?;
        let mut skin = Skin::load(&path)?;
        skin.tick(morning())?;
        skin.measures.permissions.allow_web = false;
        let (_, job) = skin.measures.requests().pop().unwrap();
        assert!(matches!(
            download_response(&job, dir.path(), false)?,
            Response::Downloaded(_)
        ));
        assert_eq!(
            std::fs::read(dir.path().join("DownloadFile").join(file))?,
            b"download body"
        );
    }
    std::fs::write(
        &path,
        format!(
            "[Rainmeter]\n[D]\nMeasure=WebParser\nURL={url}\nDownload=(1)\nDownloadFile=../escape.bin\n[Label]\nMeter=String\nMeasureName=D"
        ),
    )?;
    assert!(Skin::load(&path).is_err());
    Ok(())
}

#[test]
fn successful_download_sets_path_and_runs_finish_action() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("source.bin");
    let bytes = vec![0, 1, 2, 127, 128, 255];
    std::fs::write(&source, &bytes)?;
    let target = directory.path().join("DownloadFile").join("saved.bin");
    let url = url::Url::from_file_path(&source).map_err(|()| anyhow::anyhow!("file URL"))?;
    let ini = Ini::parse(
        format!(
            r#"
[Rainmeter]
Update=-1
[Download]
Measure=WebParser
URL={url}
Download=1
DownloadFile={}
FinishAction=[!SetVariable State done]
OnDownloadErrorAction=[!SetVariable State failed]
[Display]
Meter=String
MeasureName=Download
Text=%1
"#,
            target.display()
        )
        .as_bytes(),
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = false;
    let (name, job) = skin.measures.requests().pop().unwrap();
    assert_eq!(name, "download");
    let response = download_response(&job, directory.path(), false)?;
    assert!(matches!(response, Response::Downloaded(_)));
    let changes = skin
        .measures
        .receive(&skin.ini, "download", &job, Some(&response))?;
    skin.after_fetch(changes, morning())?;
    assert_eq!(skin.ini.variable("state"), Some("done"));
    assert_eq!(
        layer(&skin, "display").text,
        target.to_string_lossy().as_ref()
    );
    assert_eq!(std::fs::read(&target)?, bytes);
    Ok(())
}

#[test]
fn failed_download_runs_only_on_download_error_action() -> Result<()> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    let address = listener.local_addr()?;
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 1024];
        let _ = std::io::Read::read(&mut stream, &mut buffer);
        std::io::Write::write_all(
            &mut stream,
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .unwrap();
    });
    let directory = tempfile::tempdir()?;
    let target = directory.path().join("DownloadFile").join("missing.png");
    let ini = Ini::parse(
        format!(
            r#"
[Rainmeter]
Update=-1
[Download]
Measure=WebParser
URL=http://{address}/missing.png
Download=1
DownloadFile={}
FinishAction=[!SetVariable State finished]
OnConnectErrorAction=[!SetVariable State connect-failed]
OnDownloadErrorAction=[!SetVariable State download-failed]
[Display]
Meter=String
MeasureName=Download
Text=%1
"#,
            target.display()
        )
        .as_bytes(),
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    let response = download_response(&job, directory.path(), true)?;
    assert!(matches!(response, Response::DownloadError(_)));
    let changes = skin
        .measures
        .receive(&skin.ini, "download", &job, Some(&response))?;
    skin.after_fetch(changes, morning())?;
    server.join().unwrap();
    assert_eq!(skin.ini.variable("state"), Some("download-failed"));
    assert!(!target.exists());
    Ok(())
}

#[test]
fn embedded_url_templates_substitute_parent_captures_and_reset() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Variables]
Host=example.invalid
[Feed]
Measure=WebParser
URL=https://example.invalid/feed
RegExp=(.*)
[Icon]
Measure=WebParser
URL=https://[#Host]/icons/[Feed].png
StringIndex=1
[Display]
Meter=String
MeasureName=Icon
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec!["sun".into(), "sun".into()])),
    )?;
    assert_eq!(
        layer(&skin, "display").text,
        "https://example.invalid/icons/sun.png"
    );
    assert!(skin.measures.requests().is_empty());

    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec!["other".into()])),
    )?;
    assert_eq!(layer(&skin, "display").text, "");

    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec!["sun".into(), "sun".into()])),
    )?;
    skin.execute("!CommandMeasure Feed Reset", "display", morning())?;
    assert_eq!(skin.measures.values["icon"].text.as_deref(), Some(""));
    Ok(())
}

#[test]
fn embedded_url_regexp_children_download_relative_to_their_template() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let source = directory.path().join("file.bin");
    let bytes = vec![1, 2, 3, 4];
    std::fs::write(&source, &bytes)?;
    let base = url::Url::from_directory_path(directory.path())
        .map_err(|()| anyhow::anyhow!("file URL"))?
        .to_string();
    let target = directory.path().join("DownloadFile").join("saved.bin");
    let ini = Ini::parse(
        format!(
            r#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/feed
RegExp=(.*)
StringIndex=1
[Child]
Measure=WebParser
URL={base}[Feed]
RegExp=(.+)
StringIndex2=1
Download=1
DownloadFile={}
FinishAction=[!SetVariable State done]
[Display]
Meter=String
MeasureName=Child
Text=%1
"#,
            target.display()
        )
        .as_bytes(),
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec![
            "file.bin".into(),
            "file.bin".into(),
        ])),
    )?;
    skin.measures.permissions.allow_web = false;
    let (name, download) = skin.measures.requests().pop().unwrap();
    assert_eq!(name, "child");
    let response = download_response(&download, directory.path(), false)?;
    assert!(matches!(response, Response::Downloaded(_)));
    let changes = skin
        .measures
        .receive(&skin.ini, &name, &download, Some(&response))?;
    skin.after_fetch(changes, morning())?;
    assert_eq!(skin.ini.variable("state"), Some("done"));
    assert_eq!(std::fs::read(&target)?, bytes);
    assert_eq!(
        layer(&skin, "display").text,
        target.to_string_lossy().as_ref()
    );
    Ok(())
}

#[test]
fn embedded_url_regexp_children_parse_parent_captures() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/feed
RegExp=(.*)
StringIndex=1
[Child]
Measure=WebParser
URL=https://example.invalid/[Feed]
RegExp=temp:(\d+)
StringIndex2=1
[Display]
Meter=String
MeasureName=Child
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec![
            "temp:42".into(),
            "temp:42".into(),
        ])),
    )?;
    assert_eq!(layer(&skin, "display").text, "42");
    assert!(skin.measures.requests().is_empty());
    Ok(())
}

#[test]
fn json_pointer_children_parse_regexp_parent_captures() -> Result<()> {
    let ini = Ini::parse(
        br#"
[Rainmeter]
Update=-1
[Feed]
Measure=WebParser
URL=https://example.invalid/feed
RegExp=(.*)
StringIndex=1
[Child]
Measure=WebParser
URL=[Feed]
JSONPointer=/next
StringIndex=1
ErrorString=bad json
OnRegExpErrorAction=[!SetVariable ChildInvalid yes]
[Display]
Meter=String
MeasureName=Child
Text=%1
"#,
    )?;
    let mut skin = Skin::from_ini(ini, Path::new("."))?;
    skin.tick(morning())?;
    skin.measures.permissions.allow_web = true;
    let (_, job) = skin.measures.requests().pop().unwrap();
    let valid = r#"{"next":"Sunset"}"#;
    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec![
            valid.into(),
            format!("\u{feff}{valid}"),
        ])),
    )?;
    assert_eq!(layer(&skin, "display").text, "Sunset");
    assert_eq!(skin.ini.variable("childinvalid"), None);

    receive(
        &mut skin,
        &job,
        Some(&Response::Captures(vec![
            r#"{"other":1}"#.into(),
            r#"{"other":1}"#.into(),
        ])),
    )?;
    assert_eq!(layer(&skin, "display").text, "bad json");
    assert_eq!(skin.ini.variable("childinvalid"), Some("yes"));
    Ok(())
}
