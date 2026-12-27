use super::*;
use std::{net::TcpListener, time::Instant};

fn measure(kind: &str, state: &Arc<Shared>) -> Measure {
    let mut m = Measure::parse(&Options::from([("playerinfo".into(), kind.into())])).unwrap();
    m.service = Some(state.clone());
    m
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
        let (number, max) = measure(kind, &state).read(true, &mut text);
        (number, max, text)
    };
    assert_eq!(read("ConnectionStatus").0, 1.);
    assert_eq!(read("Title").2.as_deref(), Some("Radio"));
    assert_eq!(read("Album").2.as_deref(), Some(""));
    assert_eq!(read("Artist").2.as_deref(), Some("テスト"));
    assert_eq!(read("State").0, 1.);
    assert_eq!(read("Progress"), (25., 100., None));
    assert_eq!(read("Position"), (62., 1., Some("01:02".into())));
    assert_eq!(read("Duration").2.as_deref(), Some("04:10"));
    let mut position = measure("Position", &state);
    position.millis = true;
    position.no_zero = true;
    let mut text = None;
    assert_eq!(position.read(true, &mut text).0, 62.5);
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
    m.read(false, &mut text);
    assert_eq!(text.as_deref(), Some(""));
    assert!(m.service.is_none());
    Ok(())
}
