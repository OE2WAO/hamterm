//! Engine mit einem Port `PortTx::ExtModem`: Aufträge ans Modem landen im
//! Empfänger des Tests, Meldungen des Modems spielt der Test über
//! `on_ext_modem` ein.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use hamterm_ax25::{Address, Control, Frame};
use tokio::sync::{broadcast, mpsc};

use super::*;
use crate::engine::state::Port;
use crate::engine::{CommandReply, TransferProtocol, TransferState, TxCompression};
use crate::incoming::{Directory, KnownStation};
use crate::journal::JournalMsg;
use crate::monitor::Dir;
use crate::settings::{AcceptMode, PortSettings, Settings};

const P1: PortId = PortId(1);

fn ext_port() -> PortSettings {
    serde_json::from_value(serde_json::json!({
        "id": 1, "name": "KW",
        "kind": {"type": "external_modem", "modem": "ardop", "ptt": "none", "listen": true}
    }))
    .unwrap()
}

/// Verzeichnis ohne bekannte Stationen.
struct NoOne;

impl Directory for NoOne {
    fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
        Ok(None)
    }
    fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
        Ok(None)
    }
}

fn settings(accept: AcceptMode, dir: &std::path::Path) -> Settings {
    let mut s = Settings::default();
    s.ports.push(ext_port());
    s.set_single_call_on("OE2WAO", 0, P1);
    s.incoming.accept = accept;
    s.transfer.download_dir = dir.to_string_lossy().into_owned();
    s.transfer.autobin_receive = true;
    s
}

struct T {
    e: Engine,
    events: broadcast::Receiver<Event>,
    journal: std::sync::mpsc::Receiver<JournalMsg>,
    cmds: mpsc::UnboundedReceiver<ExtModemCmd>,
    dir: tempfile::TempDir,
}

impl T {
    fn new(accept: AcceptMode, directory: bool) -> T {
        T::with(accept, directory, |_| {})
    }

    fn with(accept: AcceptMode, directory: bool, f: impl FnOnce(&mut Settings)) -> T {
        T::with_port(ext_port(), accept, directory, f)
    }

    fn with_port(
        port: PortSettings,
        accept: AcceptMode,
        directory: bool,
        f: impl FnOnce(&mut Settings),
    ) -> T {
        let dir = tempfile::tempdir().unwrap();
        let mut s = settings(accept, dir.path());
        s.ports.retain(|p| p.id != P1);
        s.ports.push(port.clone());
        f(&mut s);
        let (tx, events) = broadcast::channel(4096);
        let (jtx, journal) = std::sync::mpsc::channel();
        let d: Option<Box<dyn Directory>> = directory.then(|| Box::new(NoOne) as _);
        let mut e = Engine::new(s, tx, Some(jtx), d);
        let (ctx, cmds) = mpsc::unbounded_channel();
        e.ports.insert(
            P1,
            Port {
                cfg: port,
                tx: PortTx::ExtModem(ctx),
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
            events,
            journal,
            cmds,
            dir,
        }
    }

    fn cmds(&mut self) -> Vec<ExtModemCmd> {
        let mut v = Vec::new();
        while let Ok(c) = self.cmds.try_recv() {
            v.push(c);
        }
        v
    }

    fn events(&mut self) -> Vec<Event> {
        let mut v = Vec::new();
        while let Ok(e) = self.events.try_recv() {
            v.push(e);
        }
        v
    }

    fn ev(&mut self, e: ExtModemEvent) {
        self.e.on_ext_modem(P1, e);
    }

    fn connected(&mut self, remote: &str, session: u64) {
        self.ev(ExtModemEvent::Connected {
            remote: remote.into(),
            bandwidth: Some(500),
            session,
        });
    }

    fn connect(&mut self, remote: &str, via: &[String]) -> Result<SessionId, String> {
        match self.e.connect(P1, 1, remote, via)? {
            CommandReply::Session(id) => Ok(id),
            r => panic!("{r:?}"),
        }
    }

    /// Ausgehend zu `remote` verbunden (Verbindung 1); alles abgeholt.
    fn outgoing(&mut self, remote: &str) -> SessionId {
        let id = self.connect(remote, &[]).unwrap();
        self.connected(remote, 1);
        self.cmds();
        self.events();
        id
    }

    fn rejected_in_journal(&mut self) -> usize {
        let mut n = 0;
        while let Ok(m) = self.journal.try_recv() {
            if matches!(m, JournalMsg::Event(Event::IncomingRejected { .. })) {
                n += 1;
            }
        }
        n
    }
}

fn data_of(cmds: &[ExtModemCmd]) -> Vec<u8> {
    cmds.iter()
        .filter_map(|c| match c {
            ExtModemCmd::Data { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .flatten()
        .collect()
}

fn states(ev: &[Event], id: SessionId) -> Vec<(LinkState, Option<DisconnectReason>)> {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionState {
                id: i,
                state,
                reason,
            } if *i == id => Some((*state, *reason)),
            _ => None,
        })
        .collect()
}

fn opened(ev: &[Event]) -> Vec<(SessionId, String, String, bool)> {
    ev.iter()
        .filter_map(|e| match e {
            Event::SessionOpened {
                id,
                local,
                remote,
                incoming,
                ..
            } => Some((*id, local.clone(), remote.clone(), *incoming)),
            _ => None,
        })
        .collect()
}

fn debug_texts(ev: &[Event]) -> Vec<String> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Monitor(m) if m.dir == Dir::Debug => Some(m.text.clone()),
            _ => None,
        })
        .collect()
}

fn port_states(ev: &[Event]) -> Vec<ExtModemPortState> {
    ev.iter()
        .filter_map(|e| match e {
            Event::PortExtModem { id, state } if *id == P1 => Some(state.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn outgoing_connect_data_and_delivery() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.connect("N1BOX", &[]).unwrap();
    assert_eq!(
        t.cmds(),
        vec![ExtModemCmd::Connect {
            local: "OE2WAO".into(),
            remote: "N1BOX".into()
        }]
    );
    let ev = t.events();
    assert_eq!(states(&ev, id), vec![(LinkState::Connecting, None)]);
    assert_eq!(
        opened(&ev),
        vec![(id, "OE2WAO".into(), "N1BOX".into(), false)]
    );

    // Rufzeichen mit Leerraum (Treiberzeile) bindet trotzdem.
    t.connected(" N1BOX ", 4);
    let ev = t.events();
    assert_eq!(states(&ev, id), vec![(LinkState::Connected, None)]);
    assert_eq!(
        port_states(&ev),
        vec![ExtModemPortState {
            remote: Some("N1BOX".into()),
            bandwidth: Some(500),
            busy: false,
            buffer: 0
        }]
    );

    let CommandReply::Sent(send) = t.e.send_user(id, "geheim\n").unwrap() else {
        panic!("keine Sende-Id");
    };
    assert_eq!(
        t.cmds(),
        vec![ExtModemCmd::Data {
            session: 4,
            bytes: b"geheim\r".to_vec()
        }]
    );
    t.ev(ExtModemEvent::Buffer(7));
    let ev = t.events();
    assert!(!ev.iter().any(|e| matches!(e, Event::Delivered { .. })));
    assert_eq!(port_states(&ev)[0].buffer, 7);
    t.ev(ExtModemEvent::Buffer(0));
    let ev = t.events();
    assert!(ev
        .iter()
        .any(|e| matches!(e, Event::Delivered { id: i, send: s } if *i == id && *s == send)));

    // Empfang: Text im Terminal, nie Nutzdaten im Monitor.
    t.ev(ExtModemEvent::Data(b"streng geheim\r".to_vec()));
    let ev = t.events();
    let text: String = ev
        .iter()
        .filter_map(|e| match e {
            Event::SessionData { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "streng geheim\n");
    let all = ev
        .iter()
        .filter_map(|e| match e {
            Event::Monitor(m) => Some(m.text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(!all.iter().any(|t| t.contains("geheim")), "{all:?}");

    // Trennen: DISCONNECT, dann DISCONNECTED des Modems.
    t.e.disconnect(id).unwrap();
    assert_eq!(t.cmds(), vec![ExtModemCmd::Disconnect]);
    t.ev(ExtModemEvent::Disconnected);
    let ev = t.events();
    assert_eq!(
        states(&ev, id).last(),
        Some(&(LinkState::Disconnected, Some(DisconnectReason::Local)))
    );
    assert_eq!(port_states(&ev).last().unwrap().remote, None);
}

#[tokio::test]
async fn second_connect_and_digipeaters_are_refused() {
    let mut t = T::new(AcceptMode::All, false);
    assert_eq!(
        t.connect("N1BOX", &["N2DIG".into()]).unwrap_err(),
        "Port KW ist ein Modemport: keine Digipeater möglich"
    );
    assert!(t.cmds().is_empty());
    t.connect("N1BOX", &[]).unwrap();
    // Auch im Aufbau: nur eine Verbindung je Modem.
    assert_eq!(
        t.connect("N3XYZ", &[]).unwrap_err(),
        "Das Modem an Port KW hat schon eine Verbindung"
    );
    t.connected("N1BOX", 1);
    assert_eq!(
        t.connect("N3XYZ", &[]).unwrap_err(),
        "Das Modem an Port KW hat schon eine Verbindung"
    );
    assert_eq!(t.cmds().len(), 1, "nur der erste Aufbau");
}

#[tokio::test(start_paused = true)]
async fn abort_holds_next_connect_until_disconnected() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.connect("N1BOX", &[]).unwrap();
    // Abbruch im Aufbau: ABORT.
    t.e.disconnect(id).unwrap();
    assert_eq!(t.cmds().last(), Some(&ExtModemCmd::Abort));
    let busy = "Das Modem an Port KW beendet noch die letzte Verbindung – bitte gleich noch einmal";
    assert_eq!(t.connect("N1BOX", &[]).unwrap_err(), busy);
    // DISCONNECTED des Modems gibt den Port frei.
    t.ev(ExtModemEvent::Disconnected);
    let id = t.connect("N1BOX", &[]).unwrap();
    t.e.disconnect(id).unwrap();
    assert_eq!(t.connect("N1BOX", &[]).unwrap_err(), busy);
    // Ohne Meldung nach 3 s.
    tokio::time::advance(Duration::from_millis(ABORT_HOLD_MS + 1)).await;
    assert!(t.connect("N1BOX", &[]).is_ok());
}

#[tokio::test]
async fn incoming_accepted_with_greeting_as_data() {
    let mut t = T::with(AcceptMode::All, true, |s| {
        s.texts.ctext_unknown.enabled = true;
        s.texts.ctext_unknown.text = "Willkommen".into();
    });
    t.connected("N5CAL", 9);
    let ev = t.events();
    assert_eq!(
        port_states(&ev).last().and_then(|s| s.remote.clone()),
        Some("N5CAL".into())
    );
    let o = opened(&ev);
    assert_eq!(o.len(), 1, "{ev:?}");
    let (id, local, remote, incoming) = o[0].clone();
    assert_eq!(
        (local.as_str(), remote.as_str(), incoming),
        ("OE2WAO", "N5CAL", true)
    );
    assert_eq!(states(&ev, id), vec![(LinkState::Connected, None)]);
    let greeting = ev.iter().find_map(|e| match e {
        Event::Greeting { text, .. } => Some(text.clone()),
        _ => None,
    });
    let greeting = greeting.expect("Begrüßung");
    assert!(greeting.contains("Willkommen"), "{greeting}");
    let cmds = t.cmds();
    assert!(cmds
        .iter()
        .all(|c| matches!(c, ExtModemCmd::Data { session: 9, .. })));
    let sent = String::from_utf8(data_of(&cmds)).unwrap();
    assert!(sent.contains("Willkommen"), "{sent}");
    assert!(sent.starts_with("[hamterm"), "Kennzeile zuerst: {sent}");
}

#[tokio::test]
async fn incoming_unknown_caller_with_known_only_is_aborted() {
    let mut t = T::new(AcceptMode::Known, true);
    t.connected("N5CAL", 2);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    let ev = t.events();
    assert!(opened(&ev).is_empty());
    assert!(debug_texts(&ev)
        .iter()
        .any(|d| d.starts_with("Verbindungswunsch von N5CAL an OE2WAO abgewiesen")));
    assert_eq!(t.rejected_in_journal(), 1);
    // Die Abweisung hält den nächsten Aufbau, bis das Modem getrennt meldet.
    assert!(t.connect("N1BOX", &[]).is_err());
    t.ev(ExtModemEvent::Disconnected);
    assert!(t.connect("N1BOX", &[]).is_ok());
}

/// Die Engine setzt nichts ARDOP-Eigenes voraus.
#[tokio::test]
async fn vara_port_connect_and_incoming() {
    let port: PortSettings = serde_json::from_value(serde_json::json!({
        "id": 1, "name": "KW",
        "kind": {"type": "external_modem", "modem": "vara_hf", "port": 8300,
                 "bandwidth": 2300, "ptt": "none", "listen": true}
    }))
    .unwrap();
    let mut t = T::with_port(port, AcceptMode::All, false, |_| {});
    let id = t.connect("N1BOX", &[]).unwrap();
    assert_eq!(
        t.cmds(),
        vec![ExtModemCmd::Connect {
            local: "OE2WAO".into(),
            remote: "N1BOX".into()
        }]
    );
    t.events();
    t.connected("N1BOX", 1);
    assert_eq!(states(&t.events(), id), vec![(LinkState::Connected, None)]);

    t.ev(ExtModemEvent::Disconnected);
    t.cmds();
    t.events();
    t.ev(ExtModemEvent::Target("N2XYZ".into()));
    t.connected("N1ABC", 2);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(opened(&t.events()).is_empty());
}

#[tokio::test]
async fn incoming_uses_called_own_call() {
    let mut t = T::with(AcceptMode::All, false, |s| {
        s.calls[0].profiles[0].ssids.push(7);
    });
    t.ev(ExtModemEvent::Target("OE2WAO-7 ".into()));
    t.connected("N5CAL", 3);
    let ev = t.events();
    assert_eq!(opened(&ev)[0].1, "OE2WAO-7");
    // Ohne TARGET: Hauptrufzeichen.
    let id = opened(&ev)[0].0;
    t.e.disconnect(id).unwrap();
    t.ev(ExtModemEvent::Disconnected);
    t.events();
    t.connected("N6CAL", 4);
    assert_eq!(opened(&t.events())[0].1, "OE2WAO");
}

/// Ein Ruf an eine SSID außerhalb des Vorrats (auch SSID 0) wird nicht
/// angenommen, obwohl das Rufzeichen selbst auf dem Port freigegeben ist.
#[tokio::test]
async fn incoming_to_ssid_outside_the_pool_is_aborted() {
    let mut t = T::with(AcceptMode::All, false, |s| {
        s.calls[0].profiles[0].ssids = vec![7];
    });
    t.ev(ExtModemEvent::Target("OE2WAO".into()));
    t.connected("N5CAL", 3);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(opened(&t.events()).is_empty());
    t.ev(ExtModemEvent::Disconnected);
    // Ohne TARGET gilt das erste angemeldete Rufzeichen.
    t.connected("N6CAL", 4);
    assert_eq!(opened(&t.events())[0].1, "OE2WAO-7");
}

#[tokio::test]
async fn invalid_caller_is_aborted() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("??", 3);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(opened(&t.events()).is_empty());
}

#[tokio::test]
async fn collision_ends_own_attempt_and_takes_call_as_incoming() {
    let mut t = T::new(AcceptMode::All, false);
    let own = t.connect("N1BOX", &[]).unwrap();
    t.cmds();
    t.events();
    t.connected("N5CAL", 2);
    let ev = t.events();
    assert_eq!(
        states(&ev, own),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Refused))]
    );
    let o = opened(&ev);
    assert_eq!(o.len(), 1);
    assert_eq!((o[0].2.as_str(), o[0].3), ("N5CAL", true));
    let cmds = t.cmds();
    assert!(!cmds.contains(&ExtModemCmd::Abort), "{cmds:?}");
    assert!(matches!(cmds[0], ExtModemCmd::Data { session: 2, .. }));
    assert_eq!(t.e.modem_session(P1), Some(o[0].0));
}

#[tokio::test]
async fn collision_with_rejected_caller_aborts_it() {
    let mut t = T::new(AcceptMode::Known, true);
    let own = t.connect("N1BOX", &[]).unwrap();
    t.cmds();
    t.events();
    t.connected("N5CAL", 2);
    let ev = t.events();
    assert_eq!(
        states(&ev, own),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Refused))]
    );
    assert!(opened(&ev).is_empty());
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert_eq!(t.e.modem_session(P1), None);
}

#[tokio::test]
async fn port_down_ends_session_with_timeout() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.outgoing("N1BOX");
    t.e.ext_port_lost(P1);
    let ev = t.events();
    assert_eq!(
        states(&ev, id),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Timeout))]
    );
    assert!(debug_texts(&ev).contains(&"Verbindung zum Modem verloren".to_string()));
    assert_eq!(port_states(&ev).last(), Some(&ExtModemPortState::default()));
    assert!(t.cmds().is_empty(), "Port ist weg: kein Auftrag");
}

#[tokio::test]
async fn closing_port_aborts_modem_connection() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.outgoing("N1BOX");
    t.e.drop_port_sessions(P1);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(!t.e.sessions.contains_key(&id));
}

#[tokio::test]
async fn port_state_and_status_lines() {
    let mut t = T::new(AcceptMode::All, false);
    t.ev(ExtModemEvent::Busy(true));
    t.ev(ExtModemEvent::Busy(true));
    t.ev(ExtModemEvent::NewState("ISS".into()));
    t.ev(ExtModemEvent::Fault("kaputt".into()));
    t.ev(ExtModemEvent::Info("Hinweis".into()));
    t.ev(ExtModemEvent::Id(b"N9XYZ JN67 ".to_vec()));
    t.ev(ExtModemEvent::Ptt(true));
    t.ev(ExtModemEvent::Data(vec![1, 2, 3]));
    let ev = t.events();
    assert_eq!(port_states(&ev).len(), 1, "nur bei Änderung");
    assert!(port_states(&ev)[0].busy);
    assert_eq!(
        debug_texts(&ev),
        vec![
            "Modem: Zustand ISS",
            "Modem meldet Fehler: kaputt",
            "Modem: Hinweis",
            "Modem: Kennung N9XYZ JN67",
            "Modem: 3 Byte ohne Verbindung verworfen",
        ]
    );
    assert!(t.cmds().is_empty());
}

#[tokio::test]
async fn frames_are_not_sent_to_a_modem_port() {
    let mut t = T::new(AcceptMode::All, false);
    let f = Frame {
        addr: Address {
            dest: Callsign::parse("APRS").unwrap(),
            src: Callsign::parse("OE2WAO").unwrap(),
            digis: vec![],
            command: true,
        },
        control: Control::UI { pf: false },
        pid: Some(0xF0),
        info: b"x".to_vec(),
    };
    t.e.transmit(P1, &f);
    assert!(t.cmds().is_empty());
    let ev = t.events();
    assert!(!ev
        .iter()
        .any(|e| matches!(e, Event::Monitor(m) if m.dir == Dir::Tx)));
    assert_eq!(
        debug_texts(&ev),
        vec!["Port KW ist ein Modemport: kein AX.25-Frame möglich – Frame verworfen"]
    );
}

fn transfer_states(ev: &[Event]) -> Vec<TransferState> {
    ev.iter()
        .filter_map(|e| match e {
            Event::Transfer { transfer, .. } => Some(transfer.state),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn autobin_receive_over_modem() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 1);
    t.cmds();
    t.events();
    let data: Vec<u8> = (0..=255u8).cycle().take(3000).collect();
    let mut stream = format!("#BIN#{}#bild.bin\r", data.len()).into_bytes();
    stream.extend_from_slice(&data);
    stream.extend_from_slice(b"fertig\r");
    // In Stücken wie vom Datenport.
    for c in stream.chunks(700) {
        t.ev(ExtModemEvent::Data(c.to_vec()));
    }
    let ev = t.events();
    assert_eq!(transfer_states(&ev).last(), Some(&TransferState::Done));
    assert_eq!(std::fs::read(t.dir.path().join("bild.bin")).unwrap(), data);
    let sent = String::from_utf8(data_of(&t.cmds())).unwrap();
    assert!(sent.contains("#OK#"), "{sent}");
}

/// Senden: Das Modem bremst nicht; höchstens das Fenster der Übertragung
/// (4 KiB) ist unbestätigt unterwegs, weiter geht es erst nach `BUFFER 0`.
#[tokio::test]
async fn autobin_send_over_modem_is_bounded_and_complete() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 1);
    t.cmds();
    let src = t.dir.path().join("quelle.bin");
    let file: Vec<u8> = (0..20_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(&src, &file).unwrap();
    t.e.send_file(
        modem_sid(&t),
        &src,
        TxCompression::None,
        TransferProtocol::AutoBin,
    )
    .unwrap();
    let mut wire = data_of(&t.cmds());
    assert!(wire.starts_with(b"#BIN#20000#"), "{wire:?}");
    t.ev(ExtModemEvent::Data(b"#OK#\r".to_vec()));
    let mut rounds = 0;
    loop {
        let chunk = data_of(&t.cmds());
        if chunk.is_empty() {
            break;
        }
        assert!(chunk.len() <= 4096, "{} Byte unbestätigt", chunk.len());
        wire.extend_from_slice(&chunk);
        t.ev(ExtModemEvent::Buffer(chunk.len()));
        t.ev(ExtModemEvent::Buffer(0));
        rounds += 1;
        assert!(rounds < 100);
    }
    assert!(rounds >= 5, "{rounds}");
    let start = wire.iter().position(|&b| b == b'\r').unwrap() + 1;
    assert_eq!(&wire[start..start + file.len()], &file[..]);
    assert_eq!(
        transfer_states(&t.events()).last(),
        Some(&TransferState::Done)
    );
}

/// `#ABORT#` als einzelnes Stück vom Datenport ist Dateiinhalt.
#[tokio::test]
async fn autobin_abort_marker_over_modem_is_data() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 1);
    for part in [&b"#BIN#11#a.bin\r"[..], b"#ABORT#\r", b"abc"] {
        t.ev(ExtModemEvent::Data(part.to_vec()));
    }
    assert_eq!(
        transfer_states(&t.events()).last(),
        Some(&TransferState::Done)
    );
    let got = std::fs::read(t.dir.path().join("a.bin")).unwrap();
    assert_eq!(got, b"#ABORT#\rabc");
}

/// Nach Abbruch des Empfangs: Das Modem zählt keine Frames und liefert mit
/// langen Pausen; der Rest darf trotzdem nicht im Terminal erscheinen.
#[tokio::test(start_paused = true)]
async fn autobin_abort_over_modem_swallows_late_rest() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 1);
    t.ev(ExtModemEvent::Data(b"#BIN#1000#a.bin\r12345".to_vec()));
    t.cmds();
    t.events();
    t.e.abort_transfer(modem_sid(&t)).unwrap();
    assert_eq!(data_of(&t.cmds()), b"#ABORT#\r");
    tokio::time::advance(Duration::from_secs(10)).await;
    t.e.tick();
    t.ev(ExtModemEvent::Data(b"BINAER\r".to_vec()));
    let shown = t
        .events()
        .iter()
        .any(|e| matches!(e, Event::SessionData { text, .. } if text.contains("BINAER")));
    assert!(!shown, "Binärdaten im Terminal");
}

fn modem_sid(t: &T) -> SessionId {
    t.e.modem_session(P1).expect("Modemsitzung")
}

// ---- Mail über Funk: `EngineLink` über einen Modemport ----

use crate::engine::run::ExtOpener;
use crate::engine::start_with_ext;
use crate::mail::radio::bcmsim::BcmSim;
use crate::mail::radio::engine_link::EngineLink;
use crate::mail::radio::link::BoxLink;
use crate::mail::radio::route::parse_route;
use crate::mail::radio::run::{run_radio_sync, RadioOptions};
use crate::settings::{BoxType, MailCharset};
use crate::store::mail::MailFolder;
use crate::store::Store;
use crate::{EngineOptions, PortStatus};
use hamterm_transport::{ExtModemHandle, PortEvent};

/// Text der Sim → Bytes für die Leitung (Latin-1, `\n` → CR).
fn wire(text: &str) -> Vec<u8> {
    text.chars()
        .map(|c| if c == '\n' { b'\r' } else { c as u32 as u8 })
        .collect()
}

fn drain(sim: &mut dyn BoxLink, out: &mut String) -> bool {
    loop {
        match sim.recv(Duration::ZERO) {
            Ok(Some(t)) => out.push_str(&t),
            Ok(None) => return false,
            Err(_) => return true,
        }
    }
}

/// Spielt das Modem samt Gegenstelle: verbindet auf `ARQCALL`, gibt die
/// Daten an die Box (bzw. erst an einen Knoten `node`, der `C OE0BOX-8`
/// beantwortet) und spielt deren Antwort als Datenport-Empfang zurück.
fn modem_peer(
    mut cmds: mpsc::UnboundedReceiver<ExtModemCmd>,
    ev: mpsc::Sender<PortEvent>,
    sim: BcmSim,
    node: Option<&'static str>,
    seen: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let send = |e: ExtModemEvent| {
            let _ = ev.blocking_send(PortEvent::ExtModem(e));
        };
        let _ = ev.blocking_send(PortEvent::Up);
        let mut sim = Some(sim);
        let mut link: Option<Box<dyn BoxLink + Send>> = None;
        let mut line = String::new();
        while !stop.load(Ordering::Relaxed) {
            let cmd = match cmds.try_recv() {
                Ok(c) => c,
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(_) => return,
            };
            seen.lock().unwrap().push(match &cmd {
                ExtModemCmd::Data { .. } => "Data".into(),
                c => format!("{c:?}"),
            });
            match cmd {
                ExtModemCmd::Connect { remote, .. } => {
                    // Funkzeit: die Engine nimmt inzwischen den Abgriff an.
                    std::thread::sleep(Duration::from_millis(50));
                    send(ExtModemEvent::Connected {
                        remote,
                        bandwidth: Some(500),
                        session: 1,
                    });
                    if node.is_some() {
                        send(ExtModemEvent::Data(b"OE0NOD Testknoten\r=>".to_vec()));
                    } else {
                        let mut l: Box<dyn BoxLink + Send> = Box::new(sim.take().unwrap().link());
                        let mut out = String::new();
                        drain(l.as_mut(), &mut out);
                        send(ExtModemEvent::Data(wire(&out)));
                        link = Some(l);
                    }
                }
                ExtModemCmd::Data { bytes, .. } => {
                    send(ExtModemEvent::Buffer(bytes.len()));
                    send(ExtModemEvent::Buffer(0));
                    if let Some(l) = link.as_mut() {
                        let mut out = String::new();
                        let closed = l.send_raw(&bytes).is_err() || drain(l.as_mut(), &mut out);
                        if !out.is_empty() {
                            send(ExtModemEvent::Data(wire(&out)));
                        }
                        if closed {
                            send(ExtModemEvent::Disconnected);
                            link = None;
                        }
                        continue;
                    }
                    line.extend(bytes.iter().map(|&c| c as char));
                    while let Some(i) = line.find('\r') {
                        let l: String = line.drain(..=i).collect();
                        let l = l.trim().to_string();
                        seen.lock().unwrap().push(format!("Knoten: {l}"));
                        if !l.eq_ignore_ascii_case("c oe0box-8") {
                            send(ExtModemEvent::Data(b"=>".to_vec()));
                            continue;
                        }
                        let mut b: Box<dyn BoxLink + Send> = Box::new(sim.take().unwrap().link());
                        let mut out = String::from("\n*** connected to OE0BOX-8\n");
                        drain(b.as_mut(), &mut out);
                        send(ExtModemEvent::Data(wire(&out)));
                        link = Some(b);
                    }
                }
                ExtModemCmd::Disconnect | ExtModemCmd::Abort => {
                    link = None;
                    send(ExtModemEvent::Disconnected);
                }
                ExtModemCmd::Listen(_) => {}
            }
        }
    })
}

fn mail_over_modem(via: &str, node: Option<&'static str>) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let s = settings(AcceptMode::All, tmp.path());
    let (ctx, crx) = mpsc::unbounded_channel();
    let (etx, erx) = mpsc::channel(64);
    let slot = Arc::new(Mutex::new(Some(ExtModemHandle {
        id: P1,
        tx: ctx,
        rx: erx,
    })));
    let opener: ExtOpener = Box::new(move |_cfg| {
        let h = slot.lock().unwrap().take().expect("nur einmal geöffnet");
        Box::pin(async move { h })
    });
    let mut sim = BcmSim::new("OE2WAO", "OE0BOX").personal(
        3,
        ')',
        "N5ZYX",
        "29.11.26",
        "16:38",
        "Testnachricht",
        "Dies ist ein Test.\nZweite Zeile.",
        "TB[OE0BOX01Z",
    );
    if let Some(n) = node {
        sim = sim.behind_node(n);
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let h = start_with_ext(s, EngineOptions::default(), opener);
    let mut rx = h.subscribe();
    let peer = modem_peer(crx, etx, sim, node, seen.clone(), stop.clone());
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        assert!(std::time::Instant::now() < end, "Port nicht bereit");
        match rx.try_recv() {
            Ok(Event::Port {
                status: PortStatus::Up,
                ..
            }) => break,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    let route = parse_route(via, "OE0BOX-8").unwrap();
    let abort = AtomicBool::new(false);
    let (mut link, _sid) =
        EngineLink::connect(&h, P1, 1, &route, MailCharset::Latin1, &abort, &|_| {}).unwrap();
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
    let mails = store
        .mail_of("OE2WAO")
        .list(MailFolder::Inbox, "", "", 100)
        .unwrap();
    assert_eq!(mails.len(), 1);
    assert_eq!(mails[0].subject, "Testnachricht");
    link.close();
    stop.store(true, Ordering::Relaxed);
    drop(h);
    let _ = peer.join();
    let v = seen.lock().unwrap().clone();
    v
}

#[test]
fn mail_sync_over_modem_direct() {
    let seen = mail_over_modem("", None);
    assert_eq!(
        seen[0],
        format!(
            "{:?}",
            ExtModemCmd::Connect {
                local: "OE2WAO".into(),
                remote: "OE0BOX-8".into()
            }
        )
    );
    assert!(seen.iter().any(|s| s == "Data"));
}

#[test]
fn mail_sync_over_modem_via_node() {
    let seen = mail_over_modem("OE0NOD", Some("OE0NOD"));
    assert_eq!(
        seen[0],
        format!(
            "{:?}",
            ExtModemCmd::Connect {
                local: "OE2WAO".into(),
                remote: "OE0NOD".into()
            }
        )
    );
    assert!(seen.contains(&"Knoten: C OE0BOX-8".to_string()), "{seen:?}");
}

// ---- Fix-Runde 1 ----

/// Modem weg im Aufbau: Sitzung endet `Timeout`, kein Auftrag an den toten
/// Treiber, keine Sperre für den nächsten Aufbau.
#[tokio::test]
async fn port_lost_while_connecting_ends_without_abort_or_hold() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.connect("N1BOX", &[]).unwrap();
    t.cmds();
    t.events();
    t.e.ext_port_lost(P1);
    let ev = t.events();
    assert_eq!(
        states(&ev, id),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Timeout))]
    );
    assert!(debug_texts(&ev).contains(&"Verbindung zum Modem verloren".to_string()));
    assert!(t.cmds().is_empty());
    assert!(t.connect("N1BOX", &[]).is_ok());
}

/// Eigener Aufbau abgelehnt (`DISCONNECTED`): Das ABORT darauf geht noch
/// hinaus, sperrt den Port aber nicht.
#[tokio::test]
async fn refused_attempt_does_not_hold_the_port() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.connect("N1BOX", &[]).unwrap();
    t.cmds();
    t.events();
    t.ev(ExtModemEvent::Disconnected);
    assert_eq!(
        states(&t.events(), id),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Refused))]
    );
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(t.connect("N1BOX", &[]).is_ok());
}

/// Wiederholtes `CONNECTED` derselben Verbindung beendet nichts.
#[tokio::test]
async fn repeated_connected_is_ignored() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.outgoing("N1BOX");
    t.connected("N1BOX", 1);
    let ev = t.events();
    assert!(states(&ev, id).is_empty(), "{ev:?}");
    assert!(opened(&ev).is_empty());
    assert!(t.cmds().is_empty());
    assert_eq!(t.e.modem_session(P1), Some(id));
    // Eingehend ebenso: keine zweite Begrüßung.
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 3);
    let id = opened(&t.events())[0].0;
    t.cmds();
    t.connected("N5CAL", 3);
    let ev = t.events();
    assert!(
        opened(&ev).is_empty() && states(&ev, id).is_empty(),
        "{ev:?}"
    );
    assert!(t.cmds().is_empty());
}

/// Sanftes Trennen wartet, solange der Puffer des Modems sinkt; ohne
/// Fortschritt nach 120 s wird getrennt.
#[tokio::test(start_paused = true)]
async fn graceful_disconnect_waits_while_buffer_decreases() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.outgoing("N1BOX");
    t.e.send_user(id, &"x".repeat(999)).unwrap();
    t.ev(ExtModemEvent::Buffer(1000));
    t.cmds();
    t.e.disconnect(id).unwrap();
    assert!(t.cmds().is_empty(), "wartet auf die Daten");
    for left in [800, 600, 400, 200] {
        tokio::time::advance(Duration::from_secs(100)).await;
        t.e.tick();
        t.ev(ExtModemEvent::Buffer(left));
        assert!(t.cmds().is_empty(), "noch {left} Byte");
    }
    t.ev(ExtModemEvent::Buffer(0));
    assert_eq!(t.cmds(), vec![ExtModemCmd::Disconnect]);
    t.ev(ExtModemEvent::Disconnected);
    t.events();

    // Ohne Fortschritt: nach 120 s getrennt.
    let id = t.outgoing("N1BOX");
    t.e.send_user(id, "abc\n").unwrap();
    t.ev(ExtModemEvent::Buffer(4));
    t.cmds();
    t.e.disconnect(id).unwrap();
    tokio::time::advance(Duration::from_secs(119)).await;
    t.e.tick();
    assert!(t.cmds().is_empty());
    tokio::time::advance(Duration::from_secs(2)).await;
    t.e.tick();
    assert_eq!(t.cmds(), vec![ExtModemCmd::Disconnect]);
    assert!(debug_texts(&t.events())
        .contains(&"Modem sendet seit 120 s nichts mehr – Verbindung wird getrennt".to_string()));
}

/// YAPP über eine langsame Strecke: Der Puffer sinkt nur alle 60 s um
/// gut einen Block, die ganze Übertragung dauert weit über 120 s und
/// gelingt trotzdem (Zustellung nach Fortschritt, nicht erst bei `BUFFER 0`).
#[tokio::test(start_paused = true)]
async fn slow_yapp_send_survives_long_transfer() {
    let mut t = T::new(AcceptMode::All, false);
    t.connected("N5CAL", 1);
    t.cmds();
    let src = t.dir.path().join("a.bin");
    std::fs::write(&src, vec![0x55u8; 10_000]).unwrap();
    let id = modem_sid(&t);
    t.e.send_file(id, &src, TxCompression::None, TransferProtocol::Yapp)
        .unwrap();
    let mut handed = data_of(&t.cmds()).len();
    let mut aired = 0usize;
    // RR → HD, RF → Daten.
    t.ev(ExtModemEvent::Data(vec![0x06, 0x01]));
    handed += data_of(&t.cmds()).len();
    t.ev(ExtModemEvent::Data(vec![0x06, 0x02]));
    let t0 = tokio::time::Instant::now();
    let mut ef = false;
    for _ in 0..500 {
        let cmds = t.cmds();
        // EF steht womöglich am Ende eines zusammengefassten Auftrags.
        ef |= data_of(&cmds).ends_with(&[3, 1]);
        handed += data_of(&cmds).len();
        if ef && aired >= handed {
            break;
        }
        tokio::time::advance(Duration::from_secs(60)).await;
        t.e.tick();
        aired = (aired + 300).min(handed);
        t.ev(ExtModemEvent::Buffer(handed - aired));
    }
    assert!(ef, "EF nicht gesendet");
    assert!(
        t0.elapsed() > Duration::from_secs(600),
        "{:?}",
        t0.elapsed()
    );
    // AF → ET, AT → fertig.
    t.ev(ExtModemEvent::Data(vec![0x06, 0x03]));
    t.ev(ExtModemEvent::Data(vec![0x06, 0x04]));
    let states = transfer_states(&t.events());
    assert!(!states.contains(&TransferState::Failed), "{states:?}");
    assert_eq!(states.last(), Some(&TransferState::Done));
}

// ---- Abschlussrunde ----

/// //COMP an: 20 KB werden in Stücken zu höchstens 255 Byte gepackt. Sie
/// gehen zusammengefasst als ein Auftrag ans Modem (kein Überlauf), alle
/// Bytes in Reihenfolge; ein sofortiges Trennen danach kommt an.
#[tokio::test]
async fn large_compressed_send_is_one_command_and_abort_follows() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.outgoing("N1BOX");
    t.e.set_compression(id, true).unwrap();
    let first = t.cmds();
    assert_eq!(data_of(&first), b"//COMP 1\r");
    let text: String = (0..20_000u32)
        .map(|i| char::from(b'a' + (i * 7 % 26) as u8))
        .collect();
    t.e.send_user(id, &text).unwrap();
    let cmds = t.cmds();
    assert_eq!(cmds.len(), 1, "ein Auftrag statt vieler Stücke");
    let wire = data_of(&cmds);
    let SessionLink::Modem(m) = &t.e.sessions[&id].link else {
        panic!("keine Modemsitzung");
    };
    assert_eq!(
        m.stats().tx_bytes,
        (9 + wire.len()) as u64,
        "alle Bytes übergeben"
    );
    // Erst sanft (wartet auf die Daten), dann sofort.
    t.e.disconnect(id).unwrap();
    t.e.disconnect(id).unwrap();
    assert_eq!(t.cmds().last(), Some(&ExtModemCmd::Abort));
}

/// ardopcf meldet einen gescheiterten Ruf womöglich nur mit `NEWSTATE DISC`.
/// Danach ist das Modem frei: Der nächste Ruf wartet nur kurz.
#[tokio::test(start_paused = true)]
async fn newstate_disc_ends_a_connect_attempt_as_refused() {
    let mut t = T::new(AcceptMode::All, false);
    let id = t.connect("N1BOX", &[]).unwrap();
    t.cmds();
    t.events();
    t.ev(ExtModemEvent::NewState("ISS".into()));
    t.ev(ExtModemEvent::NewState(" disc ".into()));
    assert_eq!(
        states(&t.events(), id),
        vec![(LinkState::Disconnected, Some(DisconnectReason::Refused))]
    );
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    assert!(t.connect("N1BOX", &[]).is_err());
    tokio::time::advance(Duration::from_millis(DISC_HOLD_MS + 1)).await;
    let id = t.connect("N1BOX", &[]).unwrap();
    t.e.disconnect(id).unwrap();
    t.cmds();
    // Bei bestehender Verbindung nur eine Zustandsmeldung.
    let id = {
        t.ev(ExtModemEvent::Disconnected);
        t.outgoing("N1BOX")
    };
    t.ev(ExtModemEvent::NewState("DISC".into()));
    assert!(states(&t.events(), id).is_empty());
    assert!(t.cmds().is_empty());
}

/// Eingehend abgeschaltet: Ein Ruf, den das Modem trotzdem meldet, wird
/// sofort abgebrochen.
#[tokio::test]
async fn incoming_is_aborted_when_the_port_does_not_listen() {
    let mut t = T::with(AcceptMode::All, false, |s| {
        if let crate::settings::PortKind::ExternalModem { listen, .. } = &mut s.ports[0].kind {
            *listen = false;
        }
    });
    t.connected("N5CAL", 2);
    assert_eq!(t.cmds(), vec![ExtModemCmd::Abort]);
    let ev = t.events();
    assert!(opened(&ev).is_empty());
    assert!(debug_texts(&ev)
        .contains(&"Verbindungswunsch von N5CAL abgewiesen: Port nimmt keine Rufe an".to_string()));
    // Die Portanzeige zeigt den Abgewiesenen nicht als verbunden.
    assert!(port_states(&ev).iter().all(|s| s.remote.is_none()));
}

/// Bake und APRS gehen nie über einen Modemport, auch wenn eine ältere
/// Einstellung ihn noch nennt.
#[tokio::test]
async fn no_beacon_or_aprs_on_a_modem_port() {
    let mut t = T::new(AcceptMode::All, false);
    let profile = t.e.settings.calls[0].profiles[0].id;
    let spec = crate::engine::BeaconSpec {
        port: P1,
        profile,
        ssid: 0,
        dest: "BEACON".into(),
        via: Vec::new(),
        text: "Test".into(),
    };
    assert_eq!(
        t.e.beacon(spec, None).unwrap_err(),
        "Port KW ist ein Modemport: keine Bake möglich"
    );
    assert!(t.cmds().is_empty());

    t.e.settings.aprs.profile = profile;
    t.e.settings.aprs.ssid = 0;
    t.e.settings.aprs.tx_ports = vec![P1.0];
    t.e.settings.aprs.net_enabled = false;
    let what = t.e.aprs_setup().unwrap_err();
    assert!(what.contains(&"port_not_assigned".to_string()), "{what:?}");
}

/// Rufzeichen OE0ABC mit den SSIDs `pool` auf dem Modemport.
fn gateway_rig(pool: &[u8]) -> T {
    T::with(AcceptMode::All, false, |s| {
        s.calls.clear();
        s.set_single_call_on("OE0ABC", 0, P1);
        s.calls[0].profiles[0].ssids = pool.to_vec();
    })
}

fn first_connect(t: &mut T) -> Option<(String, String)> {
    t.cmds().into_iter().find_map(|c| match c {
        ExtModemCmd::Connect { local, remote } => Some((local, remote)),
        _ => None,
    })
}

#[tokio::test]
async fn gateway_connect_uses_given_local_call() {
    let mut t = gateway_rig(&[0, 5]);
    t.e.connect_gateway(P1, 1, "OE0RMS", &[], Some("OE0ABC-5"))
        .unwrap();
    assert_eq!(
        first_connect(&mut t),
        Some(("OE0ABC-5".into(), "OE0RMS".into()))
    );
}

#[tokio::test]
async fn gateway_connect_rejects_local_outside_pool() {
    let mut t = gateway_rig(&[5]);
    // SSID nicht im Pool, fremdes Grundrufzeichen, kein Rufzeichen.
    for local in ["OE0ABC", "OE0RMS-5", "??"] {
        let err =
            t.e.connect_gateway(P1, 1, "OE0RMS", &[], Some(local))
                .unwrap_err();
        assert_eq!(
            err,
            format!("Rufzeichen {local} ist auf Port KW nicht eingerichtet")
        );
    }
    assert_eq!(first_connect(&mut t), None);
}

#[tokio::test]
async fn gateway_connect_none_keeps_pool_choice() {
    let mut a = gateway_rig(&[5, 7]);
    a.e.connect_gateway(P1, 1, "OE0RMS", &[], None).unwrap();
    let mut b = gateway_rig(&[5, 7]);
    b.connect("OE0RMS", &[]).unwrap();
    let got = first_connect(&mut a);
    assert_eq!(got, Some(("OE0ABC-5".into(), "OE0RMS".into())));
    assert_eq!(got, first_connect(&mut b));
}

/// Eine Sitzung je Modemport gilt auch für die Gateway-Sitzung.
#[tokio::test]
async fn terminal_connect_refused_while_gateway_session() {
    let mut t = gateway_rig(&[0]);
    t.e.connect_gateway(P1, 1, "OE0RMS", &[], Some("OE0ABC"))
        .unwrap();
    t.connected("OE0RMS", 1);
    assert_eq!(
        t.connect("OE0RMS-10", &[]).unwrap_err(),
        "Das Modem an Port KW hat schon eine Verbindung"
    );
}

/// Umgekehrt: Steht eine Terminal-Verbindung, weist das Modem auch die
/// Gateway-Sitzung ab.
#[tokio::test]
async fn gateway_session_refused_while_terminal_connected() {
    let mut t = gateway_rig(&[0, 5]);
    t.outgoing("OE0RMS-10");
    assert_eq!(
        t.e.connect_gateway(P1, 1, "OE0RMS", &[], Some("OE0ABC-5"))
            .unwrap_err(),
        "Das Modem an Port KW hat schon eine Verbindung"
    );
    assert_eq!(first_connect(&mut t), None);
}

#[tokio::test]
async fn modem_port_is_reported() {
    let t = gateway_rig(&[0]);
    assert!(t.e.is_modem_port(P1));
    assert!(!t.e.is_modem_port(PortId(9)));
}

// ---- Winlink über ein Funkmodem (W3): B2F-Abgleich über `connect_gateway` ----

use crate::mail::winlink::b2f::{Credentials as WlCredentials, SessionParams};
use crate::mail::winlink::cmssim::CmsState;
use crate::mail::winlink::link::{ByteLink, LinkError};
use crate::mail::winlink::message::{new_mid, WlMessage};
use crate::mail::winlink::packet::{connect_gateway, modem_wait};
use crate::mail::winlink::sync::sync_with;
use crate::Command;
use hamterm_transport::ExtModemType;

const WL_PW: &str = "Geheim-123";
const RMS: &str = "OE0RMS-10";
const BUSY: &str =
    "Das Modem an Port KW beendet noch die letzte Verbindung – bitte gleich noch einmal";

/// Verhalten des nachgebauten Modems.
#[derive(Clone, Default)]
struct ModemSim {
    /// Ein `Connect` zum RMS wird verbunden (sonst bleibt es still).
    answer: bool,
    /// Auf `Disconnect`/`Abort` folgt `DISCONNECTED` (sonst still).
    confirm_disc: bool,
    /// Ab den ersten Daten einer Nachricht (B2F-Kopf `SOH`) sendet das
    /// Modem nichts mehr aus: `BUFFER` wächst, nie `BUFFER 0`, nichts geht
    /// ans RMS. Dabei wird dieses Kennzeichen gesetzt (Abbruch des Nutzers).
    stall: Option<Arc<AtomicBool>>,
    /// Ist das RMS fertig, meldet das Modem von sich aus `DISCONNECTED` (das
    /// RMS trennt zuerst) und setzt dieses Kennzeichen.
    rms_disc: Option<Arc<AtomicBool>>,
}

/// Spielt das Modem samt RMS: verbindet auf `ARQCALL` zu [`RMS`], reicht die
/// Daten an den Gateway-Simulator vor `cms` und dessen Antworten als
/// Datenport-Empfang zurück; jede Aussendung meldet `BUFFER n`, dann
/// `BUFFER 0`. Andere Gegenstellen werden nur verbunden.
fn rms_modem(
    mut cmds: mpsc::UnboundedReceiver<ExtModemCmd>,
    ev: mpsc::Sender<PortEvent>,
    cms: CmsState,
    sim: ModemSim,
    seen: Arc<Mutex<Vec<ExtModemCmd>>>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let send = |e: ExtModemEvent| {
            let _ = ev.blocking_send(PortEvent::ExtModem(e));
        };
        let _ = ev.blocking_send(PortEvent::Up);
        let mut gw: Option<crate::mail::winlink::cmssim::GatewaySim> = None;
        let mut session = 0;
        // Im Modem liegende, nicht ausgesendete Bytes (`stall`).
        let mut stalled: Option<usize> = None;
        while !stop.load(Ordering::Relaxed) {
            if let Some(g) = gw.as_mut() {
                match g.recv(Duration::ZERO) {
                    Ok(Some(d)) => send(ExtModemEvent::Data(d)),
                    Ok(None) => {}
                    // Das RMS ist fertig; getrennt wird auf Wunsch von hamterm,
                    // außer mit `rms_disc`.
                    Err(_) => {
                        gw = None;
                        if let Some(flag) = &sim.rms_disc {
                            send(ExtModemEvent::Disconnected);
                            flag.store(true, Ordering::Relaxed);
                        }
                    }
                }
            }
            let cmd = match cmds.try_recv() {
                Ok(c) => c,
                Err(mpsc::error::TryRecvError::Empty) => {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(_) => return,
            };
            seen.lock().unwrap().push(match &cmd {
                ExtModemCmd::Data { .. } => ExtModemCmd::Data {
                    session: 0,
                    bytes: Vec::new(),
                },
                c => c.clone(),
            });
            match cmd {
                ExtModemCmd::Connect { remote, .. } => {
                    if remote == RMS && !sim.answer {
                        continue;
                    }
                    session += 1;
                    send(ExtModemEvent::Connected {
                        remote: remote.clone(),
                        bandwidth: Some(500),
                        session,
                    });
                    if remote == RMS {
                        gw = Some(cms.gateway(Duration::ZERO));
                    }
                }
                ExtModemCmd::Data { bytes, .. } => {
                    if let Some(flag) = &sim.stall {
                        if stalled.is_none() && bytes.first() == Some(&0x01) {
                            stalled = Some(0);
                            flag.store(true, Ordering::Relaxed);
                        }
                    }
                    if let Some(n) = stalled.as_mut() {
                        *n += bytes.len();
                        send(ExtModemEvent::Buffer(*n));
                        continue;
                    }
                    send(ExtModemEvent::Buffer(bytes.len()));
                    send(ExtModemEvent::Buffer(0));
                    if let Some(g) = gw.as_mut() {
                        let _ = g.send(&bytes);
                    }
                }
                ExtModemCmd::Disconnect | ExtModemCmd::Abort => {
                    gw = None;
                    stalled = None;
                    if sim.confirm_disc {
                        send(ExtModemEvent::Disconnected);
                    }
                }
                ExtModemCmd::Listen(_) => {}
            }
        }
    })
}

struct WlRig {
    h: crate::EngineHandle,
    cms: CmsState,
    seen: Arc<Mutex<Vec<ExtModemCmd>>>,
    stop: Arc<AtomicBool>,
    peer: Option<std::thread::JoinHandle<()>>,
    _tmp: tempfile::TempDir,
}

impl Drop for WlRig {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(p) = self.peer.take() {
            let _ = p.join();
        }
    }
}

impl WlRig {
    /// Engine mit Modemport `port`; das Rufzeichen OE2WAO hat dort die
    /// SSIDs 0 und 5 (Terminal-Connects nehmen OE2WAO, Winlink OE2WAO-5).
    fn start(port: PortSettings, sim: ModemSim) -> WlRig {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = settings(AcceptMode::All, tmp.path());
        s.ports.retain(|p| p.id != P1);
        s.ports.push(port);
        s.calls[0].profiles[0].ssids = vec![0, 5];
        let (ctx, crx) = mpsc::unbounded_channel();
        let (etx, erx) = mpsc::channel(256);
        let slot = Arc::new(Mutex::new(Some(ExtModemHandle {
            id: P1,
            tx: ctx,
            rx: erx,
        })));
        let opener: ExtOpener = Box::new(move |_cfg| {
            let h = slot.lock().unwrap().take().expect("nur einmal geöffnet");
            Box::pin(async move { h })
        });
        let cms = CmsState::default();
        cms.add_account("OE2WAO", WL_PW);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let h = start_with_ext(s, EngineOptions::default(), opener);
        let mut rx = h.subscribe();
        let peer = rms_modem(crx, etx, cms.clone(), sim, seen.clone(), stop.clone());
        let end = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            assert!(std::time::Instant::now() < end, "Port nicht bereit");
            match rx.try_recv() {
                Ok(Event::Port {
                    status: PortStatus::Up,
                    ..
                }) => break,
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        }
        WlRig {
            h,
            cms,
            seen,
            stop,
            peer: Some(peer),
            _tmp: tmp,
        }
    }

    fn seen(&self) -> Vec<ExtModemCmd> {
        self.seen.lock().unwrap().clone()
    }

    /// Terminal-Connect wie aus einem Tab.
    fn terminal_connect(&self, remote: &str) -> Result<CommandReply, String> {
        self.h.command(Command::Connect {
            port: P1,
            profile: 1,
            remote: remote.into(),
            via: vec![],
        })
    }

    /// Wartet, bis das Modem einen Aufbau zu `remote` bekommt; dessen `local`.
    fn connect_seen(&self, remote: &str, nth: usize) -> String {
        let end = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let locals: Vec<String> = self
                .seen()
                .into_iter()
                .filter_map(|c| match c {
                    ExtModemCmd::Connect { local, remote: r } if r == remote => Some(local),
                    _ => None,
                })
                .collect();
            if let Some(l) = locals.get(nth) {
                return l.clone();
            }
            assert!(std::time::Instant::now() < end, "kein Aufbau zu {remote}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn wl_creds() -> WlCredentials {
    WlCredentials {
        call: "OE2WAO".into(),
        password: zeroize::Zeroizing::new(WL_PW.into()),
    }
}

/// Abgleich über das Funkmodem `port` (Modemart `kind`): eine Mail hin,
/// eine zurück; danach `Disconnect`, das Modem ist für das Terminal frei,
/// und dessen Aufbau ruft wieder mit dem Rufzeichen des Ports.
fn winlink_sync_over(port: PortSettings, kind: ExtModemType) {
    let rig = WlRig::start(
        port,
        ModemSim {
            answer: true,
            confirm_disc: true,
            stall: None,
            rms_disc: None,
        },
    );
    rig.cms.deliver(
        "OE2WAO",
        WlMessage {
            mid: "RMSTEST00001".into(),
            date_ms: 1_764_999_960_000,
            msg_type: "Private".into(),
            from: "OE0ABC".into(),
            to: vec!["OE2WAO".into()],
            cc: vec![],
            subject: "Über das Funkmodem".into(),
            mbo: "OE0ABC".into(),
            body: b"Hallo ueber das Modem\r\n".to_vec(),
            files: vec![],
        },
    );
    let store = Store::open_memory().unwrap();
    let mid = new_mid();
    let raw = "From: OE2WAO\nTo: OE0ABC\nSubject: Hinaus\nMIME-Version: 1.0\n\
               Content-Type: text/plain; charset=utf-8\n\nText hinaus\n";
    store
        .winlink_of("OE2WAO")
        .queue_mime("OE0ABC", "Hinaus", raw.as_bytes(), &mid)
        .unwrap();

    let route = parse_route("", RMS).unwrap();
    let abort = AtomicBool::new(false);
    let mut link =
        connect_gateway(&rig.h, P1, 1, &route, &abort, &|_| {}, Some("OE2WAO-5")).unwrap();
    let rep = sync_with(
        &store,
        "OE2WAO",
        &wl_creds(),
        &mut link,
        &SessionParams::modem(modem_wait(kind)),
    );
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!((rep.sent, rep.received), (1, 1), "{rep:?}");
    let got = rig.cms.received("OE2WAO");
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].mid, mid);
    assert_eq!(rig.cms.pending("OE2WAO"), 0);
    let inbox = store
        .winlink_of("OE2WAO")
        .list(MailFolder::Inbox, "", 50)
        .unwrap();
    assert_eq!(inbox.len(), 1);
    assert_eq!(inbox[0].subject, "Über das Funkmodem");
    // Die Sitzung meldet sich mit dem Winlink-Rufzeichen.
    assert_eq!(rig.connect_seen(RMS, 0), "OE2WAO-5");

    let t0 = std::time::Instant::now();
    link.close();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    let seen = rig.seen();
    let last_data = seen
        .iter()
        .rposition(|c| matches!(c, ExtModemCmd::Data { .. }))
        .expect("Daten gesendet");
    assert_eq!(
        seen[last_data + 1..],
        [ExtModemCmd::Disconnect],
        "nach den Daten nur DISCONNECT: {seen:?}"
    );

    // Das Terminal bekommt das Modem sofort wieder, mit dem Rufzeichen des
    // Ports (Pool), nicht mit dem der Winlink-Sitzung.
    assert!(matches!(
        rig.terminal_connect("OE0ABC"),
        Ok(CommandReply::Session(_))
    ));
    assert_eq!(rig.connect_seen("OE0ABC", 0), "OE2WAO");
}

#[test]
fn winlink_sync_over_simulated_ardop() {
    winlink_sync_over(ext_port(), ExtModemType::Ardop);
}

#[test]
fn winlink_sync_over_simulated_vara_hf() {
    let port: PortSettings = serde_json::from_value(serde_json::json!({
        "id": 1, "name": "KW",
        "kind": {"type": "external_modem", "modem": "vara_hf", "port": 8300,
                 "bandwidth": 2300, "ptt": "none", "listen": true}
    }))
    .unwrap();
    winlink_sync_over(port, ExtModemType::VaraHf);
}

/// Abbruch, während das RMS noch nicht antwortet: `ABORT` geht hinaus, ein
/// Terminal-Connect wartet die Sperre ab (das Modem meldet hier kein
/// `DISCONNECTED`) und ruft danach mit dem Rufzeichen des Ports.
#[test]
fn winlink_abort_during_connect_leaves_modem_usable() {
    let rig = WlRig::start(
        ext_port(),
        ModemSim {
            answer: false,
            confirm_disc: false,
            stall: None,
            rms_disc: None,
        },
    );
    let route = parse_route("", RMS).unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let flag = abort.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        flag.store(true, Ordering::Relaxed);
    });
    let t0 = std::time::Instant::now();
    let err = connect_gateway(&rig.h, P1, 1, &route, &abort, &|_| {}, Some("OE2WAO-5"))
        .err()
        .expect("Abbruch erwartet");
    t.join().unwrap();
    assert!(
        matches!(err, crate::mail::radio::link::RadioError::Aborted),
        "{err:?}"
    );
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert_eq!(rig.connect_seen(RMS, 0), "OE2WAO-5");
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while !rig.seen().contains(&ExtModemCmd::Abort) {
        assert!(
            std::time::Instant::now() < end,
            "kein ABORT: {:?}",
            rig.seen()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!rig.seen().contains(&ExtModemCmd::Disconnect));
    // Gleich danach: Sperre.
    assert_eq!(rig.terminal_connect("OE0ABC").unwrap_err(), BUSY);
    // Nach der Sperre frei, mit dem Rufzeichen des Ports.
    std::thread::sleep(Duration::from_millis(ABORT_HOLD_MS + 200));
    assert!(matches!(
        rig.terminal_connect("OE0ABC"),
        Ok(CommandReply::Session(_))
    ));
    assert_eq!(rig.connect_seen("OE0ABC", 0), "OE2WAO");
}

/// Abbruch mitten in der Übertragung: Das Modem hat die Nachricht noch im
/// Puffer (`BUFFER` > 0) und meldet auf nichts `DISCONNECTED`. Der Abgleich
/// endet trotzdem gleich, `ABORT` geht hinaus, die Mail bleibt im
/// Postausgang, und nach der Sperre ruft das Terminal mit dem Rufzeichen
/// des Ports.
#[test]
fn winlink_abort_during_transfer_leaves_modem_usable() {
    let abort = Arc::new(AtomicBool::new(false));
    let rig = WlRig::start(
        ext_port(),
        ModemSim {
            answer: true,
            confirm_disc: false,
            stall: Some(abort.clone()),
            rms_disc: None,
        },
    );
    let store = Store::open_memory().unwrap();
    let raw = "From: OE2WAO\nTo: OE0ABC\nSubject: Bleibt liegen\nMIME-Version: 1.0\n\
               Content-Type: text/plain; charset=utf-8\n\nText bleibt liegen\n";
    store
        .winlink_of("OE2WAO")
        .queue_mime("OE0ABC", "Bleibt liegen", raw.as_bytes(), &new_mid())
        .unwrap();
    let route = parse_route("", RMS).unwrap();
    let mut link =
        connect_gateway(&rig.h, P1, 1, &route, &abort, &|_| {}, Some("OE2WAO-5")).unwrap();
    let t0 = std::time::Instant::now();
    let rep = sync_with(
        &store,
        "OE2WAO",
        &wl_creds(),
        &mut link,
        &SessionParams::modem(modem_wait(ExtModemType::Ardop)),
    );
    link.close();
    assert!(abort.load(Ordering::Relaxed), "Nachricht nie gesendet");
    assert!(rep.error.is_some(), "{rep:?}");
    assert_eq!(rep.sent, 0, "{rep:?}");
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert!(rig.cms.received("OE2WAO").is_empty());
    let out = store
        .winlink_of("OE2WAO")
        .list(MailFolder::Outbox, "", 50)
        .unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].subject, "Bleibt liegen");
    // Das Modem liest Aufträge in seinem eigenen Takt.
    let end = std::time::Instant::now() + Duration::from_secs(5);
    while !rig.seen().contains(&ExtModemCmd::Abort) {
        assert!(
            std::time::Instant::now() < end,
            "kein ABORT: {:?}",
            rig.seen()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    // Gleich danach: Sperre; nach der Sperre frei.
    assert_eq!(rig.terminal_connect("OE0ABC").unwrap_err(), BUSY);
    std::thread::sleep(Duration::from_millis(ABORT_HOLD_MS + 200));
    assert!(matches!(
        rig.terminal_connect("OE0ABC"),
        Ok(CommandReply::Session(_))
    ));
    assert_eq!(rig.connect_seen("OE0ABC", 0), "OE2WAO");
}

/// Leitung, deren `close` nichts tut.
struct KeepOpen<'a>(&'a mut dyn ByteLink);

impl ByteLink for KeepOpen<'_> {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        self.0.send(data)
    }
    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        self.0.recv(wait)
    }
    fn close(&mut self) {}
}

/// Das RMS trennt nach dem Ende der B2F-Sitzung zuerst: kein Fehler,
/// `close` kehrt gleich zurück, an das Modem geht nichts mehr, und ein
/// Terminal-Connect wird sofort angenommen. Die B2F-Sitzung schließt die
/// Leitung sonst selbst; [`KeepOpen`] hält sie offen, bis die Trennung des RMS
/// angekommen ist.
#[test]
fn winlink_rms_disconnects_first() {
    let gone = Arc::new(AtomicBool::new(false));
    let rig = WlRig::start(
        ext_port(),
        ModemSim {
            answer: true,
            confirm_disc: true,
            stall: None,
            rms_disc: Some(gone.clone()),
        },
    );
    let store = Store::open_memory().unwrap();
    let raw = "From: OE2WAO\nTo: OE0ABC\nSubject: Hinaus\nMIME-Version: 1.0\n\
               Content-Type: text/plain; charset=utf-8\n\nText hinaus\n";
    store
        .winlink_of("OE2WAO")
        .queue_mime("OE0ABC", "Hinaus", raw.as_bytes(), &new_mid())
        .unwrap();
    let route = parse_route("", RMS).unwrap();
    let abort = AtomicBool::new(false);
    let mut events = rig.h.subscribe();
    let mut link =
        connect_gateway(&rig.h, P1, 1, &route, &abort, &|_| {}, Some("OE2WAO-5")).unwrap();
    let rep = sync_with(
        &store,
        "OE2WAO",
        &wl_creds(),
        &mut KeepOpen(&mut link),
        &SessionParams::modem(modem_wait(ExtModemType::Ardop)),
    );
    assert_eq!(rep.error, None, "{rep:?}");
    assert_eq!(rep.sent, 1, "{rep:?}");
    // Erst schließen, wenn die Engine die Trennung des RMS verarbeitet hat.
    let end = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        assert!(std::time::Instant::now() < end, "keine Trennung");
        match events.try_recv() {
            Ok(Event::SessionState {
                state: LinkState::Disconnected,
                ..
            }) => break,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
    }
    assert!(gone.load(Ordering::Relaxed));
    let t0 = std::time::Instant::now();
    link.close();
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    assert!(matches!(
        rig.terminal_connect("OE0ABC"),
        Ok(CommandReply::Session(_))
    ));
    assert_eq!(rig.connect_seen("OE0ABC", 0), "OE2WAO");
    let seen = rig.seen();
    assert!(
        !seen.contains(&ExtModemCmd::Disconnect) && !seen.contains(&ExtModemCmd::Abort),
        "{seen:?}"
    );
}
