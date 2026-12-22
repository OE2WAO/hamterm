//! Mail über Funk: `EngineLink` baut über zwei Engines (AXUDP auf
//! 127.0.0.1) die Leitung zur Box auf – direkt, über einen Knoten und mit
//! V-Digis. Engine B spielt in einem Test-Thread „Knoten + Box“: Sie nimmt
//! die Verbindung an, beantwortet `C OE0BOX-8` und spielt danach `BcmSim`
//! ab (Ports 28110–28129). Für BPQ hinter einem Knoten (`OE0NOD, !BBS`)
//! spielt B die `MblSim`, die den Knoten selbst nachbildet.

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::{settings, P1};
use hamterm_app::mail::radio::bcmsim::BcmSim;
use hamterm_app::mail::radio::engine_link::{ensure_route_contacts, EngineLink};
use hamterm_app::mail::radio::link::{BoxLink, RadioError};
use hamterm_app::mail::radio::mbl::run::StationAnswers;
use hamterm_app::mail::radio::mbl::MblKind;
use hamterm_app::mail::radio::mblsim::MblSim;
use hamterm_app::mail::radio::route::parse_route;
use hamterm_app::mail::radio::run::{run_radio_sync, RadioOptions};
use hamterm_app::settings::{BoxType, MailCharset};
use hamterm_app::store::mail::MailFolder;
use hamterm_app::store::stations::{Station, StationKind};
use hamterm_app::store::Store;
use hamterm_app::{start_with, Command, EngineHandle, EngineOptions, Event, PortStatus, SessionId};
use tokio::sync::broadcast::{error::TryRecvError, Receiver};

const WAIT: Duration = Duration::from_secs(20);

/// Wartet (blockierend) auf ein Ereignis.
fn until(rx: &mut Receiver<Event>, what: &str, mut pred: impl FnMut(&Event) -> bool) -> Event {
    let end = Instant::now() + WAIT;
    while Instant::now() < end {
        match rx.try_recv() {
            Ok(e) if pred(&e) => return e,
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(5)),
            Err(TryRecvError::Closed) => panic!("Ereigniskanal geschlossen"),
        }
    }
    panic!("Zeitüberschreitung beim Warten auf {what}");
}

fn start(call: &str, ssid: u8, local: u16, remote: u16, tmp: &tempfile::TempDir) -> EngineHandle {
    let s = settings(call, ssid, local, remote, &tmp.path().join(call));
    let h = start_with(s, EngineOptions::default());
    let mut rx = h.subscribe();
    until(&mut rx, "Port bereit", |e| {
        matches!(
            e,
            Event::Port {
                status: PortStatus::Up,
                ..
            }
        )
    });
    h
}

/// Verhalten der Gegenstelle B.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Peer {
    /// B ist selbst die Box.
    Box,
    /// B ist Knoten; `C OE0BOX-8` verbindet zur Box dahinter.
    Node,
    /// B ist Knoten; `C OE0BOX-8` scheitert.
    NodeFails,
}

/// Was B gesehen hat.
#[derive(Default)]
struct Seen {
    via: Option<Vec<String>>,
    lines: Vec<String>,
}

/// Text der Sim → Bytes für die Leitung (Latin-1, `\n` → CR).
fn wire(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| if c == '\n' { b'\r' } else { c as u32 as u8 })
        .collect()
}

/// Simulierte Box für B.
enum AnySim {
    Bcm(BcmSim),
    Mbl(MblSim),
}

impl AnySim {
    fn link(self) -> Box<dyn BoxLink + Send> {
        match self {
            AnySim::Bcm(s) => Box::new(s.link()),
            AnySim::Mbl(s) => Box::new(s.link()),
        }
    }
}

/// Leert die Ausgabe der Sim; `true` = Box hat getrennt.
fn drain(sim: &mut dyn BoxLink, out: &mut String) -> bool {
    loop {
        match sim.recv(Duration::ZERO) {
            Ok(Some(t)) => out.push_str(&t),
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

/// Startet B als „Knoten + Box“ in einem Thread.
fn run_peer(
    b: EngineHandle,
    peer: Peer,
    mut sim: Option<AnySim>,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Seen>>,
) -> JoinHandle<()> {
    let mut rx = b.subscribe();
    std::thread::spawn(move || {
        let mut sid: Option<SessionId> = None;
        let mut link: Option<Box<dyn BoxLink + Send>> = None;
        let mut line = String::new();
        let send = |id: SessionId, data: Vec<u8>| {
            b.command(Command::SendRaw { session: id, data }).unwrap();
        };
        while !stop.load(Ordering::Relaxed) {
            let e = match rx.try_recv() {
                Ok(e) => e,
                Err(TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(TryRecvError::Lagged(_)) => panic!("B: Ereignisse verloren"),
                Err(TryRecvError::Closed) => return,
            };
            match e {
                Event::SessionOpened {
                    id,
                    via,
                    incoming: true,
                    ..
                } => {
                    sid = Some(id);
                    seen.lock().unwrap().via = Some(via);
                    b.command(Command::RawTap {
                        session: id,
                        on: true,
                    })
                    .unwrap();
                    if peer == Peer::Box {
                        let mut l = sim.take().unwrap().link();
                        let mut out = String::new();
                        drain(l.as_mut(), &mut out);
                        // `MblSim` hinter dem Knoten schweigt bis zum Befehl.
                        if !out.is_empty() {
                            send(id, wire(&out));
                        }
                        link = Some(l);
                    } else {
                        send(id, b"OE0NOD Testknoten\r=>".to_vec());
                    }
                }
                Event::SessionRaw { id, data } if Some(id) == sid => {
                    if let Some(l) = link.as_mut() {
                        let mut out = String::new();
                        let closed = l.send_raw(&data).is_err() || drain(l.as_mut(), &mut out);
                        if !out.is_empty() {
                            send(id, wire(&out));
                        }
                        if closed {
                            let _ = b.command(Command::Disconnect { session: id });
                            link = None;
                        }
                        continue;
                    }
                    // Knoten: Zeilen sammeln.
                    line.extend(data.iter().map(|&c| c as char));
                    while let Some(i) = line.find('\r') {
                        let l: String = line.drain(..=i).collect();
                        let l = l.trim().to_string();
                        seen.lock().unwrap().lines.push(l.clone());
                        // `C OE0BOX-8`, auch mit Digis (`C OE0BOX-8 V …`).
                        let low = l.to_ascii_lowercase();
                        let to_box = low == "c oe0box-8" || low.starts_with("c oe0box-8 v ");
                        if !to_box {
                            send(id, b"=>".to_vec());
                            continue;
                        }
                        if peer == Peer::NodeFails {
                            send(id, b"\r*** failure with OE0BOX-8\r=>".to_vec());
                            continue;
                        }
                        // Meldung und Begrüßung der Box im selben Frame.
                        let mut l = sim.take().unwrap().link();
                        let mut out = String::from("\n*** connected to OE0BOX-8\n");
                        drain(l.as_mut(), &mut out);
                        send(id, wire(&out));
                        link = Some(l);
                    }
                }
                _ => {}
            }
        }
    })
}

struct Rig {
    a: EngineHandle,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Seen>>,
    peer: Option<JoinHandle<()>>,
    _tmp: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.peer.take() {
            let _ = t.join();
        }
    }
}

/// A = OE2WAO-1, B = `b_call`-`b_ssid` (Ports `base`, `base+1`).
fn rig(base: u16, b_call: &str, b_ssid: u8, peer: Peer, sim: Option<BcmSim>) -> Rig {
    rig_any(base, b_call, b_ssid, peer, sim.map(AnySim::Bcm))
}

fn rig_any(base: u16, b_call: &str, b_ssid: u8, peer: Peer, sim: Option<AnySim>) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let a = start("OE2WAO", 1, base, base + 1, &tmp);
    let b = start(b_call, b_ssid, base + 1, base, &tmp);
    let stop = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(Seen::default()));
    let peer = run_peer(b, peer, sim, stop.clone(), seen.clone());
    Rig {
        a,
        stop,
        seen,
        peer: Some(peer),
        _tmp: tmp,
    }
}

fn box_sim() -> BcmSim {
    BcmSim::new("OE2WAO", "OE0BOX").personal(
        3,
        ')',
        "OE5ZYX",
        "29.11.26",
        "16:38",
        "Testnachricht",
        "Dies ist ein Test.\nZweite Zeile.",
        "TB[OE0BOX01Z",
    )
}

fn sync_over(rig: &Rig, via: &str) {
    let route = parse_route(via, "OE0BOX-8").unwrap();
    let abort = AtomicBool::new(false);
    let early = std::cell::Cell::new(None);
    let (mut link, sid) =
        EngineLink::connect(&rig.a, P1, 1, &route, MailCharset::Latin1, &abort, &|id| {
            early.set(Some(id))
        })
        .unwrap();
    assert_eq!(early.get(), Some(sid), "Sitzung schon vor dem Weg bekannt");
    let store = Store::open_memory().unwrap();
    let opts = RadioOptions {
        own_call: "OE2WAO".into(),
        board_titles: 30,
        scope: Default::default(),
        box_call: String::new(),
        box_type: BoxType::OpenBcm,
        station: Default::default(),
    };
    let rep = run_radio_sync(&mut link, &store, &opts, 0, &abort, &|_| {});
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.new_personal, 1);
    let (tx, rx) = link.bytes();
    assert!(tx > 0 && rx > 0, "{tx} {rx}");
    let mails = store
        .mail_of("OE2WAO")
        .list(MailFolder::Inbox, "", "", 100)
        .unwrap();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].subject, "Testnachricht");
    // Schließen ist wiederholbar.
    link.close();
    link.close();
}

#[test]
fn connects_direct_and_syncs() {
    let rig = rig(28110, "OE0BOX", 8, Peer::Box, Some(box_sim()));
    sync_over(&rig, "");
    assert_eq!(rig.seen.lock().unwrap().via, Some(vec![]));
}

#[test]
fn connects_via_node_and_syncs() {
    let rig = rig(
        28112,
        "OE0NOD",
        0,
        Peer::Node,
        Some(box_sim().behind_node("OE0NOD")),
    );
    sync_over(&rig, "OE0NOD");
    let lines = rig.seen.lock().unwrap().lines.clone();
    assert_eq!(lines, vec!["C OE0BOX-8".to_string()]);
}

/// Digi auf dem Schritt hinter dem Knoten: `C OE0BOX-8 V OE0DIG`.
#[test]
fn connects_via_node_with_digi_on_later_hop() {
    let rig = rig(
        28120,
        "OE0NOD",
        0,
        Peer::Node,
        Some(box_sim().behind_node("OE0NOD")),
    );
    sync_over(&rig, "OE0NOD, V OE0DIG");
    let seen = rig.seen.lock().unwrap();
    assert_eq!(seen.lines, vec!["C OE0BOX-8 V OE0DIG".to_string()]);
    assert_eq!(seen.via, Some(vec![]));
}

#[test]
fn node_failure_is_reported() {
    let rig = rig(28114, "OE0NOD", 0, Peer::NodeFails, None);
    let route = parse_route("oe0nod", "OE0BOX-8").unwrap();
    let abort = AtomicBool::new(false);
    let err = EngineLink::connect(&rig.a, P1, 1, &route, MailCharset::Latin1, &abort, &|_| {})
        .err()
        .unwrap();
    assert_eq!(
        err,
        RadioError::Route(
            "Knoten OE0NOD erreichte OE0BOX-8 nicht (*** failure with OE0BOX-8)".into()
        )
    );
}

#[test]
fn digis_go_into_address_field() {
    let rig = rig(28116, "OE0NOD", 0, Peer::Node, None);
    let mut rx = rig.a.subscribe();
    let route = parse_route("V OE0DIG, OE0NOD", "OE0BOX-8").unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let a = &rig.a;
    std::thread::scope(|s| {
        let ab = abort.clone();
        let t = s.spawn(move || {
            EngineLink::connect(a, P1, 1, &route, MailCharset::Latin1, &ab, &|_| {})
                .err()
                .unwrap()
        });
        let e = until(&mut rx, "SessionOpened", |e| {
            matches!(
                e,
                Event::SessionOpened {
                    incoming: false,
                    ..
                }
            )
        });
        let Event::SessionOpened { remote, via, .. } = e else {
            unreachable!()
        };
        assert_eq!(remote, "OE0NOD");
        assert_eq!(via, vec!["OE0DIG".to_string()]);
        // Ohne Digi-Weiterleitung kommt keine Verbindung zustande: abbrechen.
        abort.store(true, Ordering::Relaxed);
        let t0 = Instant::now();
        assert_eq!(t.join().unwrap(), RadioError::Aborted);
        assert!(t0.elapsed() < Duration::from_secs(2));
    });
}

#[test]
fn ensure_route_contacts_adds_digis_and_warns_on_other_kind() {
    let store = Store::open_memory().unwrap();
    store
        .save_station(
            &Station {
                call: "OE2XZR".into(),
                kind: StationKind::Mailbox,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    store
        .save_station(
            &Station {
                call: "OE5XYZ".into(),
                kind: StationKind::Digi,
                name: "schon da".into(),
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let route = parse_route("V OE2XGR, OE2XZR OE1NOD-7 oe5xyz", "OE2XZR-8").unwrap();
    let notes = ensure_route_contacts(&store, &route).unwrap();
    assert_eq!(
        notes,
        vec!["OE2XZR ist als Kontakt vom Typ Mailbox eingetragen – für die automatische Anmeldung hinter diesem Knoten muss er Typ Digi sein".to_string()]
    );
    // Vorhandener anderer Typ bleibt.
    assert_eq!(
        store.station("OE2XZR").unwrap().unwrap().kind,
        StationKind::Mailbox
    );
    // Neuer Knoten als Digi, vorhandener Digi unverändert.
    assert_eq!(
        store.station("OE1NOD-7").unwrap().unwrap().kind,
        StationKind::Digi
    );
    assert_eq!(store.station("OE5XYZ").unwrap().unwrap().name, "schon da");
    // V-Digi und Box werden nicht angelegt.
    assert!(store.station("OE2XGR").unwrap().is_none());
    assert!(store.station("OE2XZR-8").unwrap().is_none());
    // Zweiter Aufruf: nichts Neues.
    assert_eq!(ensure_route_contacts(&store, &route).unwrap().len(), 1);
}

/// Mail-Text mit Auslösern der Engine (AutoBIN-Kopf, //COMP, Fernsteuer-
/// befehl, Knotenmeldung): Die Sitzung der Mail-Automatik reagiert auf
/// nichts davon – keine eigenen Sendungen, keine Datei, kein //COMP, kein
/// Zielwechsel; die Mail kommt mit dem Text an.
#[test]
fn mail_body_triggers_nothing_in_automation_session() {
    let body =
        "Vorher\n#BIN#123#|456#test.bin\n//COMP 1\n//RT x\n*** reconnected to OE0NOD\nNachher";
    let sim = BcmSim::new("OE2WAO", "OE0BOX").personal(
        3,
        ')',
        "OE5ZYX",
        "29.11.26",
        "16:38",
        "Ausloeser",
        body,
        "TB[OE0BOX01Z",
    );
    let state = sim.state();
    let rig = rig(28118, "OE0BOX", 8, Peer::Box, Some(sim));
    let mut rx = rig.a.subscribe();
    let route = parse_route("", "OE0BOX-8").unwrap();
    let abort = AtomicBool::new(false);
    let (mut link, _) =
        EngineLink::connect(&rig.a, P1, 1, &route, MailCharset::Latin1, &abort, &|_| {}).unwrap();
    let store = Store::open_memory().unwrap();
    let opts = RadioOptions {
        own_call: "OE2WAO".into(),
        board_titles: 30,
        scope: Default::default(),
        box_call: String::new(),
        box_type: BoxType::OpenBcm,
        station: Default::default(),
    };
    let rep = run_radio_sync(&mut link, &store, &opts, 0, &abort, &|_| {});
    // Nachlauf: eine verspätete Reaktion der Engine käme jetzt noch an.
    std::thread::sleep(Duration::from_millis(500));
    link.close();
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.new_personal, 1);
    let mails = store
        .mail_of("OE2WAO")
        .list(MailFolder::Inbox, "", "", 100)
        .unwrap();
    assert_eq!(mails.len(), 1);
    let text = store
        .mail_get(mails[0].id)
        .unwrap()
        .unwrap()
        .body
        .unwrap_or_default();
    for l in [
        "#BIN#123#|456#test.bin",
        "//COMP 1",
        "//RT x",
        "*** reconnected to OE0NOD",
    ] {
        assert!(text.contains(l), "{l} fehlt in {text:?}");
    }
    // Die Box hat nur Befehle der Automatik bekommen.
    let st = state.lock().unwrap();
    for c in &st.commands {
        let w = c
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_ascii_uppercase();
        assert!(
            ["D", "R", "Q", "E", "L"].contains(&w.as_str()),
            "fremde Zeile {c:?}"
        );
    }
    let raw = String::from_utf8_lossy(&st.raw).into_owned();
    assert!(!raw.contains("#OK#") && !raw.contains("#NO#"), "{raw:?}");
    drop(st);
    // Keine Datei im Download-Ordner.
    let dl = rig._tmp.path().join("OE2WAO");
    let files: Vec<_> = std::fs::read_dir(&dl)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(files.is_empty(), "{files:?}");
    // Weder Übertragung noch //COMP noch Zielwechsel oder Fernsteuerung.
    loop {
        let e = match rx.try_recv() {
            Ok(e) => e,
            Err(TryRecvError::Lagged(_)) => continue,
            Err(_) => break,
        };
        assert!(
            !matches!(
                e,
                Event::Transfer { .. }
                    | Event::Compression { .. }
                    | Event::SessionHops { .. }
                    | Event::RemoteCommand { .. }
                    | Event::SevenPlus { .. }
            ),
            "{e:?}"
        );
    }
}

/// BPQ hinter einem Knoten, erreicht mit dem Befehl `BBS` am Knoten
/// (`OE0NOD, !BBS`): Boxtyp automatisch erkannt, eine persönliche Mail
/// geholt, eine gesendet; das Box-Rufzeichen wird nicht angewählt.
#[test]
fn bpq_behind_node_by_command_syncs() {
    let sim = MblSim::new(MblKind::Bpq, "OE2WAO", "OE0BOX")
        .behind_node("OE0NOD", "BBS")
        .personal(5, "DL1ABC", "Neu ueber BPQ", "Hallo Mike");
    let state = sim.state();
    let rig = rig_any(28122, "OE0NOD", 0, Peer::Box, Some(AnySim::Mbl(sim)));
    let route = parse_route("OE0NOD, !BBS", "OE0BOX").unwrap();
    let abort = AtomicBool::new(false);
    let (mut link, _) =
        EngineLink::connect(&rig.a, P1, 1, &route, MailCharset::Latin1, &abort, &|_| {}).unwrap();
    let store = Store::open_memory().unwrap();
    store
        .mail_of("OE2WAO")
        .queue("DL2XYZ", "Gruss", "Zeile 1\nZeile 2")
        .unwrap();
    let opts = RadioOptions {
        own_call: "OE2WAO".into(),
        board_titles: 30,
        scope: Default::default(),
        box_call: "OE0BOX".into(),
        box_type: BoxType::Auto,
        station: StationAnswers {
            name: "Mike".into(),
            qth: "Salzburg".into(),
            home_bbs: "OE0BOX".into(),
        },
    };
    let rep = run_radio_sync(&mut link, &store, &opts, 0, &abort, &|_| {});
    assert_eq!(rep.errors, Vec::<String>::new());
    assert_eq!(rep.box_info.as_deref(), Some("BPQMail 6.0.24.1"));
    assert_eq!(rep.new_personal, 1);
    assert_eq!(rep.sent, 1);
    let (tx, rx) = link.bytes();
    assert!(tx > 0 && rx > 0, "{tx} {rx}");
    let inbox = store
        .mail_of("OE2WAO")
        .list(MailFolder::Inbox, "", "", 100)
        .unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].subject, "Neu ueber BPQ");
    let st = state.lock().unwrap();
    assert_eq!(st.commands.first().map(String::as_str), Some("BBS"));
    assert_eq!(st.commands.last().map(String::as_str), Some("B"));
    assert_eq!(st.sent.len(), 1);
    assert_eq!(st.sent[0].to, "DL2XYZ");
    assert_eq!(st.sent[0].body, "Zeile 1\nZeile 2");
    // Keine Zeile `C OE0BOX` am Knoten.
    assert!(!st
        .commands
        .iter()
        .any(|c| c.to_ascii_uppercase().starts_with("C ")));
}
