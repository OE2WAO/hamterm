//! Pfad im Terminal gegen einen nachgebildeten Knoten (Frames von Hand,
//! Zeit angehalten).

use std::time::Duration;

use hamterm_ax25::{Address, Callsign, Control, Frame, LinkParams, LinkState};
use hamterm_transport::PortId;
use tokio::sync::{broadcast, mpsc};

use super::super::state::{Engine, Port};
use super::super::{CommandReply, Event, SessionId, MSG_PATH_BUSY};
use super::{PathInfo, PathState};
use crate::route::parse_path;
use crate::route::step::{StepError, StepFailure};
use crate::settings::{PortKind, PortSettings, Settings};

const P1: PortId = PortId(1);

struct T {
    e: Engine,
    events: broadcast::Sender<Event>,
    rx: broadcast::Receiver<Event>,
    wire: mpsc::Receiver<Vec<u8>>,
    /// Gegenstelle der AX.25-Verbindung (erster Knoten).
    remote: String,
    ns: u8,
    id: SessionId,
}

fn engine() -> T {
    let mut s = Settings::default();
    s.set_single_call_on("OE2WAO", 0, P1);
    let (tx, rx) = broadcast::channel(1024);
    let mut e = Engine::new(s, tx.clone(), None, None);
    let (wtx, wire) = mpsc::channel(1024);
    e.ports.insert(
        P1,
        Port {
            cfg: PortSettings {
                id: P1,
                name: "HAMNET".into(),
                enabled: true,
                kind: PortKind::Axudp {
                    remote_host: "127.0.0.1".into(),
                    remote_port: 1,
                    local_port: 1,
                    keepalive: true,
                },
                link: LinkParams::default(),
                tx_charset: Default::default(),
            },
            tx: crate::engine::state::PortTx::Frames(wtx),
            live: None,
            generation: 1,
            forwarder: tokio::spawn(async {}),
            up: true,
            failed: false,
            last_error: None,
            reconnecting: None,
        },
    );
    T {
        e,
        events: tx,
        rx,
        wire,
        remote: String::new(),
        ns: 0,
        id: SessionId(0),
    }
}

fn frame(src: &str, control: Control, command: bool, info: &[u8]) -> Vec<u8> {
    let i = matches!(control, Control::I { .. });
    Frame {
        addr: Address {
            dest: Callsign::parse("OE2WAO").unwrap(),
            src: Callsign::parse(src).unwrap(),
            digis: vec![],
            command,
        },
        control,
        pid: i.then_some(0xF0),
        info: info.to_vec(),
    }
    .encode()
}

impl T {
    /// Verbindet über `path` zum Ziel OE2XZR-8 (noch ohne UA).
    fn start(&mut self, path: &str) {
        let route = parse_path(path, "OE2XZR-8").unwrap();
        self.remote = route.first().call.clone();
        let CommandReply::Session(id) = self.e.connect_path(P1, 1, route).unwrap() else {
            panic!("keine Sitzung");
        };
        self.id = id;
    }

    /// UA des ersten Knotens.
    fn ua(&mut self) {
        let f = frame(&self.remote, Control::UA { f: true }, false, &[]);
        self.e.on_frame(P1, f);
    }

    /// I-Frame des Knotens.
    fn recv(&mut self, info: &[u8]) {
        let c = Control::I {
            ns: self.ns,
            nr: 0,
            p: false,
        };
        self.ns = (self.ns + 1) % 8;
        let f = frame(&self.remote, c, true, info);
        self.e.on_frame(P1, f);
    }

    /// Texte der gesendeten I-Frames (ohne `\r`); leert `wire`.
    fn sent(&mut self) -> Vec<String> {
        let mut v = Vec::new();
        while let Ok(raw) = self.wire.try_recv() {
            let f = Frame::decode(&raw).expect("Frame");
            if matches!(f.control, Control::I { .. }) {
                v.push(String::from_utf8_lossy(&f.info).replace('\r', ""));
            }
        }
        v
    }

    /// Pfad-Ereignisse seit dem letzten Aufruf (andere werden verworfen).
    fn paths(&mut self) -> Vec<PathInfo> {
        let mut v = Vec::new();
        while let Ok(e) = self.rx.try_recv() {
            if let Event::Path { info, .. } = e {
                v.push(info);
            }
        }
        v
    }

    /// Zeit vorstellen und Fristen bedienen.
    async fn wait(&mut self, ms: u64) {
        tokio::time::advance(Duration::from_millis(ms)).await;
        self.e.tick();
    }

    fn state(&self) -> LinkState {
        self.e.sessions[&self.id].link.state()
    }
}

fn info(path: &str, step: usize, total: usize, state: PathState) -> PathInfo {
    PathInfo {
        target: "OE2XZR-8".into(),
        path: path.into(),
        step,
        total,
        state,
    }
}

#[tokio::test(start_paused = true)]
async fn steps_through_node_to_target() {
    let mut t = engine();
    t.start("oe2xgr");
    let mut rx = t.events.subscribe();
    assert_eq!(
        t.paths(),
        vec![info("OE2XGR", 1, 2, PathState::Connecting)],
        "Ziel von Anfang an bekannt"
    );
    t.ua();
    t.sent();
    // L2 steht: Schritt 2 beginnt (Ruhe am Knoten), die Sperre zeigt ihn.
    assert_eq!(t.paths(), vec![info("OE2XGR", 2, 2, PathState::Connecting)]);
    t.recv(b"OE2XGR Testknoten\r=>");
    // Eingabe gesperrt, solange der Pfad läuft.
    assert_eq!(t.e.send_user(t.id, "dir\n").unwrap_err(), MSG_PATH_BUSY);
    t.wait(2_000).await;
    assert!(t.sent().is_empty(), "Ruhe am Knoten abwarten");
    t.wait(1_000).await;
    assert_eq!(t.sent(), vec!["C OE2XZR-8"]);
    let p = t.paths();
    assert_eq!(p.len(), 1);
    assert_eq!((p[0].step, p[0].total), (2, 2));
    assert!(
        matches!(&p[0].state, PathState::Stepping { command, .. } if command == "C OE2XZR-8"),
        "{p:?}"
    );
    // Der Befehl erscheint im Terminal wie eine Eingabe (Zustellung wird gemeldet).
    assert!(t.e.sessions[&t.id].hidden_sends.is_empty());
    t.recv(b"*** connected to OE2XZR-8\rWillkommen\r");
    assert_eq!(t.paths(), vec![info("OE2XGR", 2, 2, PathState::Done)]);
    assert!(t.e.sessions[&t.id].path.is_none());
    // Kette wie bei Handverbindungen.
    let mut hops = None;
    while let Ok(e) = rx.try_recv() {
        if let Event::SessionHops { hops: h, .. } = e {
            hops = Some(h);
        }
    }
    assert_eq!(hops, Some(vec!["OE2XZR-8".to_string()]));
    // Eingabe frei.
    assert!(t.e.send_user(t.id, "dir\n").is_ok());
    assert_eq!(t.sent(), vec!["dir"]);
}

#[tokio::test(start_paused = true)]
async fn digis_on_first_and_later_steps() {
    let mut t = engine();
    let mut rx = t.events.subscribe();
    t.start("V DB0ABC, OE2XGR, V DB0XYZ, OE2XZR");
    let opened = loop {
        if let Ok(Event::SessionOpened { remote, via, .. }) = rx.try_recv() {
            break (remote, via);
        }
    };
    assert_eq!(opened, ("OE2XGR".to_string(), vec!["DB0ABC".to_string()]));
    t.ua();
    t.sent();
    t.wait(3_000).await;
    assert_eq!(t.sent(), vec!["C OE2XZR V DB0XYZ"]);
    t.recv(b"*** connected to OE2XZR\rNoch ein Knoten\r");
    assert_eq!(t.paths().last().unwrap().state, PathState::Connecting);
    assert!(t.sent().is_empty());
    t.wait(3_000).await;
    assert_eq!(t.sent(), vec!["C OE2XZR-8"]);
    let p = t.paths();
    assert_eq!((p[0].step, p[0].total), (3, 3));
    t.recv(b"*** connected to OE2XZR-8\r");
    assert_eq!(t.paths().last().unwrap().state, PathState::Done);
}

#[tokio::test(start_paused = true)]
async fn node_failure_keeps_connection_to_node() {
    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.wait(3_000).await;
    t.sent();
    t.paths();
    t.recv(b"*** failure with OE2XZR-8\r");
    let error = StepError {
        at: "OE2XGR".into(),
        next: "OE2XZR-8".into(),
        why: StepFailure::Node {
            line: "*** failure with OE2XZR-8".into(),
        },
    };
    assert_eq!(
        t.paths(),
        vec![info("OE2XGR", 2, 2, PathState::Failed { error })]
    );
    assert_eq!(t.state(), LinkState::Connected, "Knoten bleibt verbunden");
    // Von Hand weiter.
    assert!(t.e.send_user(t.id, "c oe2xzr-8\n").is_ok());
}

#[tokio::test(start_paused = true)]
async fn step_times_out_after_120_s() {
    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.wait(3_000).await;
    t.paths();
    // Knoten bestätigt den Befehl, meldet aber nichts.
    let rr = frame("OE2XGR", Control::RR { nr: 1, pf: false }, false, &[]);
    t.e.on_frame(P1, rr);
    t.wait(119_000).await;
    assert!(t.paths().is_empty());
    assert!(t.e.next_deadline().is_some());
    t.wait(1_000).await;
    let p = t.paths();
    assert_eq!(p.len(), 1);
    let PathState::Failed { error } = &p[0].state else {
        panic!("{p:?}");
    };
    assert_eq!(error.why, StepFailure::Timeout { secs: 120 });
    assert_eq!(t.state(), LinkState::Connected);
}

#[tokio::test(start_paused = true)]
async fn disconnect_aborts_and_remote_disc_fails() {
    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.wait(3_000).await;
    t.paths();
    t.e.disconnect(t.id).unwrap();
    assert_eq!(t.paths(), vec![info("OE2XGR", 2, 2, PathState::Aborted)]);
    assert!(t.e.sessions[&t.id].path.is_none());

    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.paths();
    let f = frame("OE2XGR", Control::DISC { p: true }, true, &[]);
    t.e.on_frame(P1, f);
    let p = t.paths();
    let PathState::Failed { error } = &p[0].state else {
        panic!("{p:?}");
    };
    assert_eq!(error.why, StepFailure::Disconnected);

    // L2-Aufbau scheitert: nur abgebrochen, kein Knotenfehler.
    let mut t = engine();
    t.start("OE2XGR");
    t.paths();
    let f = frame("OE2XGR", Control::DM { f: true }, false, &[]);
    t.e.on_frame(P1, f);
    assert_eq!(t.paths(), vec![info("OE2XGR", 1, 2, PathState::Aborted)]);
}

#[tokio::test(start_paused = true)]
async fn direct_path_is_a_plain_connect() {
    let mut t = engine();
    let mut rx = t.events.subscribe();
    t.start("V DB0ABC");
    assert!(t.e.sessions[&t.id].path.is_none());
    assert!(t.paths().is_empty());
    let opened = loop {
        if let Ok(Event::SessionOpened { remote, via, .. }) = rx.try_recv() {
            break (remote, via);
        }
    };
    assert_eq!(opened, ("OE2XZR-8".to_string(), vec!["DB0ABC".to_string()]));
}

#[tokio::test(start_paused = true)]
async fn unsent_command_fails_at_once() {
    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.paths();
    // Trennen läuft schon: Senden wird abgewiesen.
    t.e.sessions.get_mut(&t.id).unwrap().disc_deadline = Some(u64::MAX);
    t.wait(3_000).await;
    let p = t.paths();
    assert_eq!(p.len(), 1, "{p:?}");
    let PathState::Failed { error } = &p[0].state else {
        panic!("{p:?}");
    };
    assert_eq!(
        error.why,
        StepFailure::SendFailed {
            message: "Sitzung wird getrennt".into()
        }
    );
    assert!(t.e.sessions[&t.id].path.is_none());
}

#[tokio::test(start_paused = true)]
async fn link_reset_during_step_fails_at_once() {
    let mut t = engine();
    t.start("OE2XGR");
    t.ua();
    t.recv(b"OE2XGR Testknoten\r=>");
    t.wait(3_000).await;
    assert_eq!(t.sent(), vec!["C OE2XZR-8"]);
    t.paths();
    // Knoten setzt die Verbindung zurück (SABM bei laufender Verbindung).
    let f = frame("OE2XGR", Control::SABM { p: true }, true, &[]);
    t.e.on_frame(P1, f);
    let p = t.paths();
    let PathState::Failed { error } = &p[0].state else {
        panic!("{p:?}");
    };
    assert_eq!(error.why, StepFailure::Reset);
    assert_eq!(
        error.text(),
        "Knoten OE2XGR erreichte OE2XZR-8 nicht (Verbindung zum Knoten neu aufgebaut)"
    );
}

#[tokio::test(start_paused = true)]
async fn command_at_node_reaches_target() {
    let mut t = engine();
    t.start("oe2xgr, !BBS");
    t.ua();
    t.sent();
    t.recv(b"OE2XGR Testknoten\r=>");
    t.wait(3_000).await;
    assert_eq!(t.sent(), vec!["BBS"]);
    let p = t.paths();
    assert!(
        matches!(p.last().map(|i| &i.state), Some(PathState::Stepping { command, .. }) if command == "BBS"),
        "{p:?}"
    );
    let mut rx = t.events.subscribe();
    t.recv(b"Connected to BBS\r");
    let mut hops = None;
    while let Ok(e) = rx.try_recv() {
        if let Event::SessionHops { hops: h, .. } = e {
            hops = Some(h);
        }
    }
    assert_eq!(hops, Some(vec!["OE2XZR-8".to_string()]));
    assert_eq!(t.paths(), vec![info("OE2XGR, !BBS", 2, 2, PathState::Done)]);
    assert!(t.e.sessions[&t.id].path.is_none());
}
