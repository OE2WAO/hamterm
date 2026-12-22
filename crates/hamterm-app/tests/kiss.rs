//! Zwei Engines über KISS über TCP: ein kleiner Test-Relay nimmt beide
//! TCP-Verbindungen an und reicht den Bytestrom (KISS-Rahmen) zwischen
//! ihnen weiter – ein nachgebauter „Funkweg“ wie zwei Direwolf-Instanzen
//! auf einer Frequenz. Echte Sockets auf 127.0.0.1, deshalb Echtzeit.

mod common;

use std::time::Duration;

use common::{Eng, P1, WAIT};
use hamterm_app::settings::{PortKind, PortSettings, Settings};
use hamterm_app::{Command, CommandReply, Event, PortStatus, SessionId};
use hamterm_ax25::{LinkParams, LinkState};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

fn kiss_settings(call: &str, ssid: u8, port: u16, dl: &std::path::Path) -> Settings {
    let mut s = Settings::default();
    s.transfer.download_dir = dl.to_string_lossy().into_owned();
    s.ports.push(PortSettings {
        id: P1,
        name: "Direwolf".into(),
        enabled: true,
        kind: PortKind::KissTcp {
            host: "127.0.0.1".into(),
            port,
            channel: 0,
            tnc: Default::default(),
        },
        link: LinkParams::default(),
        tx_charset: Default::default(),
    });
    s.set_single_call(call, ssid);
    s
}

/// Relay: nimmt zwei Verbindungen an und verbindet sie in beide Richtungen.
async fn relay() -> (u16, JoinHandle<()>) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        let (mut a, _) = l.accept().await.unwrap();
        let (mut b, _) = l.accept().await.unwrap();
        let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
    });
    (port, task)
}

async fn recv_text(e: &mut Eng, id: SessionId, len: usize) -> String {
    let mut text = String::new();
    e.until("Text", |ev| {
        if let Event::SessionData { id: i, text: t, .. } = ev {
            if *i == id {
                text.push_str(t);
            }
        }
        text.chars().count() >= len
    })
    .await;
    text
}

#[tokio::test]
async fn two_engines_connect_and_chat_over_kiss_tcp() {
    let tmp = tempfile::tempdir().unwrap();
    let (port, relay) = relay().await;
    let mut a = Eng::start(
        kiss_settings("OE2WAO", 1, port, &tmp.path().join("a")),
        None,
    );
    let mut b = Eng::start(
        kiss_settings("OE5DXL", 0, port, &tmp.path().join("b")),
        None,
    );
    a.wait_up().await;
    b.wait_up().await;
    let sa = match a
        .cmd(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap()
    {
        CommandReply::Session(id) => id,
        r => panic!("{r:?}"),
    };
    let ev = b
        .until("SessionOpened", |e| {
            matches!(e, Event::SessionOpened { .. })
        })
        .await;
    let sb = match ev.last() {
        Some(Event::SessionOpened { id, port_name, .. }) => {
            assert_eq!(port_name, "Direwolf");
            *id
        }
        _ => unreachable!(),
    };
    a.until(
        "verbunden",
        |e| matches!(e, Event::SessionState { id, state: LinkState::Connected, .. } if *id == sa),
    )
    .await;
    // Mit Bytes, die KISS maskieren muss: Der Port sendet Windows-1252,
    // „À“ = 0xC0 (FEND), „Û“ = 0xDB (FESC).
    let text = "Hallo über KISS ÀÛ\n";
    a.cmd(Command::Send {
        session: sa,
        text: text.into(),
    })
    .unwrap();
    let got = recv_text(&mut b, sb, text.chars().count()).await;
    assert_eq!(got, text);
    b.cmd(Command::Send {
        session: sb,
        text: "73\n".into(),
    })
    .unwrap();
    assert_eq!(recv_text(&mut a, sa, 3).await, "73\n");
    a.cmd(Command::Disconnect { session: sa }).unwrap();
    b.until(
        "getrennt",
        |e| matches!(e, Event::SessionState { id, state: LinkState::Disconnected, .. } if *id == sb),
    )
    .await;
    relay.abort();
}

#[tokio::test]
async fn kiss_tcp_down_reports_reconnecting_once_then_up() {
    // Freien Port finden; dort lauscht zunächst niemand („Direwolf läuft nicht“).
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut a = Eng::start(kiss_settings("OE2WAO", 1, port, tmp.path()), None);
    let ev = a
        .until("Reconnecting", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Reconnecting(_),
                    ..
                }
            )
        })
        .await;
    let Some(Event::Port {
        id,
        status: PortStatus::Reconnecting(text),
    }) = ev.last()
    else {
        unreachable!()
    };
    assert_eq!(*id, P1);
    assert!(text.contains(&port.to_string()), "{text}");
    assert!(text.contains("Direwolf"), "{text}");
    // Verbinden wird abgelehnt, mit verständlichem Grund.
    let err = a
        .cmd(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(err.contains("verbinde neu"), "{err}");
    // Weitere gescheiterte Versuche (nach 2 s) mit demselben Grund: kein
    // neuer Status, kein neuer Monitor-Eintrag.
    let later = a.collect_for(Duration::from_millis(6000)).await;
    let repeats = later
        .iter()
        .filter(|e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Reconnecting(_),
                    ..
                }
            )
        })
        .count();
    let debug = later
        .iter()
        .filter(|e| matches!(e, Event::Monitor(m) if m.text.contains("verbinde neu")))
        .count();
    let all_debug: usize = ev
        .iter()
        .filter(|e| matches!(e, Event::Monitor(m) if m.text.contains("verbinde neu")))
        .count();
    assert_eq!((repeats, debug), (0, 0), "{later:#?}");
    assert_eq!(all_debug, 1);
    // Jetzt lauscht jemand: der Port verbindet selbsttätig und meldet Up.
    let l = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    let accept = tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        // Verbindung offen halten, bis der Test endet.
        tokio::time::sleep(WAIT).await;
        drop(s);
    });
    a.wait_up().await;
    accept.abort();
}

#[tokio::test]
async fn disabled_port_is_off_and_reconnect_reopens() {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let tmp = tempfile::tempdir().unwrap();
    let mut s = kiss_settings("OE2WAO", 1, port, tmp.path());
    s.ports[0].enabled = false;
    let mut a = Eng::start(s.clone(), None);
    a.until("Off", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Off,
                ..
            }
        )
    })
    .await;
    let err = a
        .cmd(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(err.contains("ausgeschaltet"), "{err}");
    let err = a.cmd(Command::RetryPort(P1)).unwrap_err();
    assert!(err.contains("ausgeschaltet"), "{err}");
    // Nichts hat sich verbunden.
    assert!(tokio::time::timeout(Duration::from_millis(300), l.accept())
        .await
        .is_err());

    // Einschalten: Port verbindet sich.
    s.ports[0].enabled = true;
    a.cmd(Command::ApplySettings(s.clone())).unwrap();
    let (first, _) = tokio::time::timeout(WAIT, l.accept())
        .await
        .unwrap()
        .unwrap();
    a.wait_up().await;

    // „Neu verbinden“ bei laufendem Port: neue TCP-Verbindung ohne Wartezeit.
    a.cmd(Command::RetryPort(P1)).unwrap();
    let (_second, _) = tokio::time::timeout(Duration::from_secs(1), l.accept())
        .await
        .expect("kein sofortiges Neuverbinden")
        .unwrap();
    a.wait_up().await;
    drop(first);

    // Ausschalten: Port meldet Off.
    s.ports[0].enabled = false;
    a.cmd(Command::ApplySettings(s)).unwrap();
    a.until("Off", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Off,
                ..
            }
        )
    })
    .await;
}
