//! Engine-Tests: zwei Engines (bzw. eine Engine und ein roher UDP-Gegenpart)
//! über AXUDP auf 127.0.0.1. Jede Test-Funktion nutzt eigene Ports
//! (27200–27689).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hamterm_app::incoming::{sid_line, Directory, KnownStation};
use hamterm_app::monitor::{Dir, MonitorEntry};
use hamterm_app::peer::PeerInfo;
use hamterm_app::settings::{AcceptMode, PortKind, PortSettings, Settings};
use hamterm_app::store::{MergeOutcome, Store};
use hamterm_app::template::VERSION;
use hamterm_app::{
    start, start_with, start_with_journal, Command, CommandReply, EngineHandle, EngineOptions,
    Event, PeerInfoOutcome, PortStatus, SessionId,
};
use hamterm_ax25::{Address, Callsign, Control, Digi, Frame, LinkParams, LinkState};
use hamterm_transport::{axudp, PortId};
use tokio::net::UdpSocket;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::time::timeout;

const P1: PortId = PortId(1);
const WAIT: Duration = Duration::from_secs(10);

fn settings(call: &str, ssid: u8, local_port: u16, remote_port: u16) -> Settings {
    let mut s = Settings::default();
    s.ports.push(PortSettings {
        id: P1,
        name: "test".into(),
        enabled: true,
        kind: PortKind::Axudp {
            remote_host: "127.0.0.1".into(),
            remote_port,
            local_port,
            keepalive: true,
        },
        link: LinkParams::default(),
        tx_charset: Default::default(),
    });
    s.set_single_call(call, ssid);
    s
}

struct Eng {
    h: EngineHandle,
    rx: Receiver<Event>,
}

impl Eng {
    fn start(s: Settings) -> Eng {
        let h = start(s);
        let rx = h.subscribe();
        Eng { h, rx }
    }

    /// Wie `start`, mit Stationsverzeichnis.
    fn with_directory(s: Settings, directory: Box<dyn Directory>) -> Eng {
        let h = start_with(
            s,
            EngineOptions {
                journal: None,
                directory: Some(directory),
                credentials: None,
                transfer_timeout_ms: None,
                aprs: None,
            },
        );
        let rx = h.subscribe();
        Eng { h, rx }
    }

    fn cmd(&self, c: Command) -> CommandReply {
        self.h.command(c).expect("Kommando")
    }

    /// Wartet auf ein Ereignis, das `pred` erfüllt; liefert alle Ereignisse
    /// bis einschließlich diesem.
    async fn until(&mut self, what: &str, mut pred: impl FnMut(&Event) -> bool) -> Vec<Event> {
        let mut seen = Vec::new();
        let r = timeout(WAIT, async {
            loop {
                match self.rx.recv().await {
                    Ok(e) => {
                        let hit = pred(&e);
                        seen.push(e);
                        if hit {
                            return;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => panic!("Ereigniskanal geschlossen"),
                }
            }
        })
        .await;
        if r.is_err() {
            panic!("Zeitüberschreitung beim Warten auf {what}; gesehen: {seen:#?}");
        }
        seen
    }

    /// Sammelt Ereignisse für die Dauer `d`.
    async fn collect_for(&mut self, d: Duration) -> Vec<Event> {
        let mut seen = Vec::new();
        let _ = timeout(d, async {
            loop {
                match self.rx.recv().await {
                    Ok(e) => seen.push(e),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                }
            }
        })
        .await;
        seen
    }

    async fn wait_up(&mut self) {
        self.until("Port bereit", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Up,
                    ..
                }
            )
        })
        .await;
    }

    fn connect(&self, remote: &str) -> SessionId {
        match self.cmd(Command::Connect {
            port: P1,
            profile: 1,
            remote: remote.into(),
            via: vec![],
        }) {
            CommandReply::Session(id) => id,
            r => panic!("unerwartete Antwort {r:?}"),
        }
    }

    fn send(&self, id: SessionId, text: &str) -> u64 {
        match self.cmd(Command::Send {
            session: id,
            text: text.into(),
        }) {
            CommandReply::Sent(n) => n,
            r => panic!("unerwartete Antwort {r:?}"),
        }
    }

    async fn wait_state(&mut self, id: SessionId, st: LinkState) {
        self.until(
            &format!("{id:?} {st:?}"),
            |e| matches!(e, Event::SessionState { id: i, state, .. } if *i == id && *state == st),
        )
        .await;
    }

    async fn wait_opened(&mut self) -> (SessionId, bool, String) {
        let ev = self
            .until("SessionOpened", |e| {
                matches!(e, Event::SessionOpened { .. })
            })
            .await;
        match ev.last() {
            Some(Event::SessionOpened {
                id,
                incoming,
                remote,
                ..
            }) => (*id, *incoming, remote.clone()),
            _ => unreachable!(),
        }
    }

    /// Empfängt Text der Sitzung, bis `len` Zeichen da sind.
    async fn recv_text(&mut self, id: SessionId, len: usize) -> String {
        let mut text = String::new();
        self.until("Text", |e| {
            if let Event::SessionData { id: i, text: t, .. } = e {
                if *i == id {
                    text.push_str(t);
                }
            }
            text.chars().count() >= len
        })
        .await;
        text
    }
}

fn monitor(events: &[Event]) -> Vec<&MonitorEntry> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Monitor(m) => Some(m),
            _ => None,
        })
        .collect()
}

fn is_frame(m: &MonitorEntry, dir: Dir, kind: &str) -> bool {
    m.dir == dir && m.summary.as_ref().is_some_and(|s| s.kind == kind)
}

fn is_tx(e: &Event, kind: &str) -> bool {
    matches!(e, Event::Monitor(m) if is_frame(m, Dir::Tx, kind))
}

/// Startet A (OE2WAO-1) und B (OE5DXL) auf `base`/`base+1` und verbindet A → B.
async fn connected_pair(base: u16) -> (Eng, Eng, SessionId, SessionId) {
    let a = Eng::start(settings("OE2WAO", 1, base, base + 1));
    pair_with(a, base).await
}

/// Wie `connected_pair`, A schickt zusätzlich über den Journal-Kanal.
async fn connected_pair_journal(
    base: u16,
) -> (
    Eng,
    Eng,
    SessionId,
    SessionId,
    std::sync::mpsc::Receiver<hamterm_app::journal::JournalMsg>,
) {
    let (tx, journal) = std::sync::mpsc::channel();
    let h = start_with_journal(settings("OE2WAO", 1, base, base + 1), tx);
    let rx = h.subscribe();
    let (a, b, sa, sb) = pair_with(Eng { h, rx }, base).await;
    (a, b, sa, sb, journal)
}

/// Wie `connected_pair`, beide ohne hamterm-Modus (//COMP wie zu anderen Programmen).
async fn connected_pair_no_mode(base: u16) -> (Eng, Eng, SessionId, SessionId) {
    let mut sa = settings("OE2WAO", 1, base, base + 1);
    sa.advanced.hamterm_mode = false;
    let mut sb = settings("OE5DXL", 0, base + 1, base);
    sb.advanced.hamterm_mode = false;
    pair_of(Eng::start(sa), Eng::start(sb)).await
}

async fn pair_with(a: Eng, base: u16) -> (Eng, Eng, SessionId, SessionId) {
    let b = Eng::start(settings("OE5DXL", 0, base + 1, base));
    pair_of(a, b).await
}

async fn pair_of(mut a: Eng, mut b: Eng) -> (Eng, Eng, SessionId, SessionId) {
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    let (sb, incoming, remote) = b.wait_opened().await;
    assert!(incoming);
    assert_eq!(remote, "OE2WAO-1");
    a.wait_state(sa, LinkState::Connected).await;
    (a, b, sa, sb)
}

fn long_text() -> String {
    let mut t = String::new();
    let mut i = 0;
    while t.len() < 2000 {
        t.push_str(&format!("Zeile {i:04} äöü der langen Einfügung\n"));
        i += 1;
    }
    t
}

// --- Tests aus dem Brief ---

#[tokio::test]
async fn engine_connect_send_receive() {
    let (mut a, mut b, sa, sb) = connected_pair(27200).await;
    let n = a.send(sa, "Hallo\n");
    assert_eq!(b.recv_text(sb, 6).await, "Hallo\n");
    a.until(
        "Delivered",
        |e| matches!(e, Event::Delivered { id, send } if *id == sa && *send == n),
    )
    .await;
}

#[tokio::test]
async fn engine_long_paste() {
    let (mut a, mut b, sa, sb) = connected_pair(27210).await;
    let t = long_text();
    let n = a.send(sa, &t);
    assert_eq!(b.recv_text(sb, t.chars().count()).await, t);
    a.until(
        "Delivered",
        |e| matches!(e, Event::Delivered { send, .. } if *send == n),
    )
    .await;
    // Andere Sendungen (z. B. die hamterm-Kennung nach dem Verbindungsaufbau)
    // dürfen ihr eigenes Delivered später melden.
    let later = a.collect_for(Duration::from_millis(500)).await;
    assert!(
        !later
            .iter()
            .any(|e| matches!(e, Event::Delivered { send, .. } if *send == n)),
        "genau ein Delivered erwartet (send {n}): {later:#?}"
    );
}

#[tokio::test]
async fn engine_monitor_emits_tx_rx_and_debug() {
    let mut a = Eng::start(settings("OE2WAO", 1, 27220, 27221));
    let mut b = Eng::start(settings("OE5DXL", 0, 27221, 27220));
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    let mut seen = Vec::new();
    seen.extend(
        a.until("Connected", |e| {
            matches!(e, Event::SessionState { id, state: LinkState::Connected, .. } if *id == sa)
        })
        .await,
    );
    let m = monitor(&seen);
    assert!(m.iter().any(|m| is_frame(m, Dir::Tx, "SABM")), "{m:#?}");
    assert!(m.iter().any(|m| is_frame(m, Dir::Rx, "UA")), "{m:#?}");
    assert!(m.iter().any(|m| m.dir == Dir::Debug), "{m:#?}");
    let sabm = m.iter().find(|m| is_frame(m, Dir::Tx, "SABM")).unwrap();
    assert_eq!(
        Frame::decode(&sabm.raw).unwrap().control,
        Control::SABM { p: true }
    );
    assert!(sabm.time_ms > 1_600_000_000_000, "Wanduhrzeit");
}

#[tokio::test]
async fn engine_port_in_use_reports_status() {
    let blocker = std::net::UdpSocket::bind(("0.0.0.0", 27230)).unwrap();
    let mut a = Eng::start(settings("OE2WAO", 1, 27230, 27231));
    let ev = a
        .until("Port belegt", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Busy(_),
                    ..
                }
            )
        })
        .await;
    assert!(
        matches!(
            ev.last(),
            Some(Event::Port {
                id: P1,
                status: PortStatus::Busy(27230)
            })
        ),
        "{ev:#?}"
    );
    assert!(monitor(&ev)
        .iter()
        .any(|m| m.dir == Dir::Debug && m.text.contains("belegt oder gesperrt")));
    // Verbinden auf dem ausgefallenen Port: sofort ein Fehler, kein Hängen.
    let err =
        a.h.command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(err.contains("nicht bereit"), "{err}");
    assert!(err.contains("belegt"), "{err}");
    // Solange der Port belegt bleibt, scheitert auch der erneute Versuch.
    assert_eq!(a.cmd(Command::RetryPort(P1)), CommandReply::None);
    a.until("erneut belegt", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Busy(27230),
                ..
            }
        )
    })
    .await;
    // Anderes Programm beendet: erneuter Versuch öffnet den Port.
    drop(blocker);
    assert_eq!(a.cmd(Command::RetryPort(P1)), CommandReply::None);
    a.wait_up().await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27231, 27230));
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    a.wait_state(sa, LinkState::Connected).await;
    // „Neu verbinden“ bei laufendem Port: Port öffnet neu, die Verbindung
    // darauf wird getrennt.
    assert_eq!(a.cmd(Command::RetryPort(P1)), CommandReply::None);
    let ev = a
        .until("wieder bereit", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Up,
                    ..
                }
            )
        })
        .await;
    assert!(
        ev.iter()
            .any(|e| matches!(e, Event::SessionState { id, state: LinkState::Disconnected, .. } if *id == sa)),
        "{ev:#?}"
    );
    assert!(a.h.command(Command::RetryPort(PortId(9))).is_err());
}

#[tokio::test]
async fn unchanged_settings_restart_failed_port() {
    let blocker = std::net::UdpSocket::bind(("0.0.0.0", 27235)).unwrap();
    let s = settings("OE2WAO", 1, 27235, 27236);
    let mut a = Eng::start(s.clone());
    a.until("Port belegt", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Busy(27235),
                ..
            }
        )
    })
    .await;
    drop(blocker);
    assert_eq!(a.cmd(Command::ApplySettings(s)), CommandReply::None);
    a.wait_up().await;
}

#[tokio::test]
async fn resolve_failure_fails_port_and_connect_reports_it() {
    let mut s = settings("OE2WAO", 1, 27237, 27238);
    let PortKind::Axudp { remote_host, .. } = &mut s.ports[0].kind else {
        unreachable!()
    };
    *remote_host = "gibt-es-nicht.invalid".into();
    let mut a = Eng::start(s);
    a.until("Port-Fehler", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Error(_),
                ..
            }
        )
    })
    .await;
    let err =
        a.h.command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(err.contains("nicht bereit"), "{err}");
    assert!(err.contains("nicht auflösbar"), "{err}");
}

// --- Entscheidungen des Controllers ---

#[tokio::test]
async fn graceful_disconnect_waits_for_delivered_then_disc() {
    let (mut a, mut b, sa, sb) = connected_pair(27240).await;
    let t = long_text();
    let n = a.send(sa, &t);
    assert_eq!(
        a.cmd(Command::Disconnect { session: sa }),
        CommandReply::None
    );
    let ev = a.until("DISC gesendet", |e| is_tx(e, "DISC")).await;
    let delivered = ev
        .iter()
        .position(|e| matches!(e, Event::Delivered { send, .. } if *send == n));
    assert!(delivered.is_some(), "Delivered vor DISC erwartet");
    assert!(
        monitor(&ev)
            .iter()
            .any(|m| m.dir == Dir::Debug && m.text.contains("wartet")),
        "Debug-Hinweis zum Warten erwartet"
    );
    assert_eq!(b.recv_text(sb, t.chars().count()).await, t);
    a.wait_state(sa, LinkState::Disconnected).await;
    b.wait_state(sb, LinkState::Disconnected).await;
}

fn closed_local(ev: &[Event], sa: SessionId) -> bool {
    ev.iter().any(|e| {
        matches!(
            e,
            Event::SessionState {
                id,
                state: LinkState::Disconnected,
                reason: Some(hamterm_ax25::DisconnectReason::Local),
            } if *id == sa
        )
    })
}

/// Roher Gegenpart: beantwortet nur den SABM, danach stumm.
async fn silent_peer(local: u16, remote: u16) -> (Eng, Peer, SessionId) {
    let peer = Peer::bind(remote, local).await;
    let mut a = Eng::start(settings("OE2WAO", 1, local, remote));
    a.wait_up().await;
    let sa = a.connect("OE5DXL");
    let sabm = peer.recv().await;
    assert_eq!(sabm.control, Control::SABM { p: true });
    peer.send(&answer(&sabm, Control::UA { f: true })).await;
    a.wait_state(sa, LinkState::Connected).await;
    (a, peer, sa)
}

#[tokio::test]
async fn second_disconnect_while_data_waits_is_hard() {
    // Daten bleiben unbestätigt: das erste Trennen sendet noch kein DISC.
    let (mut a, _peer, sa) = silent_peer(27250, 27251).await;
    a.send(
        sa, "x
",
    );
    a.cmd(Command::Disconnect { session: sa });
    let ev = a.collect_for(Duration::from_millis(400)).await;
    assert!(!ev.iter().any(|e| is_tx(e, "DISC")), "erst warten");
    assert!(monitor(&ev)
        .iter()
        .any(|m| m.dir == Dir::Debug && m.text.contains("wartet")));
    // Zweites Trennen: ein DISC und sofort lokal getrennt.
    a.cmd(Command::Disconnect { session: sa });
    let ev = a.collect_for(Duration::from_millis(300)).await;
    assert_eq!(ev.iter().filter(|e| is_tx(e, "DISC")).count(), 1, "{ev:#?}");
    assert!(!ev.iter().any(|e| matches!(e, Event::Delivered { .. })));
    assert!(closed_local(&ev, sa), "{ev:#?}");
}

#[tokio::test]
async fn second_disconnect_while_waiting_for_ua_closes_locally() {
    // Ohne offene Daten: DISC sofort, dann Warten auf UA (bleibt aus).
    let (mut a, _peer, sa) = silent_peer(27252, 27253).await;
    a.cmd(Command::Disconnect { session: sa });
    let ev = a.collect_for(Duration::from_millis(300)).await;
    assert_eq!(ev.iter().filter(|e| is_tx(e, "DISC")).count(), 1, "{ev:#?}");
    assert!(ev.iter().any(|e| matches!(
        e,
        Event::SessionState { id, state: LinkState::Disconnecting, .. } if *id == sa
    )));
    // Zweites Trennen: kein weiteres DISC, sofort lokal getrennt.
    a.cmd(Command::Disconnect { session: sa });
    let ev = a.collect_for(Duration::from_millis(300)).await;
    assert!(!ev.iter().any(|e| is_tx(e, "DISC")), "{ev:#?}");
    assert!(closed_local(&ev, sa), "{ev:#?}");
}

#[tokio::test]
async fn disconnect_while_connecting_aborts_at_once() {
    // Gegenstelle existiert nicht: Trennen im Aufbau bricht sofort ab.
    let mut a = Eng::start(settings("OE2WAO", 1, 27255, 27256));
    a.wait_up().await;
    let sa = a.connect("NOCALL");
    a.wait_state(sa, LinkState::Connecting).await;
    a.send(sa, "schon getippt\n");
    a.cmd(Command::Disconnect { session: sa });
    let ev = a.collect_for(Duration::from_millis(300)).await;
    assert!(ev.iter().any(|e| is_tx(e, "DISC")), "{ev:#?}");
    assert!(
        ev.iter().any(|e| matches!(
            e,
            Event::SessionState {
                id,
                state: LinkState::Disconnected,
                reason: Some(hamterm_ax25::DisconnectReason::Local),
            } if *id == sa
        )),
        "{ev:#?}"
    );
    // Danach ist die Sitzung nicht mehr sendebereit.
    assert!(a
        .h
        .command(Command::Send {
            session: sa,
            text: "x".into(),
        })
        .is_err());
}

/// Antwort auf einen Frame der Engine (Adressen vertauscht, Antwort-Bit).
fn answer(to: &Frame, control: Control) -> Frame {
    Frame {
        addr: Address {
            dest: to.addr.src.clone(),
            src: to.addr.dest.clone(),
            digis: vec![],
            command: false,
        },
        control,
        pid: None,
        info: vec![],
    }
}

/// Roher AXUDP-Gegenpart für gezielte Frames.
struct Peer {
    sock: UdpSocket,
}

impl Peer {
    async fn bind(port: u16, engine_port: u16) -> Peer {
        let sock = UdpSocket::bind(("127.0.0.1", port)).await.unwrap();
        sock.connect(("127.0.0.1", engine_port)).await.unwrap();
        Peer { sock }
    }

    async fn send(&self, f: &Frame) {
        self.sock.send(&axudp::encode(&f.encode())).await.unwrap();
    }

    async fn recv(&self) -> Frame {
        let mut buf = [0u8; 2048];
        let n = timeout(WAIT, self.sock.recv(&mut buf))
            .await
            .expect("Zeitüberschreitung beim Empfang")
            .unwrap();
        Frame::decode(&axudp::decode(&buf[..n]).unwrap()).unwrap()
    }
}

fn cs(s: &str) -> Callsign {
    Callsign::parse(s).unwrap()
}

fn peer_frame(control: Control, digis: Vec<Digi>) -> Frame {
    let pid = matches!(control, Control::I { .. }).then_some(0xF0);
    Frame {
        addr: Address {
            dest: cs("OE5DXL-3"),
            src: cs("DL1ABC"),
            digis,
            command: true,
        },
        control,
        pid,
        info: if pid.is_some() {
            b"hi\r".to_vec()
        } else {
            vec![]
        },
    }
}

#[tokio::test]
async fn non_repeated_digi_path_is_monitor_only() {
    let peer = Peer::bind(27261, 27260).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27260, 27261));
    b.wait_up().await;
    let digi = |repeated| {
        vec![Digi {
            call: cs("OE2XZR"),
            repeated,
        }]
    };
    peer.send(&peer_frame(Control::SABM { p: true }, digi(false)))
        .await;
    let ev = b
        .until(
            "Rx SABM",
            |e| matches!(e, Event::Monitor(m) if is_frame(m, Dir::Rx, "SABM")),
        )
        .await;
    assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
    let later = b.collect_for(Duration::from_millis(300)).await;
    assert!(!later
        .iter()
        .any(|e| matches!(e, Event::SessionOpened { .. })));
    assert!(!later.iter().any(|e| is_tx(e, "UA") || is_tx(e, "DM")));

    // Vollständig wiederholt: wird angenommen (an SSID -3, Rückweg über OE2XZR).
    peer.send(&peer_frame(Control::SABM { p: true }, digi(true)))
        .await;
    let ev = b
        .until("SessionOpened", |e| {
            matches!(e, Event::SessionOpened { .. })
        })
        .await;
    match ev.last() {
        Some(Event::SessionOpened {
            local,
            remote,
            via,
            incoming,
            ..
        }) => {
            assert_eq!(local, "OE5DXL-3");
            assert_eq!(remote, "DL1ABC");
            assert_eq!(via, &vec!["OE2XZR".to_string()]);
            assert!(incoming);
        }
        _ => unreachable!(),
    }
    let ua = peer.recv().await;
    assert_eq!(ua.control, Control::UA { f: true });
    assert_eq!(ua.addr.src, cs("OE5DXL-3"));
    assert_eq!(ua.addr.digis[0].call, cs("OE2XZR"));
}

#[tokio::test]
async fn disc_without_link_answered_with_dm_others_ignored() {
    let peer = Peer::bind(27291, 27290).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27290, 27291));
    b.wait_up().await;
    // RR mit Poll ohne Verbindung: ignoriert
    peer.send(&peer_frame(Control::RR { nr: 0, pf: true }, vec![]))
        .await;
    peer.send(&peer_frame(Control::DISC { p: true }, vec![]))
        .await;
    let f = peer.recv().await;
    assert_eq!(f.control, Control::DM { f: true });
    let ev = b.collect_for(Duration::from_millis(300)).await;
    assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
}

#[tokio::test]
async fn sabm_on_disconnected_old_link_opens_new_incoming_session() {
    let (mut a, mut b, sa, sb) = connected_pair(27270).await;
    a.cmd(Command::Disconnect { session: sa });
    a.wait_state(sa, LinkState::Disconnected).await;
    b.wait_state(sb, LinkState::Disconnected).await;
    let sa2 = a.connect("OE5DXL");
    let (sb2, incoming, remote) = b.wait_opened().await;
    assert!(incoming);
    assert_eq!(remote, "OE2WAO-1", "alte Sitzung getrennt: feste SSID");
    assert_ne!(sb2, sb);
    a.wait_state(sa2, LinkState::Connected).await;
    let n = a.send(sa2, "wieder da\n");
    assert_eq!(b.recv_text(sb2, 10).await, "wieder da\n");
    a.until(
        "Delivered",
        |e| matches!(e, Event::Delivered { send, .. } if *send == n),
    )
    .await;
}

#[tokio::test]
async fn second_connection_to_same_remote_gets_auto_ssid() {
    let (a, mut b, _sa, _sb) = connected_pair(27300).await;
    let mut a = a;
    let _sa2 = a.connect("OE5DXL");
    let ev = a
        .until(
            "SessionOpened",
            |e| matches!(e, Event::SessionOpened { local, .. } if local == "OE2WAO-2"),
        )
        .await;
    assert!(matches!(
        ev.last(),
        Some(Event::SessionOpened {
            ssid_auto: true,
            ..
        })
    ));
    let (_, _, remote) = b.wait_opened().await;
    assert_eq!(remote, "OE2WAO-2");
}

#[tokio::test]
async fn peer_sabm_after_data_reports_session_reset() {
    let peer = Peer::bind(27281, 27280).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27280, 27281));
    b.wait_up().await;
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    let (sb, _, _) = b.wait_opened().await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    peer.send(&peer_frame(
        Control::I {
            ns: 0,
            nr: 0,
            p: false,
        },
        vec![],
    ))
    .await;
    assert_eq!(b.recv_text(sb, 3).await, "hi\n");
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    b.until(
        "SessionReset",
        |e| matches!(e, Event::SessionReset { id } if *id == sb),
    )
    .await;
}

#[tokio::test]
async fn connect_errors_are_reported() {
    let mut s = settings("OE2WAO", 1, 27310, 27311);
    let a = start(s.clone());
    let err = |c| a.command(c).unwrap_err();
    assert!(!err(Command::Connect {
        port: PortId(9),
        profile: 1,
        remote: "OE5DXL".into(),
        via: vec![],
    })
    .is_empty());
    assert!(!err(Command::Connect {
        port: P1,
        profile: 1,
        remote: "KEIN-RUFZEICHEN".into(),
        via: vec![],
    })
    .is_empty());
    assert!(!err(Command::Send {
        session: SessionId(77),
        text: "x".into(),
    })
    .is_empty());
    s.calls.clear();
    drop(a);
    let b = start(Settings { ports: vec![], ..s });
    assert!(b
        .command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .is_err());
}

#[tokio::test]
async fn load_note_appears_as_debug_monitor_entry() {
    let dir = tempfile::tempdir().unwrap();
    let s = Settings::load(dir.path());
    assert!(s.load_note.is_some());
    let mut a = Eng::start(s);
    a.until("Hinweis", |e| {
        matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("Voreinstellungen"))
    })
    .await;
}

#[tokio::test]
async fn debug_note_posted_without_waiting_reaches_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Eng::start(Settings::load(dir.path()));
    a.h.post(Command::DebugNote(
        "Protokolldatei nicht beschreibbar: voll".into(),
    ))
    .unwrap();
    a.until("Hinweis", |e| {
        matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text == "Protokolldatei nicht beschreibbar: voll")
    })
    .await;
}

#[tokio::test]
async fn report_error_reaches_ui_and_monitor() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = Eng::start(Settings::load(dir.path()));
    a.h.post(Command::ReportError(
        "Verbindungsprotokoll nicht beschreibbar: voll".into(),
    ))
    .unwrap();
    a.until("Debug", |e| {
        matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text == "Verbindungsprotokoll nicht beschreibbar: voll")
    })
    .await;
    a.until("Fehler", |e| {
        matches!(e, Event::Error { message } if message == "Verbindungsprotokoll nicht beschreibbar: voll")
    })
    .await;
}

#[tokio::test]
async fn capture_writes_pcap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cap.pcap");
    let mut a = Eng::start(settings("OE2WAO", 1, 27320, 27321));
    let mut b = Eng::start(settings("OE5DXL", 0, 27321, 27320));
    a.wait_up().await;
    b.wait_up().await;
    a.cmd(Command::StartCapture(path.clone()));
    let sa = a.connect("OE5DXL");
    a.wait_state(sa, LinkState::Connected).await;
    a.cmd(Command::StopCapture);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[0..4], &[0xd4, 0xc3, 0xb2, 0xa1]);
    assert!(bytes.len() > 24 + 2 * 16, "SABM und UA im Mitschnitt");
}

#[tokio::test]
async fn apply_settings_restarts_changed_port_and_drops_its_sessions() {
    let mut a = Eng::start(settings("OE2WAO", 1, 27330, 27331));
    a.wait_up().await;
    let sa = a.connect("OE5DXL"); // Gegenstelle fehlt: bleibt im Aufbau
                                  // Gleicher lokaler Port wird sofort wieder gebunden (alter Socket frei).
    let mut s = settings("OE2WAO", 1, 27330, 27332);
    s.station.auto_ssid = false;
    assert_eq!(a.cmd(Command::ApplySettings(s)), CommandReply::None);
    let ev = a
        .until("Port neu bereit", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Up,
                    ..
                }
            )
        })
        .await;
    assert!(ev.iter().any(|e| matches!(
        e,
        Event::SessionState { id, state: LinkState::Disconnected, .. } if *id == sa
    )));
    assert!(!ev.iter().any(|e| matches!(
        e,
        Event::Port {
            status: PortStatus::Error(_),
            ..
        }
    )));
    // auto_ssid aus: zweite Verbindung zur selben Gegenstelle wird abgelehnt
    a.connect("OE5DXL");
    let err =
        a.h.command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(err.contains("schon eine Verbindung"), "{err}");
}

/// AX.25-Parameter ändern, während die Verbindung steht: Sie bleibt, und
/// neue Daten gehen gleich mit der neuen Paketlänge hinaus.
#[tokio::test]
async fn link_parameters_apply_to_running_session() {
    let mut a = Eng::start(settings("OE2WAO", 1, 27878, 27879));
    let mut b = Eng::start(settings("OE0BBB", 0, 27879, 27878));
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE0BBB");
    a.wait_state(sa, LinkState::Connected).await;
    let mut s = settings("OE2WAO", 1, 27878, 27879);
    s.ports[0].link.paclen = 20;
    s.ports[0].link.maxframe = 2;
    s.ports[0].name = "umbenannt".into();
    assert_eq!(a.cmd(Command::ApplySettings(s)), CommandReply::None);
    let ev = a
        .until("neue Werte in der Statistik", |e| {
            matches!(e, Event::SessionStats { id, stats, .. }
                if *id == sa && stats.paclen == 20 && stats.maxframe == 2)
        })
        .await;
    assert!(!ev
        .iter()
        .any(|e| matches!(e, Event::Port { .. } | Event::SessionState { .. })));
}

/// Zwei Ports (1 und 2), beide ohne Gegenstelle (Verbindungen bleiben im Aufbau).
async fn two_ports(auto_ssid: bool, base: u16) -> Eng {
    let mut s = settings("OE2WAO", 0, base, base + 1);
    let mut p2 = s.ports[0].clone();
    p2.id = PortId(2);
    p2.name = "zwei".into();
    p2.kind = PortKind::Axudp {
        remote_host: "127.0.0.1".into(),
        remote_port: base + 3,
        local_port: base + 2,
        keepalive: true,
    };
    s.ports.push(p2);
    for p in &mut s.calls[0].profiles {
        p.ports.push(2);
    }
    s.station.auto_ssid = auto_ssid;
    let mut a = Eng::start(s);
    let mut up = std::collections::HashSet::new();
    while up.len() < 2 {
        let ev = a
            .until("Port bereit", |e| {
                matches!(
                    e,
                    Event::Port {
                        status: PortStatus::Up,
                        ..
                    }
                )
            })
            .await;
        if let Some(Event::Port { id, .. }) = ev.last() {
            up.insert(*id);
        }
    }
    a
}

#[tokio::test]
async fn same_remote_on_other_port_is_refused_without_auto_ssid() {
    let a = two_ports(false, 27580).await;
    a.connect("OE2XZR");
    let err =
        a.h.command(Command::Connect {
            port: PortId(2),
            profile: 1,
            remote: "OE2XZR".into(),
            via: vec![],
        })
        .unwrap_err();
    assert!(
        err.contains("schon eine Verbindung als OE2WAO (Port test)"),
        "{err}"
    );
    // Andere SSID der Gegenstelle ist eine andere Station.
    assert!(matches!(
        a.h.command(Command::Connect {
            port: PortId(2),
            profile: 1,
            remote: "OE2XZR-8".into(),
            via: vec![],
        }),
        Ok(CommandReply::Session(_))
    ));
}

#[tokio::test]
async fn same_remote_on_other_port_gets_auto_ssid() {
    let mut a = two_ports(true, 27590).await;
    a.connect("OE2XZR");
    assert!(matches!(
        a.h.command(Command::Connect {
            port: PortId(2),
            profile: 1,
            remote: "OE2XZR".into(),
            via: vec![],
        }),
        Ok(CommandReply::Session(_))
    ));
    a.until(
        "SessionOpened",
        |e| matches!(e, Event::SessionOpened { local, port, .. } if local == "OE2WAO-1" && *port == PortId(2)),
    )
    .await;
}

/// Zwei Ports; Unterkonfiguration 1 = SSID 0–4 auf Port 1, 2 = SSID 5–10 auf Port 2.
/// Der Gegenpart hängt an Port 2.
async fn profile_rig(base: u16) -> (Eng, Peer) {
    let mut s = settings("OE2WAO", 0, base, base + 1);
    let mut p2 = s.ports[0].clone();
    p2.id = PortId(2);
    p2.name = "zwei".into();
    p2.kind = PortKind::Axudp {
        remote_host: "127.0.0.1".into(),
        remote_port: base + 3,
        local_port: base + 2,
        keepalive: true,
    };
    s.ports.push(p2);
    let profile = |id, ssids: Vec<u8>, port| hamterm_app::own_calls::SsidProfile {
        id,
        label: String::new(),
        ssids,
        ports: vec![port],
    };
    s.calls[0].profiles = vec![
        profile(1, (0..=4).collect(), 1),
        profile(2, (5..=10).collect(), 2),
    ];
    s.station.default_profile = 1;
    let peer = Peer::bind(base + 3, base + 2).await;
    let mut a = Eng::start(s);
    let mut up = std::collections::HashSet::new();
    while up.len() < 2 {
        let ev = a
            .until("Port bereit", |e| {
                matches!(
                    e,
                    Event::Port {
                        status: PortStatus::Up,
                        ..
                    }
                )
            })
            .await;
        if let Some(Event::Port { id, .. }) = ev.last() {
            up.insert(*id);
        }
    }
    (a, peer)
}

#[tokio::test]
async fn connect_uses_profile_lowest_ssid() {
    let (a, peer) = profile_rig(27800).await;
    assert!(matches!(
        a.h.command(Command::Connect {
            port: PortId(2),
            profile: 2,
            remote: "OE5DXL".into(),
            via: vec![],
        }),
        Ok(CommandReply::Session(_))
    ));
    let f = peer.recv().await;
    assert!(matches!(f.control, Control::SABM { .. }), "{f:?}");
    assert_eq!(f.addr.src, cs("OE2WAO-5"));
}

#[tokio::test]
async fn connect_rejects_port_not_in_profile() {
    let (a, _peer) = profile_rig(27810).await;
    let err =
        a.h.command(Command::Connect {
            port: PortId(2),
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert_eq!(err, "Port zwei ist OE2WAO (0–4) nicht zugeordnet");
    let err =
        a.h.command(Command::Connect {
            port: PortId(1),
            profile: 77,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert_eq!(err, "Unterkonfiguration 77 nicht vorhanden");
}

#[tokio::test]
async fn connect_pool_exhausted_message() {
    let mut s = settings("OE2WAO", 0, 27820, 27821);
    s.calls[0].profiles[0].ssids = vec![3];
    s.calls[0].profiles[0].ports = vec![1];
    s.station.auto_ssid = true;
    let mut a = Eng::start(s);
    a.wait_up().await;
    a.connect("OE5DXL");
    let err =
        a.h.command(Command::Connect {
            port: P1,
            profile: 1,
            remote: "OE5DXL".into(),
            via: vec![],
        })
        .unwrap_err();
    assert_eq!(err, "Keine freie SSID in OE2WAO (3)");
}

#[tokio::test]
async fn non_default_profile_lowest_ssid_busy_without_auto_ssid() {
    let mut s = settings("OE2WAO", 0, 27830, 27831);
    s.calls[0].profiles = vec![
        hamterm_app::own_calls::SsidProfile {
            id: 1,
            label: String::new(),
            ssids: vec![0],
            ports: vec![1],
        },
        hamterm_app::own_calls::SsidProfile {
            id: 2,
            label: String::new(),
            ssids: vec![5, 6],
            ports: vec![1],
        },
    ];
    s.station.default_profile = 1;
    s.station.auto_ssid = false;
    let mut a = Eng::start(s);
    a.wait_up().await;
    let connect = |profile| {
        a.h.command(Command::Connect {
            port: P1,
            profile,
            remote: "OE5DXL".into(),
            via: vec![],
        })
    };
    assert!(matches!(connect(2), Ok(CommandReply::Session(_))));
    // Ohne „Bei Bedarf andere SSID“ keine SSID 6, sondern die Meldung.
    let err = connect(2).unwrap_err();
    assert_eq!(
        err,
        "Mit OE5DXL besteht schon eine Verbindung als OE2WAO-5 (Port test)"
    );
    // Die Standard-Unterkonfiguration (SSID 0) ist davon unberührt.
    assert!(matches!(connect(1), Ok(CommandReply::Session(_))));
}

// --- Nachbesserung Runde 1 ---

fn from(src: &str, control: Control, info: &[u8]) -> Frame {
    let mut f = peer_frame(control, vec![]);
    f.addr.src = cs(src);
    f.info = info.to_vec();
    f
}

#[tokio::test]
async fn session_limit_answers_dm_beyond_32() {
    let peer = Peer::bind(27341, 27340).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27340, 27341));
    b.wait_up().await;
    for n in 0..32u8 {
        let src = format!("DL{}AA-{}", 1 + n / 16, n % 16);
        peer.send(&from(&src, Control::SABM { p: true }, &[])).await;
        assert_eq!(peer.recv().await.control, Control::UA { f: true }, "{src}");
        // Danach die Kennzeile (Pflicht bei eingehenden Verbindungen).
        assert!(
            matches!(peer.recv().await.control, Control::I { .. }),
            "{src}"
        );
    }
    peer.send(&from("DL3AA", Control::SABM { p: true }, &[]))
        .await;
    let f = peer.recv().await;
    assert_eq!(f.control, Control::DM { f: true });
    assert_eq!(f.addr.dest, cs("DL3AA"));
    let ev = b
        .until(
            "Debug Grenze",
            |e| matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("32")),
        )
        .await;
    let opened = ev
        .iter()
        .filter(|e| matches!(e, Event::SessionOpened { .. }))
        .count();
    assert_eq!(opened, 32);
}

#[tokio::test]
async fn garbage_datagrams_give_debug_and_engine_survives() {
    let peer = Peer::bind(27351, 27350).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27350, 27351));
    b.wait_up().await;
    // Zufallsbytes (falsche Prüfsumme)
    peer.sock
        .send(&[0x13, 0x37, 0xde, 0xad, 0xbe, 0xef, 0x00])
        .await
        .unwrap();
    b.until(
        "Debug verworfen",
        |e| matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("verworfen")),
    )
    .await;
    // gültige Prüfsumme, aber kein lesbarer Frame
    peer.sock
        .send(&axudp::encode(&[0x01, 0x02, 0x03]))
        .await
        .unwrap();
    b.until("Debug nicht lesbar", |e| {
        matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("nicht lesbar"))
    })
    .await;
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    b.wait_opened().await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
}

#[tokio::test]
async fn sabme_without_link_answered_with_dm() {
    let peer = Peer::bind(27361, 27360).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27360, 27361));
    b.wait_up().await;
    peer.send(&peer_frame(Control::SABME { p: true }, vec![]))
        .await;
    let f = peer.recv().await;
    assert_eq!(f.control, Control::DM { f: true });
    assert_eq!(f.addr.dest, cs("DL1ABC"));
    assert_eq!(f.addr.src, cs("OE5DXL-3"));
    let ev = b.collect_for(Duration::from_millis(200)).await;
    assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
}

#[tokio::test]
async fn empty_send_is_rejected_without_delivered() {
    let mut a = Eng::start(settings("OE2WAO", 1, 27370, 27371));
    a.wait_up().await;
    let sa = a.connect("OE5DXL");
    let r = a.h.command(Command::Send {
        session: sa,
        text: String::new(),
    });
    assert!(r.is_err(), "{r:?}");
    let ev = a.collect_for(Duration::from_millis(200)).await;
    assert!(!ev.iter().any(|e| matches!(e, Event::Delivered { .. })));
}

#[tokio::test]
async fn bare_newline_is_sent_as_cr() {
    // Leere Eingabe in der Oberfläche: nur Zeilenende („weiter mit Return“).
    let (mut a, mut b, sa, sb) = connected_pair(27375).await;
    let n = a.send(sa, "\n");
    a.until(
        "Delivered",
        |e| matches!(e, Event::Delivered { send, .. } if *send == n),
    )
    .await;
    assert_eq!(b.recv_text(sb, 1).await, "\n");
}

#[tokio::test]
async fn disconnect_all_sends_disc_at_once() {
    // Programmende: auch mit unbestätigten Daten sofort DISC, kurze Antwort.
    let (a, mut b, sa, sb) = connected_pair(27395).await;
    let mut c = Eng::start(settings("OE2WAO", 2, 27397, 27398));
    c.wait_up().await;
    let sc = c.connect("NOCALL"); // bleibt im Aufbau
    a.send(sa, &long_text());
    let t = std::time::Instant::now();
    assert_eq!(
        a.h.command_timeout(Command::DisconnectAll, Duration::from_secs(1)),
        Ok(CommandReply::None)
    );
    assert!(t.elapsed() < Duration::from_secs(1));
    b.wait_state(sb, LinkState::Disconnected).await;
    c.cmd(Command::DisconnectAll);
    c.wait_state(sc, LinkState::Disconnected).await;
    // ohne laufende Sitzungen wirkungslos
    assert_eq!(a.cmd(Command::DisconnectAll), CommandReply::None);
}

#[tokio::test]
async fn deleting_call_disconnects_its_sessions() {
    let (mut a, mut b, sa, sb) = connected_pair(27380).await;
    // OE2WAO gelöscht, dafür DL1ABC eingetragen: die Sitzung von OE2WAO endet.
    let mut s = settings("DL1ABC", 0, 27380, 27381);
    s.calls[0].name = "neu".into();
    a.cmd(Command::ApplySettings(s));
    a.wait_state(sa, LinkState::Disconnected).await;
    b.wait_state(sb, LinkState::Disconnected).await;
}

#[tokio::test]
async fn pool_change_keeps_session_port_removal_disconnects() {
    let base = 27410;
    let mut a = Eng::start(settings("OE2WAO", 3, base, base + 1));
    let mut b = Eng::start(settings("OE5DXL", 0, base + 1, base));
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    let (sb, _, remote) = b.wait_opened().await;
    assert_eq!(remote, "OE2WAO-3");
    a.wait_state(sa, LinkState::Connected).await;
    // Pool auf {0}: OE2WAO-3 ist nicht mehr im Pool, der Port bleibt
    // zugeordnet – die Sitzung läuft weiter.
    let mut s = settings("OE2WAO", 3, base, base + 1);
    s.calls[0].profiles.truncate(1);
    s.calls[0].profiles[0].ssids = vec![0];
    assert_eq!(a.cmd(Command::ApplySettings(s.clone())), CommandReply::None);
    a.send(sa, "noch da\n");
    assert_eq!(b.recv_text(sb, 8).await, "noch da\n");
    // Port abgehakt: jetzt wird getrennt.
    s.calls[0].profiles[0].ports = vec![];
    assert_eq!(a.cmd(Command::ApplySettings(s)), CommandReply::None);
    a.until("Hinweis", |e| {
        matches!(e, Event::Monitor(m) if m.text
            == "Rufzeichen OE2WAO-3 auf Port test nicht mehr zugeordnet – Verbindung wird getrennt")
    })
    .await;
    a.wait_state(sa, LinkState::Disconnected).await;
    b.wait_state(sb, LinkState::Disconnected).await;
}

#[tokio::test]
async fn held_back_cp1252_tail_is_flushed_by_timer() {
    let peer = Peer::bind(27391, 27390).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27390, 27391));
    b.wait_up().await;
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    let (sb, _, _) = b.wait_opened().await;
    peer.recv().await; // UA
    let i = |ns, info: &[u8]| {
        let mut f = peer_frame(
            Control::I {
                ns,
                nr: 0,
                p: false,
            },
            vec![],
        );
        f.info = info.to_vec();
        f
    };
    // UTF-8 „ü“ über zwei Frames geteilt
    let all = "Grüße\r".as_bytes();
    peer.send(&i(0, &all[..3])).await;
    peer.send(&i(1, &all[3..])).await;
    let mut text = String::new();
    b.until("Text", |e| {
        if let Event::SessionData { id, text: t, .. } = e {
            if *id == sb {
                text.push_str(t);
            }
        }
        text.ends_with('\n')
    })
    .await;
    assert_eq!(text, "Grüße\n");
    // 1252-ä am Blockende: kommt nach kurzer Wartezeit trotzdem an
    peer.send(&i(2, b"Bl\xe4")).await;
    let mut text = String::new();
    b.until("ä", |e| {
        if let Event::SessionData { id, text: t, .. } = e {
            if *id == sb {
                text.push_str(t);
            }
        }
        text == "Blä"
    })
    .await;
}

#[tokio::test]
async fn held_back_rest_is_emitted_before_close() {
    let peer = Peer::bind(27401, 27400).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27400, 27401));
    b.wait_up().await;
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    let (sb, _, _) = b.wait_opened().await;
    peer.recv().await; // UA
    let mut f = peer_frame(
        Control::I {
            ns: 0,
            nr: 0,
            p: false,
        },
        vec![],
    );
    f.info = b"Bl\xe4".to_vec();
    peer.send(&f).await;
    peer.send(&peer_frame(Control::DISC { p: true }, vec![]))
        .await;
    let ev = b
        .until("getrennt", |e| {
            matches!(e, Event::SessionState { id, state: LinkState::Disconnected, .. } if *id == sb)
        })
        .await;
    let text: String = ev
        .iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sb => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Blä", "Rest vor dem Trennen ausgegeben");
}

#[tokio::test]
async fn node_connect_messages_update_hops() {
    // B spielt einen Knoten, der weiterverbindet und später zurückmeldet.
    // Knoten sprechen keinen hamterm-Modus: sonst käme der Text je nach
    // Zeitablauf als Chat-Block statt als Knotentext.
    let (mut a, b, sa, sb) = connected_pair_no_mode(27500).await;
    b.send(sb, "link setup (14)...\n*** connected to OE2XZR-8\n");
    a.until(
        "Weiterverbindung",
        |e| matches!(e, Event::SessionHops { id, hops } if *id == sa && hops == &["OE2XZR-8"]),
    )
    .await;
    b.send(sb, "\n*** reconnected to OE5DXL\n=>");
    a.until(
        "zurück",
        |e| matches!(e, Event::SessionHops { id, hops } if *id == sa && hops.is_empty()),
    )
    .await;
}

// --- Journal-Kanal (verlustfrei, fürs Verbindungsprotokoll) ---

/// Liest den Journal-Kanal, bis `pred` erfüllt ist; liefert alle
/// Ereignisse bis einschließlich diesem. Wartet asynchron (kurze Pausen statt
/// blockierendem `recv_timeout`), damit die Engine im selben Laufzeit-Thread
/// weiterarbeitet.
async fn journal_until(
    j: &std::sync::mpsc::Receiver<hamterm_app::journal::JournalMsg>,
    what: &str,
    mut pred: impl FnMut(&Event) -> bool,
) -> Vec<Event> {
    use std::sync::mpsc::TryRecvError;
    let end = std::time::Instant::now() + WAIT;
    let mut seen = Vec::new();
    loop {
        match j.try_recv() {
            Ok(
                hamterm_app::journal::JournalMsg::Flush(_)
                | hamterm_app::journal::JournalMsg::Reset(_),
            ) => {}
            Ok(hamterm_app::journal::JournalMsg::Event(e)) => {
                let hit = pred(&e);
                seen.push(e);
                if hit {
                    return seen;
                }
            }
            Err(TryRecvError::Empty) if std::time::Instant::now() < end => {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            Err(_) => panic!("Journal: kein {what}; gesehen: {seen:#?}"),
        }
    }
}

fn is_state(e: &Event, sid: SessionId, st: LinkState) -> bool {
    matches!(e, Event::SessionState { id, state, .. } if *id == sid && *state == st)
}

fn pos(ev: &[Event], what: &str, f: impl Fn(&Event) -> bool) -> usize {
    ev.iter()
        .position(f)
        .unwrap_or_else(|| panic!("{what} fehlt: {ev:#?}"))
}

#[tokio::test]
async fn journal_channel_gets_lifecycle_without_monitor() {
    let (a, mut b, sa, sb, j) = connected_pair_journal(27510).await;
    a.send(sa, "Hallo\n");
    assert_eq!(b.recv_text(sb, 6).await, "Hallo\n");
    a.cmd(Command::Disconnect { session: sa });
    let ev = journal_until(&j, "Disconnected", |e| {
        is_state(e, sa, LinkState::Disconnected)
    })
    .await;
    assert!(
        matches!(&ev[0], Event::SessionOpened { id, port_name, .. } if *id == sa && port_name == "test"),
        "{ev:#?}"
    );
    let connected = pos(&ev, "Connected", |e| is_state(e, sa, LinkState::Connected));
    let disc = ev.len() - 1;
    assert!(
        ev[connected..disc]
            .iter()
            .any(|e| matches!(e, Event::SessionStats { id, .. } if *id == sa)),
        "SessionStats zwischen Connected und Disconnected: {ev:#?}"
    );
    assert!(
        ev.iter().all(|e| matches!(
            e,
            Event::SessionOpened { .. }
                | Event::SessionState { .. }
                | Event::SessionStats { .. }
                | Event::SessionHops { .. }
        )),
        "nur Lebenszyklus-Ereignisse: {ev:#?}"
    );
}

#[tokio::test]
async fn journal_channel_survives_broadcast_lag() {
    let peer = Peer::bind(27521, 27520).await;
    let (tx, j) = std::sync::mpsc::channel();
    let h = start_with_journal(settings("OE5DXL", 0, 27520, 27521), tx);
    let rx = h.subscribe();
    let mut b = Eng { h, rx };
    b.wait_up().await;
    // Ab hier wird der Broadcast-Empfänger nicht mehr gelesen.
    peer.send(&peer_frame(Control::SABM { p: true }, vec![]))
        .await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    // Kennzeile abholen, damit sie unten nicht als Antwort auf DISC gilt.
    assert!(matches!(peer.recv().await.control, Control::I { .. }));
    // Je Datagramm ein Debug-Eintrag im Monitor: etwa das Dreifache der
    // Kapazität des Broadcast-Kanals (4096), damit auch bei verworfenen
    // Datagrammen (voller Empfangspuffer) sicher genug ankommen.
    for i in 0..12_000 {
        peer.sock
            .send(&[0x13, 0x37, 0xde, 0xad, 0xbe, 0xef, 0x00])
            .await
            .unwrap();
        if i % 100 == 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    // Das DISC kann im vollen Empfangspuffer verloren gehen: wiederholen,
    // bis die Antwort kommt (UA; DM, falls die UA verloren ging und das
    // erste DISC doch ankam).
    let mut answered = false;
    for _ in 0..20 {
        peer.send(&peer_frame(Control::DISC { p: true }, vec![]))
            .await;
        let mut buf = [0u8; 2048];
        if let Ok(Ok(n)) = timeout(Duration::from_millis(500), peer.sock.recv(&mut buf)).await {
            let f = Frame::decode(&axudp::decode(&buf[..n]).unwrap()).unwrap();
            // Die unquittierte Kennzeile wird wiederholt oder nach T1 mit RR
            // nachgefragt (langsamer Rechner): keine Antwort auf DISC.
            if matches!(f.control, Control::I { .. } | Control::RR { .. }) {
                continue;
            }
            assert!(
                matches!(f.control, Control::UA { .. } | Control::DM { .. }),
                "{f:?}"
            );
            answered = true;
            break;
        }
    }
    assert!(answered, "keine Antwort auf DISC");
    let ev = journal_until(&j, "Disconnected", |e| {
        matches!(
            e,
            Event::SessionState {
                state: LinkState::Disconnected,
                ..
            }
        )
    })
    .await;
    let Event::SessionOpened { id, incoming, .. } = &ev[0] else {
        panic!("SessionOpened zuerst erwartet: {ev:#?}");
    };
    assert!(*incoming);
    let opened = *id;
    pos(&ev, "Connected", |e| {
        is_state(e, opened, LinkState::Connected)
    });
    assert!(is_state(&ev[ev.len() - 1], opened, LinkState::Disconnected));
    // Voraussetzung des Tests: Der Broadcast-Empfänger hat Ereignisse verpasst.
    assert!(
        matches!(
            b.rx.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_))
        ),
        "Broadcast-Empfänger sollte nachhinken"
    );
}

#[tokio::test]
async fn disconnect_all_sends_shutting_down_first() {
    let (a, mut b, sa, sb, j) = connected_pair_journal(27530).await;
    a.cmd(Command::DisconnectAll);
    let ev = journal_until(&j, "Disconnected", |e| {
        is_state(e, sa, LinkState::Disconnected)
    })
    .await;
    let shut = pos(&ev, "ShuttingDown", |e| matches!(e, Event::ShuttingDown));
    let disc = pos(&ev, "Disconnecting", |e| {
        is_state(e, sa, LinkState::Disconnecting) || is_state(e, sa, LinkState::Disconnected)
    });
    assert!(shut < disc, "ShuttingDown vor dem Trennen: {ev:#?}");
    b.wait_state(sb, LinkState::Disconnected).await;
}

// --- Eingehende Verbindungen (Phase 2b) ---

/// Verzeichnis ohne bekannte Stationen.
struct NoStations;

impl Directory for NoStations {
    fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
        Ok(None)
    }

    fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
        Ok(None)
    }
}

#[tokio::test]
async fn settings_change_applies_to_next_sabm() {
    let peer = Peer::bind(27541, 27540).await;
    let mut s = settings("OE5DXL", 0, 27540, 27541);
    s.incoming.accept = AcceptMode::All;
    let h = start_with(
        s.clone(),
        EngineOptions {
            journal: None,
            directory: Some(Box::new(NoStations)),
            credentials: None,
            transfer_timeout_ms: None,
            aprs: None,
        },
    );
    let rx = h.subscribe();
    let mut b = Eng { h, rx };
    b.wait_up().await;
    peer.send(&from("DL1ABC", Control::SABM { p: true }, &[]))
        .await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    let greet = peer.recv().await;
    assert!(matches!(greet.control, Control::I { .. }));
    let info = String::from_utf8_lossy(&greet.info);
    assert!(info.starts_with("[hamterm-"), "{info:?}");
    assert!(
        info.contains("\rHello DL1ABC, welcome to OE5DXL-3"),
        "{info:?}"
    );
    b.until("Greeting", |e| {
        matches!(e, Event::Greeting { reply: false, .. })
    })
    .await;

    s.incoming.accept = AcceptMode::None;
    b.cmd(Command::ApplySettings(s));
    peer.send(&from("DL2ABC", Control::SABM { p: true }, &[]))
        .await;
    let f = peer.recv().await;
    assert_eq!(f.control, Control::DM { f: true });
    assert_eq!(f.addr.dest, cs("DL2ABC"));
    b.until(
        "IncomingRejected",
        |e| matches!(e, Event::IncomingRejected { remote, .. } if remote == "DL2ABC"),
    )
    .await;
}

// --- hamterm-Gegenstellen: Kennzeile, Stationsdaten (Phase 2b) ---

/// Verzeichnis, das Übernahmen nur zählt.
struct CountingDir(Arc<AtomicUsize>);

impl Directory for CountingDir {
    fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
        Ok(None)
    }

    fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
        Ok(None)
    }

    fn merge_peer_info(&self, call: &str, _info: &PeerInfo) -> Result<MergeOutcome, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(MergeOutcome {
            call: call.into(),
            created: false,
            changed: vec![],
        })
    }
}

/// I-Frame des Gegenparts an die Engine (Adressen aus deren SABM).
fn i_to(sabm: &Frame, ns: u8, info: &[u8]) -> Frame {
    let mut f = answer(
        sabm,
        Control::I {
            ns,
            nr: 0,
            p: false,
        },
    );
    f.addr.command = true;
    f.pid = Some(0xF0);
    f.info = info.to_vec();
    f
}

/// Alle Frames, die der Gegenpart innerhalb von `d` empfängt.
async fn frames_for(peer: &Peer, d: Duration) -> Vec<Frame> {
    let mut v = Vec::new();
    let end = tokio::time::Instant::now() + d;
    let mut buf = [0u8; 2048];
    while let Ok(Ok(n)) = tokio::time::timeout_at(end, peer.sock.recv(&mut buf)).await {
        v.push(Frame::decode(&axudp::decode(&buf[..n]).unwrap()).unwrap());
    }
    v
}

/// Empfängt Frames, bis ein I-Frame `needle` enthält; liefert dessen Text.
async fn recv_i_containing(peer: &Peer, needle: &str) -> String {
    loop {
        let f = peer.recv().await;
        let info = String::from_utf8_lossy(&f.info).into_owned();
        if matches!(f.control, Control::I { .. }) && info.contains(needle) {
            return info;
        }
    }
}

fn i_with<'a>(frames: &'a [Frame], needle: &str) -> Vec<&'a Frame> {
    frames
        .iter()
        .filter(|f| {
            matches!(f.control, Control::I { .. })
                && String::from_utf8_lossy(&f.info).contains(needle)
        })
        .collect()
}

fn data_contains(ev: &[Event], needle: &str) -> bool {
    ev.iter()
        .any(|e| matches!(e, Event::SessionData { text, .. } if text.contains(needle)))
}

fn is_debug(e: &Event, needle: &str) -> bool {
    matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains(needle))
}

/// A (OE2WAO-1, ohne oder mit Verzeichnis) verbindet zum Gegenpart
/// OE5DXL; liefert Sitzung und SABM (für die Adressen der Antworten).
async fn outgoing_to_peer(
    base: u16,
    dir: Option<Box<dyn Directory>>,
) -> (Eng, Peer, SessionId, Frame) {
    let peer = Peer::bind(base + 1, base).await;
    let s = settings("OE2WAO", 1, base, base + 1);
    let mut a = match dir {
        Some(d) => Eng::with_directory(s, d),
        None => Eng::start(s),
    };
    a.wait_up().await;
    let sa = a.connect("OE5DXL");
    let sabm = peer.recv().await;
    assert!(matches!(sabm.control, Control::SABM { .. }));
    peer.send(&answer(&sabm, Control::UA { f: true })).await;
    a.wait_state(sa, LinkState::Connected).await;
    (a, peer, sa, sabm)
}

fn is_detected(e: &Event, sid: SessionId) -> bool {
    matches!(e, Event::PeerDetected { id, .. } if *id == sid)
}

fn is_result(e: &Event, sid: SessionId) -> bool {
    matches!(e, Event::PeerInfoResult { id, .. } if *id == sid)
}

#[tokio::test]
async fn two_hamterms_detect_each_other_and_fetch_info() {
    let mut sa_cfg = settings("OE2WAO", 0, 27600, 27601);
    sa_cfg.calls[0].name = "Mike".into();
    sa_cfg.calls[0].qth = "Salzburg".into();
    let mut sb_cfg = settings("OE5DXL", 0, 27601, 27600);
    sb_cfg.calls[0].name = "Rudi".into();
    sb_cfg.calls[0].locator = "JN78SH".into();
    let mut a = Eng::start(sa_cfg);
    let mut b = Eng::with_directory(sb_cfg, Box::new(Store::open_memory().unwrap()));
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    let ev_a = a.until("PeerDetected A", |e| is_detected(e, sa)).await;
    assert_eq!(
        ev_a.last(),
        Some(&Event::PeerDetected {
            id: sa,
            call: "OE5DXL".into(),
            version: Some(VERSION.into()),
        })
    );
    let ev_b = b
        .until("PeerDetected B", |e| {
            matches!(e, Event::PeerDetected { .. })
        })
        .await;
    let Some(Event::PeerDetected {
        id: sb,
        call,
        version,
    }) = ev_b.last().cloned()
    else {
        unreachable!()
    };
    assert_eq!(call, "OE2WAO");
    assert_eq!(version.as_deref(), Some(VERSION));
    assert!(ev_b.iter().any(|e| matches!(e, Event::Greeting { .. })));

    assert_eq!(
        b.cmd(Command::FetchPeerInfo { session: sb }),
        CommandReply::None
    );
    let ev = b.until("PeerInfoResult", |e| is_result(e, sb)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerInfoResult {
            id: sb,
            call: "OE2WAO".into(),
            outcome: PeerInfoOutcome::Merged {
                entry: "OE2WAO".into(),
                created: true,
                changed: vec!["name".into(), "qth".into()],
            },
        })
    );
    let mut all_b = ev_b;
    all_b.extend(ev);
    // Zweite Anfrage sofort danach: B lehnt selbst ab (Wartesperre), statt
    // still ins Antwort-Limit von A zu laufen.
    let err =
        b.h.command(Command::FetchPeerInfo { session: sb })
            .unwrap_err();
    assert!(err.contains("bitte noch"), "{err}");
    let mut all_a = ev_a;
    all_a.extend(a.collect_for(Duration::from_millis(300)).await);
    all_b.extend(b.collect_for(Duration::from_millis(300)).await);
    assert_eq!(
        all_b.iter().filter(|e| is_result(e, sb)).count(),
        1,
        "kein zweites Ergebnis"
    );
    assert!(!data_contains(&all_a, "[hamterm"), "{all_a:#?}");
    assert!(!data_contains(&all_b, "[hamterm"), "{all_b:#?}");
}

#[tokio::test]
async fn outgoing_without_sid_sends_no_sid() {
    let (mut a, peer, sa, sabm) = outgoing_to_peer(27610, None).await;
    peer.send(&i_to(&sabm, 0, b"Welcome\r")).await;
    assert_eq!(a.recv_text(sa, 8).await, "Welcome\n");
    let frames = frames_for(&peer, Duration::from_secs(1)).await;
    assert!(i_with(&frames, "[hamterm").is_empty(), "{frames:?}");
}

#[tokio::test]
async fn outgoing_answers_sid_once() {
    let (mut a, peer, sa, sabm) = outgoing_to_peer(27620, None).await;
    peer.send(&i_to(&sabm, 0, b"[hamterm-9.9.9]\r")).await;
    peer.send(&i_to(&sabm, 1, b"[hamterm-9.9.9]\r")).await;
    let frames = frames_for(&peer, Duration::from_secs(1)).await;
    let sids = i_with(&frames, "[hamterm");
    assert_eq!(sids.len(), 1, "{frames:?}");
    assert_eq!(
        String::from_utf8_lossy(&sids[0].info),
        format!("{}\r", sid_line(true))
    );
    let ev = a.collect_for(Duration::from_millis(200)).await;
    let detected: Vec<&Event> = ev.iter().filter(|e| is_detected(e, sa)).collect();
    assert_eq!(
        detected,
        vec![&Event::PeerDetected {
            id: sa,
            call: "OE5DXL".into(),
            version: Some("9.9.9".into()),
        }]
    );
    assert!(!data_contains(&ev, "[hamterm"));
}

#[tokio::test]
async fn info_request_from_unrecognised_peer_is_ignored() {
    let (mut a, peer, _sa, sabm) = outgoing_to_peer(27630, None).await;
    peer.send(&i_to(&sabm, 0, b"[hamterm:info?]\r")).await;
    let frames = frames_for(&peer, Duration::from_secs(1)).await;
    assert!(i_with(&frames, "[hamterm").is_empty(), "{frames:?}");
    let ev = a.collect_for(Duration::from_millis(200)).await;
    assert!(
        ev.iter().any(|e| is_debug(e, "nicht als hamterm erkannt")),
        "{ev:#?}"
    );
    assert!(!data_contains(&ev, "[hamterm"));
}

#[tokio::test]
async fn reply_without_request_is_ignored() {
    let merges = Arc::new(AtomicUsize::new(0));
    let (mut a, peer, sa, sabm) =
        outgoing_to_peer(27640, Some(Box::new(CountingDir(merges.clone())))).await;
    peer.send(&i_to(&sabm, 0, b"[hamterm-9.9.9]\r")).await;
    a.until("PeerDetected", |e| is_detected(e, sa)).await;
    peer.send(&i_to(&sabm, 1, br#"[hamterm:info T {"name":"X"}]"#))
        .await;
    peer.send(&i_to(&sabm, 2, b"\r")).await;
    let mut ev = a
        .until("Debug ohne Anfrage", |e| is_debug(e, "ohne Anfrage"))
        .await;
    ev.extend(a.collect_for(Duration::from_millis(300)).await);
    assert!(!ev.iter().any(|e| is_result(e, sa)), "{ev:#?}");
    assert!(!data_contains(&ev, "hamterm"));
    assert_eq!(merges.load(Ordering::SeqCst), 0, "Verzeichnis unberührt");
}

#[tokio::test]
async fn hops_change_clears_detection() {
    let (mut a, peer, sa, sabm) = outgoing_to_peer(27650, None).await;
    peer.send(&i_to(&sabm, 0, b"[hamterm-9.9.9]\r")).await;
    a.until("PeerDetected", |e| is_detected(e, sa)).await;
    peer.send(&i_to(&sabm, 1, b"*** reconnected to OE2XZR\r"))
        .await;
    let ev = a.until("Erkennung erloschen", |e| is_detected(e, sa)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerDetected {
            id: sa,
            call: "OE5DXL".into(),
            version: None,
        })
    );
    let err =
        a.h.command(Command::FetchPeerInfo { session: sa })
            .unwrap_err();
    assert!(err.contains("nicht als hamterm erkannt"), "{err}");
}

#[tokio::test]
async fn control_line_split_over_frames() {
    let (mut a, peer, sa, sabm) =
        outgoing_to_peer(27660, Some(Box::new(Store::open_memory().unwrap()))).await;
    peer.send(&i_to(&sabm, 0, b"[hamterm-9.9.9]\r")).await;
    a.until("PeerDetected", |e| is_detected(e, sa)).await;
    recv_i_containing(&peer, "[hamterm-").await;
    assert_eq!(
        a.cmd(Command::FetchPeerInfo { session: sa }),
        CommandReply::None
    );
    // Zweite Anfrage, solange die erste offen ist: Fehler.
    let err =
        a.h.command(Command::FetchPeerInfo { session: sa })
            .unwrap_err();
    assert!(err.contains("läuft bereits"), "{err}");
    let req = recv_i_containing(&peer, "[hamterm:info?]").await;
    assert_eq!(req, "[hamterm:info?]\r");
    let reply = br#"[hamterm:info T {"name":"Rudi"}]"#;
    peer.send(&i_to(&sabm, 1, &reply[..5])).await;
    peer.send(&i_to(&sabm, 2, &reply[5..20])).await;
    peer.send(&i_to(&sabm, 3, &[&reply[20..], &b"\rHallo\r"[..]].concat()))
        .await;
    let mut ev = a.until("PeerInfoResult", |e| is_result(e, sa)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerInfoResult {
            id: sa,
            call: "OE5DXL".into(),
            outcome: PeerInfoOutcome::Merged {
                entry: "OE5DXL".into(),
                created: true,
                changed: vec!["name".into()],
            },
        })
    );
    ev.extend(a.collect_for(Duration::from_millis(300)).await);
    let text: String = ev
        .iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sa => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "Hallo\n");
}

#[tokio::test]
async fn peer_behind_node_detected_and_lost_on_reconnect() {
    let (mut a, peer, sa, sabm) = outgoing_to_peer(27670, None).await;
    // Meldung des Knotens und Kennzeile des Ziels im selben Paket.
    peer.send(&i_to(
        &sabm,
        0,
        b"*** connected to OE9ABC\r[hamterm-9.9.9]\r",
    ))
    .await;
    let ev = a.until("PeerDetected", |e| is_detected(e, sa)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerDetected {
            id: sa,
            call: "OE9ABC".into(),
            version: Some("9.9.9".into()),
        })
    );
    let frames = frames_for(&peer, Duration::from_secs(1)).await;
    let sids = i_with(&frames, "[hamterm-");
    assert_eq!(sids.len(), 1, "eigene Kennzeile genau einmal: {frames:?}");
    peer.send(&i_to(&sabm, 1, b"*** reconnected to OE5DXL\r"))
        .await;
    let ev = a.until("Erkennung erloschen", |e| is_detected(e, sa)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerDetected {
            id: sa,
            call: "OE9ABC".into(),
            version: None,
        })
    );
}

#[tokio::test]
async fn incoming_caller_sid_is_not_answered_twice() {
    let peer = Peer::bind(27681, 27680).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27680, 27681));
    b.wait_up().await;
    peer.send(&from("DL1ABC", Control::SABM { p: true }, &[]))
        .await;
    let (sb, _, _) = b.wait_opened().await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    let greet = recv_i_containing(&peer, "[hamterm-").await;
    assert!(greet.starts_with(&sid_line(true)), "{greet:?}");
    peer.send(&from(
        "DL1ABC",
        Control::I {
            ns: 0,
            nr: 1,
            p: false,
        },
        b"[hamterm-9.9.9]\r",
    ))
    .await;
    let ev = b.until("PeerDetected", |e| is_detected(e, sb)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::PeerDetected {
            id: sb,
            call: "DL1ABC".into(),
            version: Some("9.9.9".into()),
        })
    );
    let frames = frames_for(&peer, Duration::from_secs(1)).await;
    assert!(i_with(&frames, "[hamterm-").is_empty(), "{frames:?}");
}

#[tokio::test]
async fn set_restoring_via_handle_counts_sessions_and_blocks_connect() {
    let (a, _b, _sa, _sb) = connected_pair(27700).await;
    assert_eq!(
        a.cmd(Command::SetRestoring(true)),
        CommandReply::Sessions(1)
    );
    let r = a.h.command(Command::Connect {
        port: PortId(1),
        profile: 1,
        remote: "OE1ABC".into(),
        via: vec![],
    });
    assert_eq!(r, Err("Einspielen läuft".to_string()));
    assert_eq!(
        a.cmd(Command::SetRestoring(false)),
        CommandReply::Sessions(1)
    );
}

// --- //COMP (Phase 4a) ---

fn is_comp(e: &Event, sid: SessionId, want_on: bool) -> bool {
    matches!(e, Event::Compression { id, on, .. } if *id == sid && *on == want_on)
}

fn comp_events(ev: &[Event]) -> Vec<&Event> {
    ev.iter()
        .filter(|e| matches!(e, Event::Compression { .. }))
        .collect()
}

fn session_text(ev: &[Event], sid: SessionId) -> String {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionData { id, text, .. } if *id == sid => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Gesendete I-Frames (Monitor) in `ev`.
fn tx_iframes(ev: &[Event]) -> Vec<&MonitorEntry> {
    monitor(ev)
        .into_iter()
        .filter(|m| is_frame(m, Dir::Tx, "I"))
        .collect()
}

fn comp_text() -> String {
    "de OE2WAO: Test der Kompression mit etwas laengerem Text.\n".repeat(12)
}

/// Schaltet //COMP über A ein und wartet, bis beide Seiten es melden.
async fn comp_on_pair(a: &mut Eng, b: &mut Eng, sa: SessionId, sb: SessionId) {
    assert_eq!(
        a.cmd(Command::SetCompression {
            session: sa,
            on: true
        }),
        CommandReply::None
    );
    let ev = a.until("Compression A", |e| is_comp(e, sa, true)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::Compression {
            id: sa,
            on: true,
            by_peer: false
        })
    );
    let ev = b.until("Compression B", |e| is_comp(e, sb, true)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::Compression {
            id: sb,
            on: true,
            by_peer: true
        })
    );
    assert!(
        session_text(&ev, sb).contains("//COMP 1\n"),
        "Zeile bleibt Text: {ev:#?}"
    );
}

#[tokio::test]
async fn comp_on_packs_iframes_both_ways() {
    let (mut a, mut b, sa, sb) = connected_pair_no_mode(27720).await;
    comp_on_pair(&mut a, &mut b, sa, sb).await;

    // A → B: Text kommt an, auf der Leitung gepackt.
    let t = comp_text();
    let first = a.send(sa, "kurz\n");
    a.until(
        "Delivered kurz",
        |e| matches!(e, Event::Delivered { send, .. } if *send == first),
    )
    .await;
    let n = a.send(sa, &t);
    assert!(
        n > first + 2,
        "mehrere Link-Sendungen erwartet ({first} → {n})"
    );
    assert_eq!(
        b.recv_text(sb, "kurz\n".len() + t.len()).await,
        format!("kurz\n{t}")
    );
    let mut ev = a
        .until(
            "Delivered lang",
            |e| matches!(e, Event::Delivered { send, .. } if *send == n),
        )
        .await;
    ev.extend(a.collect_for(Duration::from_millis(500)).await);
    // Nur die Stücke dieser Sendung: Die Antwort mit der Kennzeile kann erst
    // nach „kurz“ hinausgehen und meldet dann ihre eigene Zustellung.
    let pieces = t.len().div_ceil(255) as u64;
    let delivered: Vec<u64> = ev
        .iter()
        .filter_map(|e| match e {
            Event::Delivered { id, send } if *id == sa && *send > n - pieces => Some(*send),
            _ => None,
        })
        .collect();
    assert_eq!(delivered, vec![n], "genau ein Delivered je Send");
    let tx = tx_iframes(&ev);
    assert!(!tx.is_empty());
    assert!(
        tx.iter().all(|m| !m.text.contains("Kompression")),
        "I-Frames gepackt: {tx:#?}"
    );
    let wire: usize = tx.iter().map(|m| m.raw.len()).sum();
    assert!(wire < t.len(), "gepackt kürzer: {wire} ≥ {}", t.len());

    // B → A ebenso.
    let m = b.send(sb, &t);
    assert_eq!(a.recv_text(sa, t.len()).await, t);
    let ev = b
        .until(
            "Delivered B",
            |e| matches!(e, Event::Delivered { send, .. } if *send == m),
        )
        .await;
    let tx = tx_iframes(&ev);
    assert!(!tx.is_empty());
    assert!(tx.iter().all(|m| !m.text.contains("Kompression")));
}

#[tokio::test]
async fn typed_comp_off_line_switches_both_sides_off() {
    let (mut a, mut b, sa, sb) = connected_pair_no_mode(27730).await;
    comp_on_pair(&mut a, &mut b, sa, sb).await;
    let n = b.send(sb, "  //comp off \n");
    let ev = b
        .until("Compression B aus", |e| is_comp(e, sb, false))
        .await;
    assert_eq!(
        ev.last(),
        Some(&Event::Compression {
            id: sb,
            on: false,
            by_peer: false
        })
    );
    // Die Zeile ging noch gepackt hinaus.
    let tx = tx_iframes(&ev);
    assert!(tx.iter().all(|m| !m.text.contains("//COMP")), "{tx:#?}");
    let ev = a
        .until("Compression A aus", |e| is_comp(e, sa, false))
        .await;
    assert_eq!(
        ev.last(),
        Some(&Event::Compression {
            id: sa,
            on: false,
            by_peer: true
        })
    );
    let mut text = session_text(&ev, sa);
    b.until(
        "Delivered",
        |e| matches!(e, Event::Delivered { send, .. } if *send == n),
    )
    .await;
    // Danach ungepackt.
    let m = b.send(sb, "wieder ungepackt\n");
    let ev = b
        .until(
            "Delivered",
            |e| matches!(e, Event::Delivered { send, .. } if *send == m),
        )
        .await;
    assert!(tx_iframes(&ev)
        .iter()
        .any(|m| m.text.contains("wieder ungepackt")));
    text.push_str(&a.recv_text(sa, "wieder ungepackt\n".len()).await);
    assert_eq!(
        text.matches("//COMP 0").count(),
        1,
        "Zeile genau einmal gesendet: {text:?}"
    );
    assert!(text.ends_with("wieder ungepackt\n"), "{text:?}");
}

#[tokio::test]
async fn comp_on_but_peer_sends_plain_and_end_switches_off() {
    let peer = Peer::bind(27741, 27740).await;
    let mut b = Eng::start(settings("OE5DXL", 0, 27740, 27741));
    b.wait_up().await;
    peer.send(&from("DL1ABC", Control::SABM { p: true }, &[]))
        .await;
    let (sb, _, _) = b.wait_opened().await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    assert_eq!(
        b.cmd(Command::SetCompression {
            session: sb,
            on: true
        }),
        CommandReply::None
    );
    let line = recv_i_containing(&peer, "//COMP 1").await;
    assert_eq!(line, "//COMP 1\r", "Einschalten ungepackt");
    b.until("Compression an", |e| is_comp(e, sb, true)).await;
    // Gegenstelle schickt trotzdem ungepackt: unverändert anzeigen.
    let plain = "Hallo Welt, ungepackt!\r";
    peer.send(&from(
        "DL1ABC",
        Control::I {
            ns: 0,
            nr: 1,
            p: false,
        },
        plain.as_bytes(),
    ))
    .await;
    assert_eq!(
        b.recv_text(sb, plain.len()).await,
        "Hallo Welt, ungepackt!\n"
    );
    // Gepackt: entpackt anzeigen.
    peer.send(&from(
        "DL1ABC",
        Control::I {
            ns: 1,
            nr: 1,
            p: false,
        },
        &hamterm_app::transfer::huffman::compress(b"gepackt\r"),
    ))
    .await;
    assert_eq!(b.recv_text(sb, 8).await, "gepackt\n");
    peer.send(&from("DL1ABC", Control::DISC { p: true }, &[]))
        .await;
    let ev = b
        .until("getrennt", |e| {
            matches!(e, Event::SessionState { id, state: LinkState::Disconnected, .. } if *id == sb)
        })
        .await;
    assert_eq!(
        comp_events(&ev),
        vec![&Event::Compression {
            id: sb,
            on: false,
            by_peer: false
        }]
    );
}

#[tokio::test]
async fn connection_end_without_comp_reports_nothing() {
    let (mut a, mut b, sa, sb) = connected_pair(27750).await;
    a.cmd(Command::Disconnect { session: sa });
    let mut ev = a
        .until("A getrennt", |e| is_state(e, sa, LinkState::Disconnected))
        .await;
    ev.extend(
        b.until("B getrennt", |e| is_state(e, sb, LinkState::Disconnected))
            .await,
    );
    assert!(comp_events(&ev).is_empty(), "{ev:#?}");
}

#[tokio::test]
async fn comp_line_inside_multiline_text_switches_after_that_line() {
    let (mut a, mut b, sa, sb) = connected_pair_no_mode(27760).await;
    let t = "Hallo\n//COMP 1\nde OE2WAO: danach gepackt, danach gepackt, danach gepackt.\n";
    let n = a.send(sa, t);
    let ev = a.until("Compression A", |e| is_comp(e, sa, true)).await;
    assert_eq!(
        ev.last(),
        Some(&Event::Compression {
            id: sa,
            on: true,
            by_peer: false
        })
    );
    let mut ev = ev;
    ev.extend(
        a.until(
            "Delivered",
            |e| matches!(e, Event::Delivered { send, .. } if *send == n),
        )
        .await,
    );
    ev.extend(a.collect_for(Duration::from_millis(300)).await);
    let delivered: Vec<u64> = ev
        .iter()
        .filter_map(|e| match e {
            // n − 1 = Schaltzeile (verschluckt). Die Kennzeile (Antwort auf die
            // der Gegenstelle) liegt meist davor; kommt deren Kennzeile erst
            // nach dem Senden an (langsame CI), folgt sie mit n + 1.
            Event::Delivered { id, send } if *id == sa && *send + 1 >= n && *send <= n => {
                Some(*send)
            }
            _ => None,
        })
        .collect();
    assert_eq!(delivered, vec![n], "genau ein Delivered");
    // Bis zur Schaltzeile ungepackt, danach gepackt.
    let tx = tx_iframes(&ev);
    assert!(tx.iter().any(|m| m.text.contains("//COMP 1")), "{tx:#?}");
    assert!(tx.iter().all(|m| !m.text.contains("danach")), "{tx:#?}");
    let ev = b.until("Compression B", |e| is_comp(e, sb, true)).await;
    let mut got = session_text(&ev, sb);
    if got.len() < t.len() {
        got.push_str(&b.recv_text(sb, t.len() - got.len()).await);
    }
    assert_eq!(got, t);
}

/// Wartet, bis der Empfangstext der Sitzung `needle` enthält; liefert den Text.
async fn until_text(e: &mut Eng, id: SessionId, needle: &str) -> String {
    let mut text = String::new();
    e.until(needle, |ev| {
        if let Event::SessionData { id: i, text: t, .. } = ev {
            if *i == id {
                text.push_str(t);
            }
        }
        text.contains(needle)
    })
    .await;
    text
}

#[tokio::test]
async fn remote_commands_info_name_rt_quit() {
    let sa_cfg = settings("OE2WAO", 0, 27770, 27771);
    let mut sb_cfg = settings("OE5DXL", 0, 27771, 27770);
    sb_cfg.ui.lang = "de".into();
    sb_cfg.texts.info.text = "Info von %mycall% für %name%\n".into();
    sb_cfg.texts.bye.text = "Auf Wiederhören %name%!\n".into();
    let mut a = Eng::start(sa_cfg);
    let mut b = Eng::with_directory(sb_cfg, Box::new(Store::open_memory().unwrap()));
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    a.wait_state(sa, LinkState::Connected).await;
    a.send(sa, "//INFO\n");
    until_text(&mut a, sa, "Info von OE5DXL für OE2WAO").await;
    // //NAME trägt die Station ins Verzeichnis ein; danach kennt //INFO den Namen.
    a.send(sa, "//name Mike\n");
    until_text(&mut a, sa, "gespeichert: Mike").await;
    let ev = b
        .until("Name übernommen", |e| {
            matches!(e, Event::PeerInfoResult { .. })
        })
        .await;
    assert!(matches!(
        ev.last(),
        Some(Event::PeerInfoResult {
            outcome: PeerInfoOutcome::Merged { created: true, .. },
            ..
        })
    ));
    a.send(sa, "//INFO\n");
    until_text(&mut a, sa, "für Mike").await;
    // //RT: B antwortet „//E //RT <Kennung>“, A schickt per Echo „//RT <Kennung>“
    // zurück, B meldet die Umlaufzeit.
    a.send(sa, "//RT\n");
    let t = until_text(&mut a, sa, "Umlaufzeit OE5DXL <-> OE2WAO:").await;
    assert!(t.contains("//E //RT H"), "{t}");
    assert!(t.trim_end().ends_with(" s"), "{t}");
    // Eine fremde Kennung wird still verworfen.
    a.send(sa, "//RT FALSCH1\n");
    // //ACTIVITY: B hat noch nichts eingegeben.
    a.send(sa, "//ACT\n");
    until_text(&mut a, sa, "seit dem Programmstart noch keine Eingabe").await;
    // //MHEARD: B hat A gehört.
    a.send(sa, "//MH\n");
    let t = until_text(&mut a, sa, "Gehört bei OE5DXL").await;
    let t = if t.contains("OE2WAO ") {
        t
    } else {
        until_text(&mut a, sa, "OE2WAO ").await
    };
    assert!(t.contains("vor "), "{t}");
    a.send(sa, "//UPTIME\n");
    until_text(&mut a, sa, "diese Verbindung besteht seit").await;
    // //HELP: eine Zeile, die nicht mit „//“ beginnt; eine Befehlsliste ist kein Befehl.
    a.send(sa, "//HELP\n");
    let t = until_text(&mut a, sa, "//UPTIME").await;
    assert!(!t.lines().any(|l| l.trim_start().starts_with("//")), "{t}");
    a.send(sa, "//HELP  //INFO  //NEWS  //RT\n");
    let ev = a.collect_for(Duration::from_millis(1500)).await;
    assert!(
        !ev.iter().any(
            |e| matches!(e, Event::SessionData { text, .. } if text.contains("Fernsteuerbefehle"))
        ),
        "{ev:#?}"
    );
    a.send(sa, "//xyz\n");
    let t = until_text(&mut a, sa, "Unbekannter Befehl").await;
    assert!(t.contains("HELP"), "{t}");
    // Keine Antwortzeile beginnt mit „//“.
    assert!(!t.lines().any(|l| l.starts_with("//")), "{t}");
    a.send(sa, "//QUIT\n");
    until_text(&mut a, sa, "Auf Wiederhören Mike!").await;
    // Bei B heißt der Text „Automatische Antwort“, nicht „Begrüßung“.
    b.until("Abschied als Antwort", |e| {
        matches!(e, Event::Greeting { text, reply: true, .. } if text.contains("Auf Wiederhören"))
    })
    .await;
    a.wait_state(sa, LinkState::Disconnected).await;
}

#[tokio::test]
async fn remote_echo_returns_line_and_triggers_command_at_sender() {
    let mut sa_cfg = settings("OE2WAO", 0, 27776, 27777);
    sa_cfg.ui.lang = "de".into();
    let mut sb_cfg = settings("OE5DXL", 0, 27777, 27776);
    sb_cfg.ui.lang = "de".into();
    let mut a = Eng::start(sa_cfg);
    let mut b = Eng::start(sb_cfg);
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    let (sb, _, _) = b.wait_opened().await;
    a.wait_state(sa, LinkState::Connected).await;
    a.send(sa, "//e hallo\n");
    let t = until_text(&mut a, sa, "hallo").await;
    assert!(t.lines().any(|l| l == "hallo"), "{t}");
    // „//mh“ kommt am Zeilenanfang zurück und löst bei A die Antwort aus.
    a.send(sa, "//e //mh\n");
    let t = until_text(&mut a, sa, "//mh").await;
    assert!(t.lines().any(|l| l == "//mh"), "{t}");
    until_text(&mut b, sb, "Gehört bei OE2WAO").await;
    // Jedes Echo nimmt ein „//e“ weg: B bekommt „//mh“ zurück und antwortet.
    a.send(sa, "//e //e //mh\n");
    until_text(&mut a, sa, "Gehört bei OE5DXL").await;
    // Danach ist Ruhe.
    let ev = a.collect_for(Duration::from_millis(1500)).await;
    let n = ev
        .iter()
        .filter(|e| matches!(e, Event::RemoteCommand { .. }))
        .count();
    assert_eq!(n, 0, "{ev:#?}");
    // Die Kompression schaltet ein Echo nicht um.
    a.send(sa, "//e //COMP 1\n");
    let t = until_text(&mut a, sa, "//COMP 1").await;
    assert!(t.lines().any(|l| l == "> //COMP 1"), "{t}");
    // A hat angerufen: Freitext könnte dort ein Befehl für eine Mailbox sein
    // (fremde Zeile in einer gelesenen Mail) und kommt nur mit „> “ zurück.
    b.send(sb, "//e KILL 123\n");
    let t = until_text(&mut b, sb, "KILL 123").await;
    assert!(t.lines().any(|l| l == "> KILL 123"), "{t}");
    b.send(sb, "//e //time\n");
    let t = until_text(&mut b, sb, "//time").await;
    assert!(t.lines().any(|l| l == "//time"), "{t}");
}

#[tokio::test]
async fn remote_commands_can_be_switched_off() {
    let sa_cfg = settings("OE2WAO", 0, 27772, 27773);
    let mut sb_cfg = settings("OE5DXL", 0, 27773, 27772);
    sb_cfg.station.remote_commands = false;
    let mut a = Eng::start(sa_cfg);
    let mut b = Eng::start(sb_cfg);
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    a.wait_state(sa, LinkState::Connected).await;
    a.send(sa, "//VERSION\n");
    let ev = a.collect_for(Duration::from_millis(1500)).await;
    assert!(
        !ev.iter()
            .any(|e| matches!(e, Event::SessionData { text, .. } if text.contains("hamterm 0"))),
        "{ev:#?}"
    );
    let evb = b.collect_for(Duration::from_millis(100)).await;
    assert!(!evb.iter().any(|e| matches!(e, Event::RemoteCommand { .. })));
}

#[tokio::test]
async fn remote_rt_measures_round_trip_without_hamterm_mode() {
    let mut sa_cfg = settings("OE2WAO", 0, 27774, 27775);
    sa_cfg.advanced.hamterm_mode = false;
    let mut sb_cfg = settings("OE5DXL", 0, 27775, 27774);
    sb_cfg.advanced.hamterm_mode = false;
    sb_cfg.ui.lang = "en".into();
    let mut a = Eng::start(sa_cfg);
    let mut b = Eng::start(sb_cfg);
    a.wait_up().await;
    b.wait_up().await;
    let sa = a.connect("OE5DXL");
    a.wait_state(sa, LinkState::Connected).await;
    a.send(sa, "//rtt\n");
    // Über Windows-1252: nur Zeichen, die der Zeichensatz kennt.
    let t = until_text(&mut a, sa, "Round trip time OE5DXL <-> OE2WAO:").await;
    assert!(t.contains("//E //RT H"), "{t}");
}

#[tokio::test]
async fn raw_tap_delivers_exact_bytes() {
    let (mut a, b, sa, sb) = connected_pair_no_mode(28100).await;
    let raw_of = |ev: &[Event]| -> Vec<u8> {
        ev.iter()
            .filter_map(|e| match e {
                Event::SessionRaw { id, data } if *id == sa => Some(data.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    };
    // Ohne Abgriff kein SessionRaw, SessionData kommt.
    b.cmd(Command::SendRaw {
        session: sb,
        data: b"x\r".to_vec(),
    });
    let ev = a
        .until(
            "SessionData ohne Abgriff",
            |e| matches!(e, Event::SessionData { id, .. } if *id == sa),
        )
        .await;
    assert!(raw_of(&ev).is_empty());
    // Mit Abgriff genau die gesendeten Bytes, SessionData bleibt.
    assert!(matches!(
        a.cmd(Command::RawTap {
            session: sa,
            on: true
        }),
        CommandReply::None
    ));
    let payload = b"a\xfc\x1a\rb".to_vec();
    b.cmd(Command::SendRaw {
        session: sb,
        data: payload.clone(),
    });
    let mut got = Vec::new();
    let mut data_seen = false;
    a.until("SessionRaw", |e| {
        match e {
            Event::SessionRaw { id, data } if *id == sa => got.extend_from_slice(data),
            Event::SessionData { id, .. } if *id == sa => data_seen = true,
            _ => {}
        }
        got.len() >= payload.len()
    })
    .await;
    assert_eq!(got, payload);
    let rest = a.collect_for(Duration::from_millis(300)).await;
    assert!(raw_of(&rest).is_empty());
    assert!(data_seen || rest.iter().any(|e| matches!(e, Event::SessionData { .. })));
    // Wieder aus: nichts mehr.
    a.cmd(Command::RawTap {
        session: sa,
        on: false,
    });
    b.cmd(Command::SendRaw {
        session: sb,
        data: b"z\r".to_vec(),
    });
    let ev = a
        .until(
            "SessionData nach Abgriff",
            |e| matches!(e, Event::SessionData { id, .. } if *id == sa),
        )
        .await;
    assert!(raw_of(&ev).is_empty());
}

// --- mehrere Rufzeichen: Werte des angerufenen Rufzeichens ---

/// Einstellungen mit OE2WAO (Name Mike, SSIDs 0–4) und OE2XKL (Name Klub, SSID 0)
/// auf Port 1.
fn two_call_settings(local_port: u16, remote_port: u16) -> Settings {
    let mut s = settings("OE2WAO", 0, local_port, remote_port);
    s.incoming.accept = AcceptMode::All;
    s.calls[0].name = "Mike".into();
    s.calls[0].profiles[0].ssids = (0..=4).collect();
    let mut club = s.calls[0].clone();
    club.call = "OE2XKL".into();
    club.name = "Klub".into();
    club.profiles[0].id = s.calls[0].profiles[0].id + 1;
    club.profiles[0].ssids = vec![0];
    s.calls.push(club);
    s
}

fn sabm_to(dest: &str, src: &str) -> Frame {
    let mut f = from(src, Control::SABM { p: true }, &[]);
    f.addr.dest = cs(dest);
    f
}

#[tokio::test]
async fn ctext_uses_called_calls_values() {
    let peer = Peer::bind(27551, 27550).await;
    let mut s = two_call_settings(27550, 27551);
    s.texts.ctext_unknown.enabled = true;
    s.texts.ctext_unknown.text = "%mycall% %myname%".into();
    let h = start_with(
        s,
        EngineOptions {
            journal: None,
            directory: Some(Box::new(NoStations)),
            credentials: None,
            transfer_timeout_ms: None,
            aprs: None,
        },
    );
    let rx = h.subscribe();
    let mut b = Eng { h, rx };
    b.wait_up().await;
    peer.send(&sabm_to("OE2XKL", "DL1ABC")).await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    let info = recv_i_containing(&peer, "OE2XKL").await;
    assert!(info.contains("OE2XKL Klub"), "{info:?}");
    peer.send(&sabm_to("OE2WAO-3", "DL2ABC")).await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    let info = recv_i_containing(&peer, "OE2WAO-3").await;
    assert!(info.contains("OE2WAO-3 Mike"), "{info:?}");
}

#[tokio::test]
async fn remote_info_answers_with_called_calls_values() {
    let peer = Peer::bind(27553, 27552).await;
    let mut s = two_call_settings(27552, 27553);
    s.texts.info.enabled = true;
    s.texts.info.text = "Info %mycall% %myname%\n".into();
    let h = start_with(
        s,
        EngineOptions {
            journal: None,
            directory: Some(Box::new(NoStations)),
            credentials: None,
            transfer_timeout_ms: None,
            aprs: None,
        },
    );
    let rx = h.subscribe();
    let mut b = Eng { h, rx };
    b.wait_up().await;
    peer.send(&sabm_to("OE2XKL", "DL1ABC")).await;
    assert_eq!(peer.recv().await.control, Control::UA { f: true });
    // Quittiert zugleich die Kennzeile (I-Frame 0) der Engine.
    let mut ask = from(
        "DL1ABC",
        Control::I {
            ns: 0,
            nr: 1,
            p: false,
        },
        b"//INFO\r",
    );
    ask.addr.dest = cs("OE2XKL");
    ask.pid = Some(0xF0);
    peer.send(&ask).await;
    let info = recv_i_containing(&peer, "Info OE2XKL").await;
    assert!(info.contains("Info OE2XKL Klub"), "{info:?}");
}

/// Zeile von `src` an `dest` als I-Frame; bestätigt die Kennzeile der Engine.
fn line_to(dest: &str, src: &str, ns: u8, text: &str) -> Frame {
    let mut f = from(
        src,
        Control::I {
            ns,
            nr: 1,
            p: false,
        },
        text.as_bytes(),
    );
    f.addr.dest = cs(dest);
    f.pid = Some(0xF0);
    f
}

#[tokio::test]
async fn remote_cs_lists_only_connections_of_called_call() {
    let peer = Peer::bind(27779, 27778).await;
    let mut s = two_call_settings(27778, 27779);
    s.ui.lang = "de".into();
    let port = s.ports[0].name.clone();
    let mut b = Eng::start(s);
    b.wait_up().await;
    peer.send(&sabm_to("OE2WAO", "DL1ABC")).await;
    b.wait_opened().await;
    let mut via = sabm_to("OE2WAO-3", "DL2ABC");
    via.addr.digis = vec![Digi {
        call: cs("OE2XZR-10"),
        repeated: true,
    }];
    peer.send(&via).await;
    let (second, _, _) = b.wait_opened().await;
    peer.send(&sabm_to("OE2XKL", "DL3ABC")).await;
    b.wait_opened().await;
    peer.send(&line_to("OE2WAO", "DL1ABC", 0, "//CS\r")).await;
    let t = recv_i_containing(&peer, "Verbindungen bei").await;
    let l: Vec<&str> = t.trim_end().split('\r').collect();
    assert_eq!(l.len(), 3, "{t:?}");
    assert_eq!(l[0], "Verbindungen bei OE2WAO: 2");
    assert!(
        l[1].starts_with(&format!("DL1ABC     {port}, seit ")),
        "{t:?}"
    );
    // Das „ü“ kommt im Zeichensatz des Ports, hier also nicht als UTF-8.
    assert!(!l[1].contains("ber "), "{t:?}");
    assert!(
        l[2].starts_with(&format!("DL2ABC     {port}, seit ")),
        "{t:?}"
    );
    assert!(l[2].ends_with("ber OE2XZR-10"), "{t:?}");
    // Automatische Abrufe (Mail über Funk) erscheinen nicht.
    let reply = b.cmd(Command::RawTap {
        session: second,
        on: true,
    });
    assert_eq!(reply, CommandReply::None);
    peer.send(&line_to("OE2WAO", "DL1ABC", 1, "//cstat\r"))
        .await;
    let t = recv_i_containing(&peer, "OE2WAO: 1").await;
    assert!(!t.contains("DL2ABC"), "{t:?}");
}
