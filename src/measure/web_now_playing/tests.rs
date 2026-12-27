use super::*;
use std::path::Path;
use std::{
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};
use tungstenite::{Message, client::IntoClientRequest};

#[track_caller]
fn wait_for(condition: impl Fn() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "WebNowPlaying update timed out"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn browser_listener_recovers_when_previous_skin_releases_port() -> Result<()> {
    let previous = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = previous.local_addr()?;
    let hub = Arc::new(Hub::default());
    hub.bind(addr)?;
    std::thread::sleep(Duration::from_millis(100));
    drop(previous);
    let start = Instant::now();
    let stream = loop {
        match TcpStream::connect_timeout(&addr, Duration::from_millis(100)) {
            Ok(stream) => break stream,
            Err(error) if start.elapsed() >= Duration::from_secs(3) => return Err(error.into()),
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let (mut ws, _) = tungstenite::client(format!("ws://{addr}/"), stream)?;
    assert!(ws.read()?.to_text()?.ends_with("WNPLIB_REVISION 3"));
    Ok(())
}

#[test]
fn browser_session_delivers_metadata_art_commands_and_disconnects() -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let hub = Arc::new(Hub::default());
    hub.listen(listener)?;
    let mut request = format!("ws://{addr}/").into_client_request()?;
    request
        .headers_mut()
        .insert("Origin", "chrome-extension://example".parse()?);
    let stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let (mut ws, _) = tungstenite::client(request, stream)?;
    assert!(ws.read()?.to_text()?.ends_with("WNPLIB_REVISION 3"));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(8, 6).write_to(&mut bytes, image::ImageFormat::Png)?;
    let mut packet = 42u32.to_le_bytes().to_vec();
    packet.extend(bytes.into_inner());
    ws.send(Message::Binary(packet.into()))?;
    ws.send(Message::text(r"0 42 42|Browser|A\|B|Artist|Album|https://example.test/cover|0|72.89|240.31|50|0|1|0|0|7|1|1|1|1|1|1|1|1|"))?;
    wait_for(|| hub.lock().players.len() == 1);
    let measure = |kind: &str| {
        let m = Measure::parse(&Options::from([("playertype".into(), kind.into())])).unwrap();
        *m.access.0.lock().unwrap() = Some(hub.clone());
        m
    };
    let read = |kind: &str| {
        let mut text = None;
        let (value, max) = measure(kind).read(true, &Ini::default(), false, &mut text);
        (value, max, text)
    };
    assert_eq!(read("Status").0, 1.);
    assert_eq!(read("Title").2.as_deref(), Some("A|B"));
    assert_eq!(read("Progress"), (30., 100., None));
    assert_eq!(read("Position").2.as_deref(), Some("01:12"));
    assert_eq!(read("State").0, 1.);
    let cover = read("Cover").2.unwrap();
    assert_eq!(image::image_dimensions(&cover)?, (8, 6));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(12, 9).write_to(&mut bytes, image::ImageFormat::Png)?;
    let mut packet = 42u32.to_le_bytes().to_vec();
    packet.extend(bytes.into_inner());
    ws.send(Message::Binary(packet.into()))?;
    ws.send(Message::text("1 42 ||New title|"))?;
    wait_for(|| read("Title").2.as_deref() == Some("New title"));
    assert_eq!(read("Cover").2.as_deref(), Some(cover.as_str()));
    ws.send(Message::text("1 42 |||||https://example.test/new|"))?;
    wait_for(|| read("CoverSrc").2.as_deref() == Some("https://example.test/new"));
    assert!(!std::path::Path::new(&cover).exists());
    let cover = read("Cover").2.unwrap();
    assert_eq!(image::image_dimensions(&cover)?, (12, 9));
    ws.send(Message::text("0 19 19|Second|Paused||||1|"))?;
    wait_for(|| read("PlayerCount").0 == 2.);
    let access = measure("Status").access;
    assert_eq!(
        access.custom_function("GetPlayerIds", &[]).as_deref(),
        Some("0 Browser\n1 Second\n")
    );
    for (func, id, expected) in [
        ("GetNextPlayerId", "active", "1"),
        ("GetNextPlayerId", "1", "0"),
        ("GetNextPlayerId", "'1'", "0"),
        ("GetPreviousPlayerId", "0", "1"),
        ("GetPreviousPlayerId", "1", "0"),
    ] {
        assert_eq!(
            access.custom_function(func, &[id.into()]).as_deref(),
            Some(expected)
        );
    }
    assert_eq!(read("Player").2.as_deref(), Some("Browser"));
    let mut specific = measure("Title");
    specific.id = Some(1);
    let mut title = None;
    specific.read(true, &Ini::default(), false, &mut title);
    assert_eq!(title.as_deref(), Some("Paused"));
    specific.command("Play", true)?;
    for (action, expected) in [
        ("PlayPause", "0 1"),
        ("Next", "2 0"),
        ("SetPosition +20", "3 120"),
        ("SetVolume -5", "4 45"),
        ("SetVolume -5", "4 40"),
        ("ToggleThumbsUp", "5 5"),
        ("ToggleThumbsUp", "5 0"),
        ("ToggleThumbsDown", "5 1"),
        ("ToggleThumbsDown", "5 0"),
        ("Repeat", "6 2"),
        ("Repeat", "6 4"),
        ("Shuffle", "7 1"),
    ] {
        measure("State").command(action, true)?;
        let frame = ws.read()?;
        let response = frame.to_text()?;
        assert!(
            response.starts_with("42 ") && response.ends_with(expected),
            "{response}"
        );
    }
    ws.send(Message::text("1 42 ||\u{1}||||1|120|"))?;
    wait_for(|| read("Title").2.as_deref() == Some(""));
    assert_eq!(read("Position").0, 120.);
    assert_eq!(read("Title").2.as_deref(), Some(""));
    assert_eq!(read("Artist").2.as_deref(), Some("Artist"));
    assert_eq!(read("State").0, 2.);
    ws.send(Message::text("2 42"))?;
    wait_for(|| read("PlayerCount").0 == 1.);
    assert_eq!(
        access
            .custom_function("GetNextPlayerId", &["1".into()])
            .as_deref(),
        Some("active")
    );
    assert!(!std::path::Path::new(&cover).exists());
    assert_eq!(read("Title").2.as_deref(), Some("Paused"));
    ws.close(None)?;
    wait_for(|| read("Status").0 == 0.);
    Ok(())
}

#[test]
fn cover_paths_respect_permissions_and_follow_dynamic_reloads() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join(r"Skins\Player");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Main.ini");
    std::fs::write(&path, "[Rainmeter]\nUpdate=100")?;
    let ini = Ini::load(&path, None)?;
    let mut opts = Options::from([
        ("playertype".into(), "Cover".into()),
        ("coverpath".into(), "album.png".into()),
        ("defaultpath".into(), "waiting.png".into()),
    ]);
    let mut m = Measure::parse(&opts).unwrap();
    assert_eq!(
        Path::new(&m.artwork.name(&ini, true, None)),
        dir.join("waiting.png")
    );
    let source = temp.path().join("source.png");
    image::RgbaImage::new(16, 12).save(&source)?;
    let destination = dir.join("album.png");
    assert_eq!(
        Path::new(&m.artwork.name(&ini, false, Some(&source))),
        source
    );
    assert!(!destination.exists());
    assert_eq!(
        Path::new(&m.artwork.name(&ini, true, Some(&source))),
        destination
    );
    assert_eq!(image::image_dimensions(&destination)?, (16, 12));
    let mut next = Measure::parse(&opts).unwrap();
    next.inherit(&mut m);
    std::fs::remove_file(&destination)?;
    next.artwork.name(&ini, true, Some(&source));
    assert_eq!(image::image_dimensions(&destination)?, (16, 12));
    for invalid in ["outside.png", "settings.ini"] {
        let target = if invalid.ends_with(".png") {
            temp.path()
        } else {
            &dir
        }
        .join(invalid);
        opts.insert("coverpath".into(), target.display().to_string());
        let mut denied = Measure::parse(&opts).unwrap();
        denied.inherit(&mut next);
        assert_eq!(
            Path::new(&denied.artwork.name(&ini, true, Some(&source))),
            source
        );
        assert!(!target.exists());
    }
    Ok(())
}

#[test]
fn ordinary_web_origins_are_rejected_and_offline_mode_stays_disconnected() -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let addr = listener.local_addr()?;
    let hub = Arc::new(Hub::default());
    hub.listen(listener)?;
    let mut request = format!("ws://{addr}/").into_client_request()?;
    request
        .headers_mut()
        .insert("Origin", "https://example.test".parse()?);
    let stream = TcpStream::connect(addr)?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    assert!(
        matches!(tungstenite::client(request, stream), Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(response))) if response.status() == 403)
    );
    let mut m = Measure::parse(&Options::default()).unwrap();
    assert_eq!(m.read(false, &Ini::default(), false, &mut None), (0., 1.));
    m.command("PlayPause", false)?;
    assert!(m.access.0.lock().unwrap().is_none());
    Ok(())
}
