use super::*;
use std::{net::TcpListener, time::Instant};

fn measure(kind: &str, state: &Arc<Shared>) -> Measure {
    let mut m = Measure::parse(&Options::from([("playerinfo".into(), kind.into())])).unwrap();
    m.service = Some(state.clone());
    m
}

#[test]
fn artwork_downloads_once_and_exports_only_with_permission() -> Result<()> {
    use std::io::{Read, Write};
    use std::path::Path;
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join(r"Skins\Player");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("Main.ini");
    std::fs::write(&path, "[Rainmeter]\nUpdate=100")?;
    let ini = Ini::load(&path, None)?;
    let state = Arc::new(Shared::default());
    let mut m = Measure::parse(&Options::from([
        ("playerinfo".into(), "Cover".into()),
        ("coverpath".into(), "album.png".into()),
        ("defaultpath".into(), "waiting.png".into()),
    ]))
    .unwrap();
    m.service = Some(state.clone());
    let mut text = None;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let url = format!("http://{}/art", listener.local_addr()?);
    state.lock().unwrap().track = json!({"albumArt":url});
    m.read(true, &ini, false, &mut text);
    let waiting = dir.join("waiting.png");
    assert_eq!(text.as_deref().map(Path::new), Some(waiting.as_path()));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 3).write_to(&mut png, image::ImageFormat::Png)?;
    let bytes = png.into_inner();
    listener.set_nonblocking(true)?;
    let start = Instant::now();
    let mut sent = false;
    loop {
        ensure!(start.elapsed() < Duration::from_secs(5), "cover timed out");
        if let Ok((mut stream, _)) = listener.accept() {
            assert!(!sent);
            stream.set_nonblocking(false)?;
            stream.set_read_timeout(Some(Duration::from_secs(2)))?;
            let mut request = [0; 2048];
            assert!(stream.read(&mut request)? > 0);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )?;
            stream.write_all(&bytes)?;
            sent = true;
        }
        m.read(true, &ini, false, &mut text);
        if text.as_deref().map(Path::new) != Some(waiting.as_path()) {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(sent);
    assert_eq!(std::fs::read(text.as_ref().unwrap())?, bytes);
    let destination = dir.join("album.png");
    assert!(!destination.exists());
    m.read(true, &ini, true, &mut text);
    assert_eq!(text.as_deref().map(Path::new), Some(destination.as_path()));
    assert_eq!(std::fs::read(destination)?, bytes);
    state.lock().unwrap().track = Value::Null;
    m.read(true, &ini, true, &mut text);
    assert_eq!(text.as_deref().map(Path::new), Some(waiting.as_path()));
    assert!(super::super::web::Request::http_bytes("file:///C:/untrusted").is_err());
    Ok(())
}

#[test]
fn queue_follows_current_track_and_sets_song_by_index_or_offset() -> Result<()> {
    let state = Arc::new(Shared::default());
    let first = json!({"index":1,"title":"First","artist":"A","duration":62100});
    let second = json!({"index":2,"title":"Second","artist":"A","albumArtist":"B"});
    let third = json!({"index":3,"title":"Second","artist":"C","playCount":8});
    let queue = json!({"channel":"queue","payload":[first,second,third]});
    let track = json!({"channel":"track","payload":second});
    let read = |offset: &str, field: &str| {
        let mut m = Measure::parse(&Options::from([
            ("playerinfo".into(), "Queue".into()),
            ("queuelocation".into(), offset.into()),
            ("queuetype".into(), field.into()),
            ("disableleadingzero".into(), "1".into()),
        ]))
        .unwrap();
        m.service = Some(state.clone());
        let mut text = None;
        m.read(true, &Ini::default(), false, &mut text);
        text.unwrap()
    };
    for frames in [[queue.clone(), track.clone()], [track, queue]] {
        *state.lock().unwrap() = Playback::default();
        assert!(state.lock().unwrap().request("SetSong 0").is_err());
        for frame in frames {
            state.lock().unwrap().receive(frame)?;
        }
        assert_eq!(read("-1", "Duration"), "1:02");
        assert_eq!(read("0", "AlbumArtist"), "B");
        assert_eq!(read("+1", "PlayCount"), "8");
        assert_eq!(read("-2", "Index"), "0");
        assert_eq!(read("+2", "Title"), "");
        for (cmd, expected) in [
            ("SetSong -3", &first),
            ("SetSong +1", &third),
            ("SetSong 1", &second),
        ] {
            assert_eq!(
                state.lock().unwrap().request(cmd)?,
                json!({"namespace":"queue","method":"playTrack","arguments":[expected],"requestID":2})
            );
        }
        state
            .lock()
            .unwrap()
            .receive(json!({"channel":"track","payload":third}))?;
        assert_eq!(read("-1", "Index"), "2");
        assert_eq!(read("0", "Artist"), "C");
    }
    Ok(())
}

#[test]
fn player_socket_supplies_track_time_and_accepts_relative_commands() -> Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let address = listener.local_addr()?;
    let state = Arc::new(Shared::default());
    let weak = Arc::downgrade(&state);
    let client = thread::spawn(move || session(address, &weak));
    let (stream, _) = listener.accept()?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut socket = tungstenite::accept(stream)?;
    for message in [
        json!({"channel":"API_VERSION","payload":"1.1.0"}),
        json!({"channel":"track","payload":{"title":"Radio","album":"Unknown Album","artist":"テスト"}}),
        json!({"channel":"volume","payload":33}),
        json!({"channel":"themeType","payload":"FULL"}),
        json!({"channel":"themeColor","payload":"#fa1380"}),
        json!({"channel":"playState","payload":true}),
        json!({"channel":"time","payload":{"current":62500,"total":250000}}),
    ] {
        socket.send(Message::text(message.to_string()))?;
    }
    let start = Instant::now();
    while state.lock().unwrap().total() == 0 {
        ensure!(
            start.elapsed() < Duration::from_secs(3),
            "time update timed out"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let read = |kind| {
        let mut text = None;
        let (number, max) = measure(kind, &state).read(true, &Ini::default(), false, &mut text);
        (number, max, text)
    };
    assert_eq!(read("ConnectionStatus").0, 1.);
    assert_eq!(read("Title").2.as_deref(), Some("Radio"));
    assert_eq!(read("Album").2.as_deref(), Some(""));
    assert_eq!(read("Artist").2.as_deref(), Some("テスト"));
    assert_eq!(read("State").0, 1.);
    assert_eq!(read("ThemeType").0, 1.);
    assert_eq!(read("ThemeColor").2.as_deref(), Some("250, 19, 128"));
    for color in ["rgb(1, 2, 3)", "#invalid"] {
        state
            .lock()
            .unwrap()
            .receive(json!({"channel":"themeColor","payload":color}))?;
        assert_eq!(read("ThemeColor").2.as_deref(), Some("1, 2, 3"));
    }
    assert_eq!(read("Progress"), (25., 100., None));
    assert_eq!(read("Position"), (62., 1., Some("01:02".into())));
    assert_eq!(read("Duration").2.as_deref(), Some("04:10"));
    let mut position = measure("Position", &state);
    position.millis = true;
    position.no_zero = true;
    let mut text = None;
    assert_eq!(
        position.read(true, &Ini::default(), false, &mut text).0,
        62.5
    );
    assert_eq!(text.as_deref(), Some("1:02"));
    for (action, expected) in [
        (
            "SetPosition +10",
            json!({"namespace":"playback","method":"setCurrentTime","arguments":[87500]}),
        ),
        (
            "SetVolume -50",
            json!({"namespace":"volume","method":"setVolume","arguments":[0]}),
        ),
        (
            "PlayPause",
            json!({"namespace":"playback","method":"playPause"}),
        ),
    ] {
        position.command(action, true)?;
        assert_eq!(
            serde_json::from_str::<Value>(socket.read()?.to_text()?)?,
            expected
        );
    }
    socket.close(None)?;
    client.join().unwrap()?;
    Ok(())
}

#[test]
fn offline_and_incompatible_player_connections_do_not_expose_metadata() -> Result<()> {
    let state = Arc::new(Shared::default());
    let mut player = state.lock().unwrap();
    assert!(
        player
            .receive(json!({"channel":"API_VERSION","payload":"2.0.0"}))
            .is_err()
    );
    player.receive(json!({"channel":"track","payload":{"title":"Hidden"}}))?;
    drop(player);
    let mut m = measure("Title", &state);
    let mut text = None;
    m.read(false, &Ini::default(), false, &mut text);
    assert_eq!(text.as_deref(), Some(""));
    assert!(m.service.is_none());
    Ok(())
}
