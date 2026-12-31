//! Zuordnung empfangener Frames zu Sitzungen.
//!
//! Jeder Frame kommt in den Monitor. An einen Link geht er nur, wenn
//! - der Digipeaterweg vollständig wiederholt ist (sonst ist es eine Kopie
//!   unterwegs, nicht für uns bestimmt) und
//! - das Ziel unser Rufzeichen ist, mit einer SSID, unter der wir laut
//!   „Erreichbar unter“ erreichbar sind (Vorgabe: jede). Frames an andere
//!   SSIDs bleiben ohne Antwort (auch ohne DM): die SSID kann einem anderen
//!   eigenen Gerät gehören.
//!
//! Schlüssel ist (eigenes Rufzeichen-SSID = Ziel, Gegenstelle = Quelle,
//! Port). Ein SABM ohne laufenden Link wird per `Link::accept` als neue
//! eingehende Sitzung angenommen (höchstens `MAX_LIVE_SESSIONS` laufende,
//! darüber DM). Mit Stationsverzeichnis entscheidet vorher
//! `incoming::decide` (Abweisung = DM); nach dem Annehmen geht der
//! Begrüßungstext hinaus. Abweisungen werden gebündelt als
//! `IncomingRejected` gemeldet. Laufende Sitzungen werden vor der
//! Rufzeichenprüfung gesucht (ein SABM darauf fragt also nicht erneut).
//! DISC und SABME ohne Link werden mit DM beantwortet, alles andere ohne
//! Link ignoriert. Während ein Backup eingespielt wird (`SetRestoring`),
//! bekommt jeder neue SABM ein DM. Hören mehrere Ports dieselbe Frequenz,
//! antwortet nur einer (`same_channel`).

use hamterm_ax25::{Callsign, Control, Frame, Link, LinkOutput};
use hamterm_transport::PortId;

use super::session_link::SessionLink;
use super::state::{Engine, MAX_LIVE_SESSIONS, MSG_RESTORING};
use super::{CommandReply, Event, SessionId};
use crate::incoming::{self, Decision};
use crate::monitor::Dir;

/// Rückweg eines empfangenen Frames (Digipeater umgekehrt) als Text.
fn via(frame: &Frame) -> Vec<String> {
    frame
        .addr
        .digis
        .iter()
        .rev()
        .map(|d| d.call.to_string())
        .collect()
}

impl Engine {
    /// Der Port (Soundkarte) hat `raw` jetzt wirklich gesendet: in den Monitor
    /// und an die Verbindung, damit T1 ab dem echten Senden zählt.
    pub fn on_sent(&mut self, port: PortId, raw: Vec<u8>) {
        let frame = match Frame::decode(&raw) {
            Ok(f) => f,
            Err(e) => {
                self.debug(port, format!("Gesendeter Frame nicht lesbar: {e}"));
                return;
            }
        };
        self.monitor_frame(port, Dir::Tx, &frame, &raw);
        let now = self.now_ms();
        if let Some(id) = self.live_session(&frame.addr.src, &frame.addr.dest, port) {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.link.frame_sent(frame.control, frame.addr.command, now);
            }
        }
    }

    /// Soundkarte: Kanal belegt (DCD) an alle Verbindungen des Ports; T1 ruht
    /// währenddessen (siehe `Link::channel_busy`).
    pub fn on_dcd(&mut self, port: PortId, busy: bool) {
        let now = self.now_ms();
        for s in self.sessions.values_mut().filter(|s| s.port == port) {
            s.link.channel_busy(busy, now);
        }
    }

    pub fn on_frame(&mut self, port: PortId, raw: Vec<u8>) {
        let frame = match Frame::decode(&raw) {
            Ok(f) => f,
            Err(e) => {
                self.debug_raw(port, format!("Frame nicht lesbar: {e}"), raw);
                return;
            }
        };
        // APRS liest auch Frames, die noch über einen Digi laufen sollen. Die
        // Position kommt vor dem Monitor-Eintrag (er verweist auf den
        // Spurpunkt), Nachrichten (samt ack) erst danach. Stationsereignisse
        // und Meldungen zur Ablage können so vor der RX-Zeile stehen.
        let aprs = self.aprs_rx(port, &frame, &raw);
        let (point, pkt) = aprs.map_or((None, None), |a| (a.point, a.packet));
        self.monitor_frame_aprs(port, Dir::Rx, &frame, &raw, point);
        self.heard_frame(&frame.addr.src.to_string(), port);
        if let Some(pkt) = pkt {
            self.aprs_msg_rx(port.0, &pkt);
        }
        if frame.addr.digis.iter().any(|d| !d.repeated) {
            return;
        }
        let local = frame.addr.dest.clone();
        let remote = frame.addr.src.clone();
        let now = self.now_ms();
        let ui = matches!(frame.control, Control::UI { .. });
        self.same_channel.heard(port, &raw, ui, now);
        // Laufende Sitzungen zuerst: auch nach einer Änderung des eigenen
        // Rufzeichens muss das UA auf unser DISC noch ankommen.
        if let Some(id) = self.live_session(&local, &remote, port) {
            self.same_channel.linked(&local, &remote, port, now);
            if let Some(s) = self.sessions.get_mut(&id) {
                let out = s.link.receive(&frame, now);
                self.handle_outputs(id, out);
            }
            return;
        }
        // Vorläufige Prüfung über die Unterkonfigurationen (Task 2: Texte).
        match self.settings.match_incoming(&frame.addr.dest, port) {
            crate::settings::IncomingMatch::Ours { .. } => {}
            crate::settings::IncomingMatch::NotOurs => return,
            crate::settings::IncomingMatch::SsidNotSet => {
                if matches!(frame.control, Control::SABM { .. }) {
                    self.debug(
                        port,
                        format!(
                            "Verbindungswunsch von {remote} an {local} nicht beantwortet: \
                             SSID nicht eingerichtet (Station → SSID-Unterkonfigurationen)"
                        ),
                    );
                }
                return;
            }
            crate::settings::IncomingMatch::PortNotAllowed => {
                if matches!(frame.control, Control::SABM { .. }) {
                    self.debug(
                        port,
                        format!(
                            "Verbindungswunsch von {remote} an {local} nicht beantwortet: \
                             Port nicht für {local} freigegeben"
                        ),
                    );
                }
                return;
            }
        }
        // Nur ein Port antwortet, wenn mehrere dieselbe Frequenz hören.
        if matches!(
            frame.control,
            Control::SABM { .. } | Control::SABME { .. } | Control::DISC { .. }
        ) {
            if let Some(other) = self.other_port_answers(port, &frame, &raw, now) {
                let name = self.ports.get(&other).map_or("", |p| p.cfg.name.as_str());
                let text =
                    format!("Frame von {remote} nicht beantwortet: Port „{name}“ ist zuständig");
                self.debug(port, text);
                return;
            }
        }
        match frame.control {
            // Backup wird eingespielt: keine neue Sitzung (und kein Eintrag
            // im Verbindungsprotokoll, dessen Tabellen gerade ersetzt werden).
            Control::SABM { .. } if self.restoring => {
                self.debug(
                    port,
                    format!(
                        "Verbindungswunsch von {remote}: eingehend abgewiesen: {MSG_RESTORING}"
                    ),
                );
                self.answer_unlinked(port, &frame, now);
            }
            Control::SABM { .. } if self.live_count() >= MAX_LIVE_SESSIONS => {
                self.debug(
                    port,
                    format!(
                        "Verbindungswunsch von {remote} abgelehnt: schon \
                         {MAX_LIVE_SESSIONS} Verbindungen offen"
                    ),
                );
                self.answer_unlinked(port, &frame, now);
                self.report_rejected(port, local.to_string(), remote.to_string(), via(&frame));
            }
            Control::SABM { .. } => {
                let Some(params) = self.ports.get(&port).map(|p| p.cfg.link.clone()) else {
                    return;
                };
                let (decision, note) = match self.directory.as_deref() {
                    Some(dir) => incoming::decide_noted(
                        &self.settings,
                        dir,
                        &local.to_string(),
                        &remote.to_string(),
                        chrono::Local::now().naive_local(),
                    ),
                    None => (Decision::Accept { greeting: None }, None),
                };
                let greeting = match decision {
                    Decision::Reject => {
                        let why = match &note {
                            Some(n) => format!("{n}; Einstellung eingehende Verbindungen"),
                            None => "Einstellung eingehende Verbindungen".to_string(),
                        };
                        self.debug(
                            port,
                            format!("Verbindungswunsch von {remote} an {local} abgewiesen ({why})"),
                        );
                        self.answer_unlinked(port, &frame, now);
                        self.report_rejected(
                            port,
                            local.to_string(),
                            remote.to_string(),
                            via(&frame),
                        );
                        return;
                    }
                    Decision::Accept { greeting } => {
                        if let Some(n) = &note {
                            self.debug(port, format!("Verbindungswunsch von {remote}: {n}"));
                        }
                        greeting
                    }
                };
                let (link, out) = Link::accept(&frame, local, params, now);
                let link = SessionLink::Ax25(link);
                let id = self.add_session(port, link, via(&frame), true, false, out);
                self.greet_incoming(id, port, &remote, greeting.as_deref());
            }
            // SABME (AX.25 2.2, Modulo 128) wird nicht unterstützt: DM, damit
            // die Gegenstelle auf SABM zurückfällt.
            Control::DISC { .. } | Control::SABME { .. } => self.answer_unlinked(port, &frame, now),
            _ => {}
        }
    }

    /// Erste Sendung an einen angenommenen Anrufer: Kennzeile (Pflicht, auch
    /// ohne Begrüßung) und Begrüßungstext.
    pub(super) fn greet_incoming(
        &mut self,
        id: SessionId,
        port: PortId,
        remote: &Callsign,
        greeting: Option<&str>,
    ) {
        let text = incoming::first_text(greeting, self.settings.advanced.hamterm_mode);
        match self.send(id, &text) {
            Ok(CommandReply::Sent(send)) => {
                // Die Gegenstelle kennt uns jetzt als hamterm.
                if let Some(s) = self.sessions.get_mut(&id) {
                    s.sid_sent_to = Some(remote.to_string());
                }
                self.emit(Event::Greeting {
                    id,
                    text,
                    send,
                    reply: false,
                })
            }
            Ok(_) => {}
            Err(e) => self.debug(port, format!("Begrüßung nicht gesendet: {e}")),
        }
    }

    /// Beantwortet einen Frame ohne Link über einen getrennten Hilfs-Link
    /// (Adressierung und Rückweg wie bei einer Sitzung): DISC, SABM und
    /// Kommandos mit P werden mit DM beantwortet.
    fn answer_unlinked(&mut self, port: PortId, frame: &Frame, now: u64) {
        let via = frame
            .addr
            .digis
            .iter()
            .rev()
            .map(|d| d.call.clone())
            .collect();
        let params = self
            .ports
            .get(&port)
            .map(|p| p.cfg.link.clone())
            .unwrap_or_default();
        let mut tmp = Link::new(frame.addr.dest.clone(), frame.addr.src.clone(), via, params);
        for o in tmp.receive(frame, now) {
            match o {
                LinkOutput::Transmit(f) => self.transmit(port, &f),
                LinkOutput::Debug(t) => self.debug(port, t),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use hamterm_ax25::{Address, Callsign, LinkParams};
    use tokio::sync::{broadcast, mpsc};

    use super::super::state::{Port, MAX_REJECT_REPORTS_PER_WINDOW};
    use super::super::Event;
    use super::*;
    use crate::incoming::{Directory, KnownStation};
    use crate::monitor::Dir;
    use crate::settings::{AcceptMode, PortKind, PortSettings, Settings};

    const P1: PortId = PortId(1);

    /// Verzeichnis ohne bekannte Stationen; zählt die Abfragen.
    struct Fake {
        finds: Arc<AtomicUsize>,
        down: bool,
    }

    impl Directory for Fake {
        fn find(&self, _call: &str) -> Result<Option<KnownStation>, String> {
            self.finds.fetch_add(1, Ordering::SeqCst);
            if self.down {
                return Err("kaputt".into());
            }
            Ok(None)
        }

        fn last_connection_ms(&self, _call: &str) -> Result<Option<i64>, String> {
            Ok(None)
        }
    }

    struct T {
        e: Engine,
        events: broadcast::Receiver<Event>,
        journal: std::sync::mpsc::Receiver<crate::journal::JournalMsg>,
        wire: mpsc::Receiver<Vec<u8>>,
        finds: Arc<AtomicUsize>,
    }

    impl T {
        /// Engine für OE2WAO mit einem Port; `dir` = mit Fake-Verzeichnis.
        fn new(accept: AcceptMode, dir: bool) -> T {
            T::build(accept, dir, false)
        }

        fn build(accept: AcceptMode, dir: bool, down: bool) -> T {
            let mut s = Settings::default();
            s.set_single_call_on("OE2WAO", 0, P1);
            s.incoming.accept = accept;
            let (tx, events) = broadcast::channel(1024);
            let (jtx, journal) = std::sync::mpsc::channel();
            let finds = Arc::new(AtomicUsize::new(0));
            let directory: Option<Box<dyn Directory>> = if dir {
                Some(Box::new(Fake {
                    finds: finds.clone(),
                    down,
                }))
            } else {
                None
            };
            let mut e = Engine::new(s, tx, Some(jtx), directory);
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
                events,
                journal,
                wire,
                finds,
            }
        }

        fn sabm(&mut self, src: &str) {
            self.sabm_to("OE2WAO", src);
        }

        fn sabm_to(&mut self, dest: &str, src: &str) {
            let f = Frame {
                addr: Address {
                    dest: Callsign::parse(dest).unwrap(),
                    src: Callsign::parse(src).unwrap(),
                    digis: vec![],
                    command: true,
                },
                control: Control::SABM { p: true },
                pid: None,
                info: vec![],
            };
            self.e.on_frame(P1, f.encode());
        }

        /// Gesendete Frames seit dem letzten Aufruf.
        fn sent(&mut self) -> Vec<Frame> {
            let mut v = Vec::new();
            while let Ok(raw) = self.wire.try_recv() {
                v.push(Frame::decode(&raw).unwrap());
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

        fn journal_opened(&mut self) -> Vec<String> {
            let mut v = Vec::new();
            while let Ok(m) = self.journal.try_recv() {
                if let crate::journal::JournalMsg::Event(Event::SessionOpened { local, .. }) = m {
                    v.push(local);
                }
            }
            v
        }

        fn journal_rejected(&mut self) -> Vec<Event> {
            let mut v = Vec::new();
            while let Ok(m) = self.journal.try_recv() {
                if let crate::journal::JournalMsg::Event(e @ Event::IncomingRejected { .. }) = m {
                    v.push(e);
                }
            }
            v
        }
    }

    fn is_dm(f: &Frame) -> bool {
        matches!(f.control, Control::DM { .. })
    }

    fn greets(f: &Frame) -> bool {
        matches!(f.control, Control::I { .. }) && String::from_utf8_lossy(&f.info).contains("Hello")
    }

    fn tx_monitor_count(events: &[Event]) -> usize {
        events
            .iter()
            .filter(|e| matches!(e, Event::Monitor(m) if m.dir == Dir::Tx))
            .count()
    }

    /// Soundkarte: Gesendetes erscheint im Monitor erst mit `PortEvent::Sent`
    /// (der Port fasst Rückmeldungen noch zusammen), andere Ports sofort.
    #[tokio::test(start_paused = true)]
    async fn soundcard_tx_monitored_when_port_reports_sent() {
        let mut t = T::new(AcceptMode::None, true);
        t.sabm("OE9ABC");
        assert_eq!(t.sent().len(), 1);
        assert_eq!(tx_monitor_count(&t.events()), 1);

        let mut t = T::new(AcceptMode::None, true);
        t.e.ports.get_mut(&P1).unwrap().cfg.kind =
            serde_json::from_str(r#"{"type":"soundcard"}"#).unwrap();
        t.sabm("OE9ABC");
        assert_eq!(t.sent().len(), 1, "Frame geht an den Port");
        assert_eq!(tx_monitor_count(&t.events()), 0);
    }

    /// Soundkarte: T1 der Verbindung zählt ab dem echten Senden (`PortEvent::Sent`).
    #[tokio::test(start_paused = true)]
    async fn soundcard_sent_restarts_t1() {
        let mut t = T::new(AcceptMode::All, true);
        t.e.ports.get_mut(&P1).unwrap().cfg.kind =
            serde_json::from_str(r#"{"type":"soundcard"}"#).unwrap();
        t.sabm("OE9ABC");
        let id = *t.e.sessions.keys().next().expect("Sitzung");
        t.sent();
        t.e.send(id, "hallo").unwrap();
        let i = t
            .sent()
            .into_iter()
            .find(|f| matches!(f.control, Control::I { .. }))
            .expect("I-Frame");
        let t1 = t.e.sessions[&id].link.stats().t1_ms;
        let vorher = t.e.next_deadline().unwrap();
        // Der Kanal war belegt: gesendet erst 2 s später.
        tokio::time::advance(Duration::from_secs(2)).await;
        t.e.on_sent(P1, i.encode());
        let nachher = t.e.next_deadline().unwrap();
        assert_eq!(nachher, t.e.now_ms() + t1);
        assert!(nachher > vorher);
        assert_eq!(tx_monitor_count(&t.events()), 1);
    }

    /// Soundkarte: Bei belegtem Kanal (DCD) ruht T1 der Verbindungen des Ports.
    #[tokio::test(start_paused = true)]
    async fn dcd_rests_t1_of_sessions_on_port() {
        let mut t = T::new(AcceptMode::All, true);
        t.sabm("OE9ABC");
        let id = *t.e.sessions.keys().next().expect("Sitzung");
        t.e.send(id, "hallo").unwrap();
        let vorher = t.e.next_deadline().unwrap();
        t.e.on_dcd(P1, true);
        assert!(t.e.next_deadline().unwrap() > vorher + 10_000);
        // Anderer Port: unberührt.
        t.e.on_dcd(PortId(99), false);
        assert!(t.e.next_deadline().unwrap() > vorher + 10_000);
        tokio::time::advance(Duration::from_millis(1500)).await;
        t.e.on_dcd(P1, false);
        assert_eq!(t.e.next_deadline(), Some(vorher + 1500));
    }

    /// Weiteres Modem einer Soundkarte: ebenso erst mit `PortEvent::Sent`.
    #[tokio::test(start_paused = true)]
    async fn soundcard_modem_tx_monitored_when_sent() {
        let mut t = T::new(AcceptMode::None, true);
        t.e.ports.get_mut(&P1).unwrap().cfg.kind =
            serde_json::from_str(r#"{"type":"soundcard_modem","base":7}"#).unwrap();
        t.sabm("OE9ABC");
        assert_eq!(t.sent().len(), 1, "Frame geht an den Port");
        assert_eq!(tx_monitor_count(&t.events()), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn rejected_sabm_gets_dm_and_one_journal_entry() {
        let mut t = T::new(AcceptMode::None, true);
        for _ in 0..10 {
            t.sabm("OE9ABC");
            tokio::time::advance(Duration::from_secs(1)).await;
        }
        let sent = t.sent();
        assert_eq!(sent.len(), 10, "{sent:?}");
        assert!(sent.iter().all(is_dm));
        let rej = t.journal_rejected();
        assert_eq!(
            rej,
            vec![Event::IncomingRejected {
                local: "OE2WAO".into(),
                remote: "OE9ABC".into(),
                port: P1,
                port_name: "HAMNET".into(),
                via: vec![],
            }]
        );
        let ev = t.events();
        let bc = ev
            .iter()
            .filter(|e| matches!(e, Event::IncomingRejected { .. }))
            .count();
        assert_eq!(bc, 1, "auch im Broadcast genau einmal");
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("OE9ABC")
        )));
        assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
        assert!(t.e.sessions.is_empty());

        tokio::time::advance(Duration::from_secs(61)).await;
        t.sabm("OE9ABC");
        assert!(t.sent().iter().all(is_dm));
        assert_eq!(t.journal_rejected().len(), 1, "nach 61 s ein zweites");
    }

    #[tokio::test(start_paused = true)]
    async fn known_mode_with_broken_db_mentions_db_in_debug() {
        let mut t = T::build(AcceptMode::Known, true, true);
        t.sabm("OE9ABC");
        assert!(t.sent().iter().all(is_dm));
        let ev = t.events();
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Monitor(m) if m.dir == Dir::Debug
                && m.text.contains("abgewiesen")
                && m.text.contains("Datenbank")
        )));
    }

    #[tokio::test(start_paused = true)]
    async fn rejection_reports_are_capped_per_window() {
        let mut t = T::new(AcceptMode::None, true);
        for n in 0..70u8 {
            t.sabm(&format!("DL{}A{}", n / 10, n % 10));
            tokio::time::advance(Duration::from_millis(100)).await;
        }
        let sent = t.sent();
        assert_eq!(sent.len(), 70, "jeder bekommt sein DM");
        assert!(sent.iter().all(is_dm));
        assert_eq!(t.journal_rejected().len(), MAX_REJECT_REPORTS_PER_WINDOW);
        let ev = t.events();
        let bc = ev
            .iter()
            .filter(|e| matches!(e, Event::IncomingRejected { .. }))
            .count();
        assert_eq!(bc, MAX_REJECT_REPORTS_PER_WINDOW);
        let cap_notes = ev
            .iter()
            .filter(|e| matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains("Obergrenze")))
            .count();
        assert_eq!(cap_notes, 1, "Hinweis nur beim ersten Erreichen");

        tokio::time::advance(Duration::from_secs(61)).await;
        t.sabm("OE9ABC");
        let rej = t.journal_rejected();
        assert_eq!(rej.len(), 1, "neues Fenster: wieder gemeldet");
        assert!(matches!(&rej[0], Event::IncomingRejected { remote, .. } if remote == "OE9ABC"));
    }

    #[tokio::test(start_paused = true)]
    async fn accepted_sabm_sends_greeting_after_ua() {
        let mut t = T::new(AcceptMode::All, true);
        t.sabm("OE9ABC");
        let sent = t.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(matches!(sent[0].control, Control::UA { .. }));
        assert!(matches!(sent[1].control, Control::I { .. }));
        let info = String::from_utf8(sent[1].info.clone()).unwrap();
        // Kennzeile zuerst, darunter die Begrüßung, beides in einem I-Frame.
        let want = format!(
            "[hamterm-{v}-H]\rHello OE9ABC, welcome to OE2WAO (hamterm {v}).\r",
            v = crate::template::VERSION
        );
        assert_eq!(info, want);
        let ev = t.events();
        let opened = ev
            .iter()
            .position(|e| matches!(e, Event::SessionOpened { .. }))
            .expect("SessionOpened");
        let greet = ev
            .iter()
            .position(|e| matches!(e, Event::Greeting { .. }))
            .expect("Greeting");
        assert!(opened < greet);
        let Event::SessionOpened { id, .. } = &ev[opened] else {
            unreachable!()
        };
        match &ev[greet] {
            Event::Greeting { id: gid, text, .. } => {
                assert_eq!(gid, id);
                assert!(text.starts_with("[hamterm-"));
                assert!(text.contains("\nHello OE9ABC, welcome to OE2WAO"));
            }
            _ => unreachable!(),
        }
        assert!(t.journal_rejected().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn no_log_call_is_kept_out_of_journal() {
        for no_log in [false, true] {
            let n = usize::from(!no_log);
            let mut t = T::new(AcceptMode::All, true);
            t.e.settings.calls[0].no_log = no_log;
            t.sabm("OE9ABC");
            t.e.connect(P1, 1, "OE5DXL", &[]).unwrap();
            assert_eq!(t.journal_opened().len(), 2 * n, "no_log {no_log}");
            // Die Oberfläche erfährt beide Verbindungen weiterhin.
            let opened = |e: &&Event| matches!(e, Event::SessionOpened { .. });
            assert_eq!(t.events().iter().filter(opened).count(), 2);

            let mut t = T::new(AcceptMode::None, true);
            t.e.settings.calls[0].no_log = no_log;
            t.sabm("OE9ABC");
            assert_eq!(t.journal_rejected().len(), n, "no_log {no_log}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sabm_on_live_session_no_second_greeting() {
        let mut t = T::new(AcceptMode::All, true);
        t.sabm("OE9ABC");
        assert_eq!(t.finds.load(Ordering::SeqCst), 1);
        t.events();
        assert_eq!(t.sent().iter().filter(|f| greets(f)).count(), 1);
        // Neuaufbau durch die Gegenstelle bei laufender Sitzung.
        t.sabm("OE9ABC");
        assert_eq!(t.finds.load(Ordering::SeqCst), 1, "kein decide");
        let ev = t.events();
        assert!(!ev.iter().any(|e| matches!(e, Event::Greeting { .. })));
        assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
    }

    #[tokio::test(start_paused = true)]
    async fn no_directory_keeps_old_behaviour() {
        // Ohne Verzeichnis: alles annehmen, keine Begrüßung, aber die Kennzeile (Pflicht).
        let mut t = T::new(AcceptMode::None, false);
        t.sabm("OE9ABC");
        let sent = t.sent();
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(matches!(sent[0].control, Control::UA { .. }));
        let info = String::from_utf8(sent[1].info.clone()).unwrap();
        assert_eq!(info, format!("[hamterm-{}-H]\r", crate::template::VERSION));
        let ev = t.events();
        assert!(ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
        assert!(t.journal_rejected().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn restoring_rejects_incoming_with_dm() {
        let mut t = T::new(AcceptMode::All, true);
        assert_eq!(t.e.set_restoring(true), Ok(CommandReply::Sessions(0)));
        t.sabm("OE9ABC");
        let sent = t.sent();
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(is_dm(&sent[0]));
        assert!(t.e.sessions.is_empty());
        assert_eq!(t.finds.load(Ordering::SeqCst), 0, "kein decide");
        let ev = t.events();
        assert!(!ev.iter().any(|e| matches!(e, Event::SessionOpened { .. })));
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Monitor(m) if m.dir == Dir::Debug
                && m.text.contains("eingehend abgewiesen: Einspielen läuft")
        )));
        // Sperre aufgehoben: wieder angenommen.
        assert_eq!(t.e.set_restoring(false), Ok(CommandReply::Sessions(0)));
        t.sabm("OE9ABC");
        assert!(matches!(t.sent()[0].control, Control::UA { .. }));
    }

    #[tokio::test(start_paused = true)]
    async fn restoring_blocks_connect() {
        let mut t = T::new(AcceptMode::All, false);
        t.e.set_restoring(true).unwrap();
        assert_eq!(
            t.e.connect(P1, 1, "OE5DXL", &[]),
            Err("Einspielen läuft".to_string())
        );
        assert!(t.sent().is_empty());
        assert!(t.e.sessions.is_empty());
        t.e.set_restoring(false).unwrap();
        assert!(matches!(
            t.e.connect(P1, 1, "OE5DXL", &[]),
            Ok(CommandReply::Session(_))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn set_restoring_reports_open_sessions() {
        let mut t = T::new(AcceptMode::All, false);
        assert_eq!(t.e.set_restoring(true), Ok(CommandReply::Sessions(0)));
        t.e.set_restoring(false).unwrap();
        // Eine angenommene (verbunden) und eine aufbauende Verbindung.
        t.sabm("OE9ABC");
        let CommandReply::Session(out) = t.e.connect(P1, 1, "OE5DXL", &[]).unwrap() else {
            panic!("Sitzung erwartet")
        };
        assert_eq!(t.e.set_restoring(true), Ok(CommandReply::Sessions(2)));
        t.e.set_restoring(false).unwrap();
        // Aufbau abgebrochen: zählt nicht mehr.
        t.e.disconnect(out).unwrap();
        assert_eq!(t.e.set_restoring(true), Ok(CommandReply::Sessions(1)));
        // Gerade endende Verbindung (DISC gesendet, UA fehlt) zählt noch.
        let incoming = *t.e.sessions.keys().find(|id| **id != out).unwrap();
        // Die Kennzeile bestätigen, damit das Trennen nicht auf Daten wartet.
        let nr = t
            .sent()
            .iter()
            .filter(|f| {
                matches!(f.control, Control::I { .. }) && f.addr.dest.to_string() == "OE9ABC"
            })
            .count() as u8;
        let rr = Frame {
            addr: Address {
                dest: Callsign::parse("OE2WAO").unwrap(),
                src: Callsign::parse("OE9ABC").unwrap(),
                digis: vec![],
                command: false,
            },
            control: Control::RR { nr, pf: false },
            pid: None,
            info: vec![],
        };
        t.e.on_frame(P1, rr.encode());
        t.e.disconnect(incoming).unwrap();
        assert_eq!(
            t.e.sessions[&incoming].link.state(),
            hamterm_ax25::LinkState::Disconnecting
        );
        assert_eq!(t.e.set_restoring(false), Ok(CommandReply::Sessions(1)));
    }

    #[tokio::test(start_paused = true)]
    async fn max_live_rejection_is_journaled() {
        let mut t = T::new(AcceptMode::All, false);
        for n in 0..MAX_LIVE_SESSIONS as u8 {
            t.sabm(&format!("DL{}AA-{}", 1 + n / 16, n % 16));
        }
        assert_eq!(t.e.live_count(), MAX_LIVE_SESSIONS);
        t.sent();
        t.sabm("DL3AA");
        let sent = t.sent();
        assert_eq!(sent.len(), 1);
        assert!(is_dm(&sent[0]));
        let rej = t.journal_rejected();
        assert_eq!(rej.len(), 1);
        assert!(matches!(&rej[0], Event::IncomingRejected { remote, .. } if remote == "DL3AA"));
    }

    #[tokio::test]
    async fn any_ssid_reachable_by_default() {
        let mut t = T::new(AcceptMode::All, false);
        t.sabm_to("OE2WAO-7", "OE9ABC");
        let ua = t.sent();
        assert!(matches!(
            ua.first().map(|f| &f.control),
            Some(Control::UA { .. })
        ));
        assert_eq!(ua[0].addr.src.to_string(), "OE2WAO-7");
        assert!(t
            .events()
            .iter()
            .any(|e| matches!(e, Event::SessionOpened { local, .. } if local == "OE2WAO-7")));
    }

    #[tokio::test]
    async fn unreachable_ssid_gets_no_answer_at_all() {
        let mut t = T::new(AcceptMode::All, false);
        // Pool nur die eigene SSID (früher „Erreichbar unter: nur eigene“).
        t.e.settings.calls[0].profiles = vec![crate::settings::SsidProfile {
            id: 1,
            ssids: vec![0],
            ports: vec![P1.0],
            ..Default::default()
        }];
        t.sabm_to("OE2WAO-7", "OE9ABC");
        assert!(t.sent().is_empty(), "kein UA und kein DM");
        assert!(!t
            .events()
            .iter()
            .any(|e| matches!(e, Event::SessionOpened { .. })));
        // eigene SSID (0) weiter erreichbar
        t.sabm_to("OE2WAO", "OE9ABC");
        assert!(matches!(
            t.sent().first().map(|f| &f.control),
            Some(Control::UA { .. })
        ));
    }

    #[tokio::test]
    async fn listed_ssid_reachable() {
        let mut t = T::new(AcceptMode::All, false);
        // Eigene SSID plus zusätzliche Unterkonfiguration mit SSID 8.
        t.e.settings.calls[0].profiles = vec![
            crate::settings::SsidProfile {
                id: 1,
                ssids: vec![0],
                ports: vec![P1.0],
                ..Default::default()
            },
            crate::settings::SsidProfile {
                id: 2,
                ssids: vec![8],
                ports: vec![P1.0],
                ..Default::default()
            },
        ];
        t.sabm_to("OE2WAO-8", "OE9ABC");
        assert!(matches!(
            t.sent().first().map(|f| &f.control),
            Some(Control::UA { .. })
        ));
        t.sabm_to("OE2WAO-9", "OE9ABD");
        assert!(t.sent().is_empty());
    }

    /// OE2WAO: Profil A {0–4, Port 1}, Profil B {5–10, Port 2}; OE2XKL {0, Port 1}.
    fn use_two_calls(t: &mut T) {
        let prof = |id, ssids: Vec<u8>, port| crate::settings::SsidProfile {
            id,
            ssids,
            ports: vec![port],
            ..Default::default()
        };
        let mut a = t.e.settings.calls[0].clone();
        a.profiles = vec![
            prof(1, (0..=4).collect(), 1),
            prof(2, (5..=10).collect(), 2),
        ];
        let mut b = a.clone();
        b.call = "OE2XKL".into();
        b.profiles = vec![prof(3, vec![0], 1)];
        t.e.settings.calls = vec![a, b];
    }

    fn debug_has(ev: &[Event], needle: &str) -> bool {
        ev.iter().any(
            |e| matches!(e, Event::Monitor(m) if m.dir == Dir::Debug && m.text.contains(needle)),
        )
    }

    #[tokio::test]
    async fn sabm_to_second_call_on_its_port_is_accepted() {
        let mut t = T::new(AcceptMode::All, false);
        use_two_calls(&mut t);
        t.sabm_to("OE2XKL", "OE9ABC");
        let sent = t.sent();
        assert!(matches!(
            sent.first().map(|f| &f.control),
            Some(Control::UA { .. })
        ));
        assert_eq!(sent[0].addr.src.to_string(), "OE2XKL");
    }

    #[tokio::test]
    async fn sabm_to_ssid_outside_pools_is_ignored_with_reason() {
        let mut t = T::new(AcceptMode::All, false);
        use_two_calls(&mut t);
        t.sabm_to("OE2WAO-12", "OE9ABC");
        assert!(t.sent().is_empty());
        assert!(debug_has(
            &t.events(),
            "Verbindungswunsch von OE9ABC an OE2WAO-12 nicht beantwortet: SSID nicht eingerichtet (Station → SSID-Unterkonfigurationen)"
        ));
    }

    #[tokio::test]
    async fn sabm_on_port_of_other_profile_is_ignored() {
        let mut t = T::new(AcceptMode::All, false);
        use_two_calls(&mut t);
        t.sabm_to("OE2WAO-5", "OE9ABC");
        assert!(t.sent().is_empty());
        assert!(debug_has(
            &t.events(),
            "Port nicht für OE2WAO-5 freigegeben"
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn live_session_survives_pool_change() {
        let mut t = T::new(AcceptMode::All, false);
        use_two_calls(&mut t);
        t.sabm_to("OE2WAO-3", "OE9ABC");
        assert!(matches!(
            t.sent().first().map(|f| &f.control),
            Some(Control::UA { .. })
        ));
        // Pool von Profil A schrumpft auf {0}; die Sitzung an SSID 3 läuft weiter.
        t.e.settings.calls[0].profiles[0].ssids = vec![0];
        let f = Frame {
            addr: Address {
                dest: Callsign::parse("OE2WAO-3").unwrap(),
                src: Callsign::parse("OE9ABC").unwrap(),
                digis: vec![],
                command: true,
            },
            control: Control::I {
                ns: 0,
                nr: 1,
                p: false,
            },
            pid: Some(0xF0),
            info: b"hallo
"
            .to_vec(),
        };
        t.e.on_frame(P1, f.encode());
        tokio::time::advance(Duration::from_secs(10)).await;
        t.e.tick();
        let sent = t.sent();
        assert!(
            sent.iter()
                .any(|f| matches!(f.control, Control::RR { .. } | Control::I { .. })),
            "{sent:?}"
        );
    }

    /// Zweiter Port am selben Kanal, beide mit OE2WAO.
    const P2: PortId = PortId(2);

    fn two_ports() -> (T, mpsc::Receiver<Vec<u8>>) {
        let mut t = T::new(AcceptMode::All, false);
        t.e.settings.calls[0].profiles[0].ports = vec![1, 2];
        let (tx, wire2) = mpsc::channel(1024);
        let p1 = &t.e.ports[&P1];
        let mut cfg = p1.cfg.clone();
        cfg.id = P2;
        cfg.name = "D75".into();
        let p2 = Port {
            cfg,
            tx: crate::engine::state::PortTx::Frames(tx),
            live: None,
            generation: 1,
            forwarder: tokio::spawn(async {}),
            up: true,
            failed: false,
            last_error: None,
            reconnecting: None,
        };
        t.e.ports.insert(P2, p2);
        (t, wire2)
    }

    fn from_peer(control: Control) -> Vec<u8> {
        let command = !matches!(control, Control::UA { .. } | Control::DM { .. });
        Frame {
            addr: Address {
                dest: Callsign::parse("OE2WAO").unwrap(),
                src: Callsign::parse("OE0XBB-8").unwrap(),
                digis: vec![],
                command,
            },
            control,
            pid: None,
            info: vec![],
        }
        .encode()
    }

    fn controls(wire: &mut mpsc::Receiver<Vec<u8>>) -> Vec<Control> {
        let mut v = Vec::new();
        while let Ok(raw) = wire.try_recv() {
            v.push(Frame::decode(&raw).unwrap().control);
        }
        v
    }

    const SABM: Control = Control::SABM { p: true };
    const DISC: Control = Control::DISC { p: true };

    /// Mitschnitt 30.12.2026: Mail über Port 1, Port 2 hört dieselbe Frequenz.
    /// Sein DM traf auf das UA von Port 1, die Box musste das DISC wiederholen.
    #[tokio::test(start_paused = true)]
    async fn disc_is_answered_only_by_port_of_the_link() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        t.e.on_frame(P2, from_peer(SABM));
        controls(&mut t.wire);
        // Lange Verbindung: Die Kopie des SABM ist längst vergessen.
        tokio::time::advance(Duration::from_secs(60)).await;
        // Die Kopie an Port 2 kommt zuerst an.
        t.e.on_frame(P2, from_peer(DISC));
        t.e.on_frame(P1, from_peer(DISC));
        assert!(controls(&mut w2).is_empty());
        assert_eq!(controls(&mut t.wire).last(), Some(&Control::UA { f: true }));
        // Tab geschlossen wie nach dem Mailabruf; die Box wiederholt ihr DISC.
        t.e.sessions.clear();
        for _ in 0..2 {
            tokio::time::advance(Duration::from_secs(30)).await;
            t.e.on_frame(P2, from_peer(DISC));
            t.e.on_frame(P1, from_peer(DISC));
            assert!(controls(&mut w2).is_empty());
            assert_eq!(controls(&mut t.wire), vec![Control::DM { f: true }]);
        }
        assert!(debug_has(&t.events(), "Port „HAMNET“ ist zuständig"));
    }

    #[tokio::test(start_paused = true)]
    async fn call_heard_on_two_ports_opens_one_session() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        t.e.on_frame(P2, from_peer(SABM));
        assert_eq!(t.e.sessions.len(), 1);
        assert!(controls(&mut w2).is_empty());
        // Unser UA ging verloren, der Anruf kommt noch einmal; Port 2 hört ihn zuerst.
        controls(&mut t.wire);
        tokio::time::advance(Duration::from_secs(5)).await;
        t.e.on_frame(P2, from_peer(SABM));
        t.e.on_frame(P1, from_peer(SABM));
        assert_eq!(t.e.sessions.len(), 1);
        assert!(controls(&mut w2).is_empty());
        assert!(controls(&mut t.wire).contains(&Control::UA { f: true }));
    }

    /// Wiederholt die Gegenstelle schnell, antwortet trotzdem immer genau ein Port.
    #[tokio::test(start_paused = true)]
    async fn rejected_call_on_two_ports_gets_one_dm_each_time() {
        let (mut t, mut w2) = two_ports();
        t.e.restoring = true;
        for _ in 0..3 {
            t.e.on_frame(P1, from_peer(SABM));
            t.e.on_frame(P2, from_peer(SABM));
            assert_eq!(controls(&mut t.wire).len(), 1);
            assert!(controls(&mut w2).is_empty());
            tokio::time::advance(Duration::from_secs(1)).await;
        }
    }

    /// Zwei Wege, die nicht dasselbe hören (HAMNET und Funk): Fällt der eine
    /// aus, muss der Anruf auf dem anderen sofort angenommen werden.
    #[tokio::test(start_paused = true)]
    async fn call_on_separate_path_is_accepted_while_old_link_hangs() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        tokio::time::advance(Duration::from_secs(60)).await;
        t.e.on_frame(P2, from_peer(SABM));
        assert_eq!(t.e.sessions.len(), 2);
        assert_eq!(controls(&mut w2).first(), Some(&Control::UA { f: true }));
        // Das Ende dort beantwortet Port 2 selbst, auch die Wiederholung.
        t.e.on_frame(P2, from_peer(DISC));
        assert_eq!(controls(&mut w2).last(), Some(&Control::UA { f: true }));
    }

    /// Ein Knoten sendet dieselbe Bake über HAMNET und Funk: Das macht die
    /// Wege nicht zum selben Kanal.
    #[tokio::test(start_paused = true)]
    async fn same_beacon_on_two_paths_does_not_silence_a_port() {
        let (mut t, mut w2) = two_ports();
        let beacon = Frame {
            addr: Address {
                dest: Callsign::parse("BEACON").unwrap(),
                src: Callsign::parse("OE0XBB-8").unwrap(),
                digis: vec![],
                command: true,
            },
            control: Control::UI { pf: false },
            pid: Some(0xF0),
            info: b"Knoten".to_vec(),
        }
        .encode();
        t.e.on_frame(P1, from_peer(SABM));
        tokio::time::advance(Duration::from_secs(60)).await;
        t.e.on_frame(P1, beacon.clone());
        t.e.on_frame(P2, beacon);
        t.e.on_frame(P2, from_peer(SABM));
        assert_eq!(t.e.sessions.len(), 2);
        assert_eq!(controls(&mut w2).first(), Some(&Control::UA { f: true }));
    }

    /// Hört der zuständige Port die Rufe nicht (Gerät umgestellt, Empfang
    /// weg), übernimmt der andere, bevor die Gegenstelle aufgibt.
    #[tokio::test(start_paused = true)]
    async fn port_takes_over_when_the_other_hears_nothing() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        t.e.on_frame(P2, from_peer(SABM));
        let mut answers = Vec::new();
        for _ in 0..3 {
            tokio::time::advance(Duration::from_secs(5)).await;
            t.e.on_frame(P2, from_peer(SABM));
            answers.push(controls(&mut w2).contains(&Control::UA { f: true }));
        }
        assert_eq!(answers, vec![false, false, true]);
    }

    /// Ein einzelner überhörter Frame ändert nichts.
    #[tokio::test(start_paused = true)]
    async fn one_missed_copy_keeps_the_other_port_silent() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        t.e.on_frame(P2, from_peer(SABM));
        for both in [false, true, false, true, false, true] {
            tokio::time::advance(Duration::from_secs(5)).await;
            t.e.on_frame(P2, from_peer(SABM));
            if both {
                t.e.on_frame(P1, from_peer(SABM));
            }
            assert!(controls(&mut w2).is_empty());
        }
    }

    /// Getrennte Wege: Ein DISC ohne Verbindung an diesem Port bekommt sein DM.
    #[tokio::test(start_paused = true)]
    async fn disc_on_separate_path_gets_dm() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        tokio::time::advance(Duration::from_secs(60)).await;
        t.e.on_frame(P2, from_peer(DISC));
        assert_eq!(controls(&mut w2), vec![Control::DM { f: true }]);
    }

    #[tokio::test(start_paused = true)]
    async fn port_that_is_down_does_not_silence_the_other() {
        let (mut t, mut w2) = two_ports();
        t.e.on_frame(P1, from_peer(SABM));
        t.e.on_frame(P2, from_peer(SABM));
        t.e.ports.get_mut(&P1).unwrap().up = false;
        t.e.on_frame(P2, from_peer(DISC));
        assert_eq!(controls(&mut w2), vec![Control::DM { f: true }]);
    }
}
