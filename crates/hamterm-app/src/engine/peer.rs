//! hamterm-Gegenstellen: Kennzeile erkennen und beantworten, Stationsdaten
//! anfordern, beantworten und ins Verzeichnis übernehmen.
//!
//! Ziel ist die letzte Station der Weiterverbindungen, sonst die
//! Gegenstelle. Wechselt das Ziel, erlischt die Erkennung; eine offene
//! Anfrage wird ohne Ergebnis verworfen.

use hamterm_ax25::LinkState;
use zeroize::Zeroizing;

use super::state::Engine;
use super::{CommandReply, Event, PeerInfoOutcome, SessionId, PEER_INFO_TIMEOUT_MS};
use crate::incoming::sid_line;
use crate::peer::{info_reply_line, info_request_line, ControlLine, PeerInfo};

/// Höchstens eine eigene Stationsdaten-Antwort je Sitzung in diesem Abstand (ms);
/// schützt vor Gegenstellen, die die Funkverbindung mit Anfragen füllen.
pub const INFO_REPLY_MIN_INTERVAL_MS: u64 = 30_000;
/// Eigene Anfragen höchstens so oft: Antwort-Limit der Gegenstelle plus Reserve
/// für die Laufzeit, damit ein zweiter Klick nicht still ins Leere läuft.
pub const INFO_REQUEST_MIN_INTERVAL_MS: u64 = 35_000;

impl Engine {
    /// Aktuelle Zielstation der Sitzung.
    pub(super) fn target(&self, id: SessionId) -> Option<String> {
        let s = self.sessions.get(&id)?;
        Some(
            s.hops
                .hops()
                .last()
                .cloned()
                .unwrap_or_else(|| s.link.remote().to_string()),
        )
    }

    /// Eigene automatische Aussendung (nicht als Eingabe gemeldet).
    /// Die Zeile kann ein Passwort enthalten: die Kopie wird gelöscht,
    /// Meldungen nennen nur `what`. Liefert, ob gesendet wurde.
    pub(super) fn send_auto(&mut self, id: SessionId, line: &str, what: &str) -> bool {
        let Some((port, pure)) = self.sessions.get(&id).map(|s| (s.port, s.pure)) else {
            return false;
        };
        if pure {
            // Reine Sitzung: die Engine speist nichts ein.
            self.debug(port, format!("{what} in reiner Sitzung nicht gesendet"));
            return false;
        }
        let mut text = Zeroizing::new(String::with_capacity(line.len() + 1));
        text.push_str(line);
        text.push('\n');
        match self.send(id, &text) {
            Ok(_) => true,
            Err(e) => {
                self.debug(port, format!("{what} nicht gesendet: {e}"));
                false
            }
        }
    }

    pub(super) fn on_control(&mut self, id: SessionId, c: ControlLine) {
        let (Some(target), Some(s)) = (self.target(id), self.sessions.get(&id)) else {
            return;
        };
        let port = s.port;
        match c {
            ControlLine::Sid { version, caps } => {
                let Some(s) = self.sessions.get_mut(&id) else {
                    return;
                };
                let found = Some((target.clone(), version.clone()));
                let detected = s.peer != found;
                s.peer = found;
                let answer = s.sid_sent_to.as_deref() != Some(target.as_str());
                if answer {
                    s.sid_sent_to = Some(target.clone());
                }
                if detected {
                    self.emit(Event::PeerDetected {
                        id,
                        call: target,
                        version: Some(version),
                    });
                }
                if answer {
                    self.send_auto(
                        id,
                        &sid_line(self.settings.advanced.hamterm_mode),
                        "Kennzeile",
                    );
                }
                // Nach der eigenen Kennzeile: die Gegenstelle kennt dann unsere Fähigkeiten.
                self.hm_on_sid(id, &caps);
            }
            ControlLine::InfoRequest => {
                if s.peer.is_some() {
                    let now = self.now_ms();
                    let recent = s
                        .last_info_reply_ms
                        .is_some_and(|t| now.saturating_sub(t) < INFO_REPLY_MIN_INTERVAL_MS);
                    if recent {
                        self.debug(
                            port,
                            format!(
                                "Stationsdaten-Anfrage von {target} ignoriert: \
                                 höchstens eine Antwort je {} s",
                                INFO_REPLY_MIN_INTERVAL_MS / 1000
                            ),
                        );
                        return;
                    }
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.last_info_reply_ms = Some(now);
                    }
                    let own = self.session_entry(id).cloned().unwrap_or_default();
                    let line = info_reply_line(&own);
                    if self.send_auto(id, &line, "Stationsdaten") {
                        self.emit(Event::PeerInfoServed { id, call: target });
                    }
                } else {
                    self.debug(
                        port,
                        format!(
                            "Stationsdaten-Anfrage von {target} ignoriert: \
                             Gegenstelle nicht als hamterm erkannt"
                        ),
                    );
                }
            }
            ControlLine::InfoReply(reply) => {
                let Some(s) = self.sessions.get_mut(&id) else {
                    return;
                };
                if s.info_deadline.take().is_none() {
                    self.debug(
                        port,
                        format!("Stationsdaten von {target} ohne Anfrage empfangen – verworfen"),
                    );
                    return;
                }
                let outcome = match reply {
                    Err(why) => {
                        self.debug(
                            port,
                            format!("Stationsdaten von {target} nicht lesbar: {why}"),
                        );
                        PeerInfoOutcome::Unreadable
                    }
                    // Nichts hinterlegt: kein Verzeichniszugriff.
                    Ok(info) if info.fields.is_empty() => PeerInfoOutcome::Empty,
                    Ok(info) => self.merge(port, &target, &info),
                };
                self.emit(Event::PeerInfoResult {
                    id,
                    call: target,
                    outcome,
                });
            }
            ControlLine::ModeOffer { version } => self.hm_on_offer(id, version),
            ControlLine::ModeAccept { version } => self.hm_on_accept(id, version),
            ControlLine::ModeReject => self.hm_on_reject(id),
        }
    }

    fn merge(
        &self,
        port: hamterm_transport::PortId,
        call: &str,
        info: &PeerInfo,
    ) -> PeerInfoOutcome {
        let res = match self.directory.as_deref() {
            Some(dir) => dir.merge_peer_info(call, info),
            None => Err("Keine Kontakte verfügbar".into()),
        };
        match res {
            Ok(m) => PeerInfoOutcome::Merged {
                entry: m.call,
                created: m.created,
                changed: m.changed,
            },
            Err(message) => {
                self.debug(
                    port,
                    format!("Stationsdaten von {call} nicht übernommen: {message}"),
                );
                PeerInfoOutcome::Failed { message }
            }
        }
    }

    /// Ziel hat gewechselt: hamterm-Modus beenden, Erkennung und offene
    /// Anfrage verwerfen.
    pub(super) fn target_changed(&mut self, id: SessionId) {
        // Die neue Station spricht den Modus nicht: kein BYE.
        self.hm_end_unsynced(id, "Zielstation gewechselt", false);
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.peer_caps.clear();
        s.sid_sent_to = None;
        s.info_deadline = None;
        if let Some((call, _)) = s.peer.take() {
            self.emit(Event::PeerDetected {
                id,
                call,
                version: None,
            });
        }
        // Neues Ziel: Herabstufungshinweis neu bewerten (9.9).
        self.hm_watch_start(id);
    }

    /// Fristen der Sitzung: zurückgehaltene Steuerzeile freigeben, offene
    /// Anfrage ohne Antwort beenden.
    pub(super) fn tick_peer(&mut self, id: SessionId, now: u64) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.ctl.next_deadline().is_some_and(|d| d <= now) {
            let text = s.ctl.flush();
            self.emit_plain(id, text);
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.info_deadline.is_some_and(|d| d <= now) {
            self.finish_no_answer(id);
        }
    }

    fn finish_no_answer(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.info_deadline.take().is_none() {
            return;
        }
        let Some(call) = self.target(id) else {
            return;
        };
        self.emit(Event::PeerInfoResult {
            id,
            call,
            outcome: PeerInfoOutcome::NoAnswer,
        });
    }

    /// Verbindung endet: zurückgehaltenen Text ausgeben, offene Anfrage
    /// sofort als `NoAnswer` beenden.
    pub(super) fn end_peer_session(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let text = s.ctl.flush();
        self.emit_plain(id, text);
        self.finish_no_answer(id);
    }

    pub fn fetch_peer_info(&mut self, id: SessionId) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if !matches!(
            s.link.state(),
            LinkState::Connected | LinkState::TimerRecovery
        ) {
            return Err("Sitzung ist nicht verbunden".into());
        }
        if s.peer.is_none() {
            return Err("Gegenstelle nicht als hamterm erkannt".into());
        }
        if s.info_deadline.is_some() {
            return Err("Anfrage läuft bereits".into());
        }
        let now = self.now_ms();
        if let Some(t) = s.last_info_request_ms {
            let since = now.saturating_sub(t);
            if since < INFO_REQUEST_MIN_INTERVAL_MS {
                let rest = (INFO_REQUEST_MIN_INTERVAL_MS - since).div_ceil(1000);
                return Err(format!(
                    "Die Gegenstelle beantwortet höchstens eine Anfrage je 30 s; bitte noch {rest} s warten"
                ));
            }
        }
        self.send(id, &format!("{}\n", info_request_line()))?;
        if let Some(s) = self.sessions.get_mut(&id) {
            s.info_deadline = Some(now + PEER_INFO_TIMEOUT_MS);
            s.last_info_request_ms = Some(now);
        }
        Ok(CommandReply::None)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use hamterm_ax25::{Address, Callsign, Control, Frame, LinkParams};
    use hamterm_transport::PortId;
    use tokio::sync::{broadcast, mpsc};

    use super::super::state::Port;
    use super::*;
    use crate::incoming::{Directory, KnownStation};
    use crate::settings::{PortKind, PortSettings, Settings};
    use crate::store::MergeOutcome;

    const P1: PortId = PortId(1);

    /// Engine für OE2WAO mit einem Port ohne Socket; Frames landen in `wire`.
    fn engine() -> (Engine, broadcast::Receiver<Event>, mpsc::Receiver<Vec<u8>>) {
        let mut s = Settings::default();
        s.set_single_call_on("OE2WAO", 0, P1);
        let (tx, events) = broadcast::channel(1024);
        let mut e = Engine::new(s, tx, None, None);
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
        (e, events, wire)
    }

    fn from_peer(control: Control, info: &[u8]) -> Vec<u8> {
        let i = matches!(control, Control::I { .. });
        Frame {
            addr: Address {
                dest: Callsign::parse("OE2WAO").unwrap(),
                src: Callsign::parse("OE9ABC").unwrap(),
                digis: vec![],
                command: true,
            },
            control,
            pid: i.then_some(0xF0),
            info: info.to_vec(),
        }
        .encode()
    }

    #[tokio::test]
    async fn trace_start_backfills_and_follows() {
        use crate::trace::TraceItem;
        let (mut e, mut rx, _wire) = engine();
        let i = |ns, text: &[u8]| {
            let raw = from_peer(
                Control::I {
                    ns,
                    nr: 0,
                    p: false,
                },
                text,
            );
            let f = Frame::decode(&raw).unwrap();
            (f, raw)
        };
        for (ns, t) in [(0, &b"eins\r"[..]), (1, &b"zwei\r"[..])] {
            let (f, raw) = i(ns, t);
            e.monitor_frame(P1, crate::monitor::Dir::Rx, &f, &raw);
        }
        while rx.try_recv().is_ok() {}
        let id = e.trace_start(P1, "OE9ABC", "OE2WAO");
        let Ok(Event::Trace { id: eid, items }) = rx.try_recv() else {
            panic!("kein Trace-Ereignis");
        };
        assert_eq!(eid, id);
        assert!(matches!(items[0], TraceItem::Sys { .. }));
        let texts = items
            .iter()
            .filter(|i| matches!(i, TraceItem::Text { .. }))
            .count();
        assert_eq!(texts, 2);
        let (f, raw) = i(2, b"drei\r");
        e.monitor_frame(P1, crate::monitor::Dir::Rx, &f, &raw);
        let mut got = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            if let Event::Trace { id: x, items } = ev {
                got.push((x, items));
            }
        }
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, id);
        assert!(matches!(got[0].1[..], [TraceItem::Text { .. }]));
        e.trace_stop(id);
        e.trace_stop(999);
        let (f, raw) = i(3, b"vier\r");
        e.monitor_frame(P1, crate::monitor::Dir::Rx, &f, &raw);
        while let Ok(ev) = rx.try_recv() {
            assert!(!matches!(ev, Event::Trace { .. }));
        }
    }

    fn results(rx: &mut broadcast::Receiver<Event>) -> Vec<PeerInfoOutcome> {
        let mut v = Vec::new();
        while let Ok(e) = rx.try_recv() {
            if let Event::PeerInfoResult { outcome, .. } = e {
                v.push(outcome);
            }
        }
        v
    }

    #[tokio::test(start_paused = true)]
    async fn fetch_times_out_with_no_answer() {
        let (mut e, mut rx, _wire) = engine();
        e.on_frame(P1, from_peer(Control::SABM { p: true }, &[]));
        let id = *e.sessions.keys().next().expect("Sitzung");
        e.on_frame(
            P1,
            from_peer(
                Control::I {
                    ns: 0,
                    nr: 1,
                    p: false,
                },
                b"[hamterm-9.9.9]\r",
            ),
        );
        assert!(e.sessions[&id].peer.is_some(), "erkannt");
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        assert!(e.next_deadline().is_some());
        results(&mut rx);

        tokio::time::advance(Duration::from_millis(PEER_INFO_TIMEOUT_MS - 1)).await;
        e.tick();
        assert!(results(&mut rx).is_empty(), "Frist noch nicht abgelaufen");
        tokio::time::advance(Duration::from_millis(2)).await;
        e.tick();
        assert_eq!(results(&mut rx), vec![PeerInfoOutcome::NoAnswer]);
        assert_eq!(e.sessions[&id].info_deadline, None);
        // Danach ist eine neue Anfrage möglich.
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
    }

    fn i(ns: u8, nr: u8) -> Control {
        Control::I { ns, nr, p: false }
    }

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

    /// Engine mit zählendem Verzeichnis und angenommenem, als hamterm
    /// erkanntem Anrufer OE9ABC (ein I-Frame der Gegenstelle, N(S)=0, ist verbraucht).
    fn detected_with_dir() -> (
        Engine,
        broadcast::Receiver<Event>,
        mpsc::Receiver<Vec<u8>>,
        SessionId,
        Arc<AtomicUsize>,
    ) {
        let (mut e, rx, wire) = engine();
        let merges = Arc::new(AtomicUsize::new(0));
        e.directory = Some(Box::new(CountingDir(merges.clone())));
        e.on_frame(P1, from_peer(Control::SABM { p: true }, &[]));
        let id = *e.sessions.keys().next().expect("Sitzung");
        e.on_frame(P1, from_peer(i(0, 1), b"[hamterm-9.9.9]\r"));
        assert!(e.sessions[&id].peer.is_some(), "erkannt");
        (e, rx, wire, id, merges)
    }

    /// Gesendete I-Frames, deren Text mit `prefix` beginnt (leert `wire`).
    fn sent_with(wire: &mut mpsc::Receiver<Vec<u8>>, prefix: &str) -> usize {
        let mut n = 0;
        while let Ok(raw) = wire.try_recv() {
            let f = Frame::decode(&raw).expect("Frame");
            if matches!(f.control, Control::I { .. }) && f.info.starts_with(prefix.as_bytes()) {
                n += 1;
            }
        }
        n
    }

    /// Zahl der `PeerInfoServed`-Meldungen für OE9ABC seit dem letzten Aufruf.
    fn served(rx: &mut broadcast::Receiver<Event>) -> usize {
        let mut n = 0;
        while let Ok(e) = rx.try_recv() {
            if let Event::PeerInfoServed { call, .. } = e {
                assert_eq!(call, "OE9ABC");
                n += 1;
            }
        }
        n
    }

    fn debug_with(rx: &mut broadcast::Receiver<Event>, needle: &str) -> bool {
        let mut hit = false;
        while let Ok(e) = rx.try_recv() {
            if matches!(&e, Event::Monitor(m) if m.text.contains(needle)) {
                hit = true;
            }
        }
        hit
    }

    #[tokio::test(start_paused = true)]
    async fn info_reply_at_most_once_per_interval() {
        let (mut e, mut rx, mut wire, _id, _) = detected_with_dir();
        let req = b"[hamterm:info?]\r";
        e.on_frame(P1, from_peer(i(1, 1), req));
        assert_eq!(sent_with(&mut wire, "[hamterm:info "), 1);
        assert_eq!(served(&mut rx), 1, "Systemzeile „hat abgeholt“");

        tokio::time::advance(Duration::from_millis(INFO_REPLY_MIN_INTERVAL_MS - 1)).await;
        e.on_frame(P1, from_peer(i(2, 2), req));
        assert_eq!(sent_with(&mut wire, "[hamterm:info "), 0, "im Zeitraum");
        assert!(debug_with(&mut rx, "höchstens eine Antwort je 30 s"));
        assert_eq!(served(&mut rx), 0, "ohne Antwort keine Systemzeile");

        tokio::time::advance(Duration::from_millis(1)).await;
        e.on_frame(P1, from_peer(i(3, 2), req));
        assert_eq!(
            sent_with(&mut wire, "[hamterm:info "),
            1,
            "nach 30 s wieder"
        );
    }

    /// Stationsdaten-Antwort mit den Werten des Rufzeichens der Sitzung
    /// (eingehend: des angerufenen), nicht des Standard-Rufzeichens.
    #[tokio::test(start_paused = true)]
    async fn info_reply_uses_entry_values() {
        let (mut e, _rx, mut wire) = engine();
        e.settings.calls[0].name = "Mike".into();
        e.settings.calls.push(crate::settings::CallSettings {
            call: "OE2XKL".into(),
            name: "Tom".into(),
            qth: "Linz".into(),
            profiles: vec![crate::settings::SsidProfile {
                id: 7,
                ssids: vec![0],
                ports: vec![P1.0],
                ..Default::default()
            }],
            ..Default::default()
        });
        let to_xkl = |control: Control, info: &[u8]| {
            let mut f = Frame::decode(&from_peer(control, info)).unwrap();
            f.addr.dest = Callsign::parse("OE2XKL").unwrap();
            f.encode()
        };
        e.on_frame(P1, to_xkl(Control::SABM { p: true }, &[]));
        let id = *e.sessions.keys().next().expect("Sitzung");
        e.on_frame(P1, to_xkl(i(0, 1), b"[hamterm-9.9.9]\r"));
        assert!(e.sessions[&id].peer.is_some(), "erkannt");
        while wire.try_recv().is_ok() {}
        e.on_frame(P1, to_xkl(i(1, 1), b"[hamterm:info?]\r"));
        let mut reply = None;
        while let Ok(raw) = wire.try_recv() {
            let f = Frame::decode(&raw).expect("Frame");
            if matches!(f.control, Control::I { .. }) && f.info.starts_with(b"[hamterm:info ") {
                reply = Some(String::from_utf8(f.info).unwrap());
            }
        }
        let line = reply.expect("keine Stationsdaten-Antwort");
        let Some(ControlLine::InfoReply(Ok(p))) = crate::peer::parse_control(line.trim_end())
        else {
            panic!("keine Antwort: {line}");
        };
        assert_eq!(p.fields["name"], "Tom");
        assert_eq!(p.fields["qth"], "Linz");
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_fetch_within_interval_is_refused_with_wait_hint() {
        let (mut e, mut rx, _wire, id, _) = detected_with_dir();
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        e.on_frame(P1, from_peer(i(1, 2), b"[hamterm:info T {}]\r"));
        assert_eq!(results(&mut rx), vec![PeerInfoOutcome::Empty]);

        tokio::time::advance(Duration::from_millis(5_000)).await;
        let err = e.fetch_peer_info(id).unwrap_err();
        assert!(err.contains("bitte noch 30 s warten"), "{err}");
        assert_eq!(e.sessions[&id].info_deadline, None);

        tokio::time::advance(Duration::from_millis(30_000)).await;
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
    }

    #[tokio::test(start_paused = true)]
    async fn empty_reply_gives_empty_without_directory_access() {
        let (mut e, mut rx, _wire, id, merges) = detected_with_dir();
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        results(&mut rx);
        e.on_frame(P1, from_peer(i(1, 2), b"[hamterm:info T {}]\r"));
        assert_eq!(results(&mut rx), vec![PeerInfoOutcome::Empty]);
        assert_eq!(merges.load(Ordering::SeqCst), 0);
        assert_eq!(e.sessions[&id].info_deadline, None);
    }

    #[tokio::test(start_paused = true)]
    async fn reply_for_mailbox_entry_fails() {
        let (mut e, mut rx, _wire, id, _) = detected_with_dir();
        let db = crate::store::Store::open_memory().unwrap();
        db.save_station(
            &crate::store::Station {
                call: "OE9ABC".into(),
                kind: crate::store::StationKind::Mailbox,
                name: String::new(),
                qth: String::new(),
                locator: String::new(),
                email: String::new(),
                website: String::new(),
                notes: String::new(),
                preferred_port: None,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        e.directory = Some(Box::new(db));
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        results(&mut rx);
        e.on_frame(
            P1,
            from_peer(i(1, 2), b"[hamterm:info T {\"name\":\"X\"}]\r"),
        );
        let r = results(&mut rx);
        assert!(
            matches!(&r[..], [PeerInfoOutcome::Failed { message }] if message.contains("Mailbox")),
            "{r:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn late_reply_after_timeout_is_dropped() {
        let (mut e, mut rx, _wire, id, merges) = detected_with_dir();
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        results(&mut rx);
        tokio::time::advance(Duration::from_millis(PEER_INFO_TIMEOUT_MS + 1)).await;
        e.tick();
        assert_eq!(results(&mut rx), vec![PeerInfoOutcome::NoAnswer]);
        e.on_frame(
            P1,
            from_peer(i(1, 2), br#"[hamterm:info T {"name":"Spaet"}]"#),
        );
        e.on_frame(P1, from_peer(i(2, 2), b"\r"));
        let mut ev = Vec::new();
        while let Ok(x) = rx.try_recv() {
            ev.push(x);
        }
        assert!(
            !ev.iter().any(|x| matches!(x, Event::PeerInfoResult { .. })),
            "kein zweites Ergebnis: {ev:#?}"
        );
        assert!(
            ev.iter()
                .any(|x| matches!(x, Event::Monitor(m) if m.text.contains("ohne Anfrage"))),
            "{ev:#?}"
        );
        assert_eq!(merges.load(Ordering::SeqCst), 0, "Verzeichnis unverändert");
    }

    #[tokio::test(start_paused = true)]
    async fn session_reset_clears_detection() {
        let (mut e, mut rx, mut wire, id, _) = detected_with_dir();
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        sent_with(&mut wire, "");
        while rx.try_recv().is_ok() {}
        // Gegenstelle baut den Link neu auf.
        e.on_frame(P1, from_peer(Control::SABM { p: true }, &[]));
        let mut ev = Vec::new();
        while let Ok(x) = rx.try_recv() {
            ev.push(x);
        }
        let reset = ev
            .iter()
            .position(|x| matches!(x, Event::SessionReset { .. }))
            .expect("SessionReset");
        let lost = ev
            .iter()
            .position(|x| {
                matches!(x, Event::PeerDetected { call, version: None, .. } if call == "OE9ABC")
            })
            .expect("Erkennung erloschen");
        assert!(reset < lost);
        assert!(!ev.iter().any(|x| matches!(x, Event::PeerInfoResult { .. })));
        let s = &e.sessions[&id];
        assert_eq!(
            (&s.peer, &s.sid_sent_to, s.info_deadline),
            (&None, &None, None)
        );
        // Neue Kennzeile der Gegenstelle: wieder erkannt, eigene Kennzeile geht erneut hinaus.
        e.on_frame(P1, from_peer(i(0, 0), b"[hamterm-9.9.9]\r"));
        assert!(e.sessions[&id].peer.is_some());
        assert_eq!(sent_with(&mut wire, "[hamterm-"), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn disconnect_ends_pending_request_at_once() {
        let (mut e, mut rx, _wire) = engine();
        e.on_frame(P1, from_peer(Control::SABM { p: true }, &[]));
        let id = *e.sessions.keys().next().expect("Sitzung");
        let i = Control::I {
            ns: 0,
            nr: 1,
            p: false,
        };
        e.on_frame(P1, from_peer(i, b"[hamterm-9.9.9]\r"));
        assert_eq!(e.fetch_peer_info(id), Ok(CommandReply::None));
        results(&mut rx);
        e.on_frame(P1, from_peer(Control::DISC { p: true }, &[]));
        assert_eq!(results(&mut rx), vec![PeerInfoOutcome::NoAnswer]);
        assert_eq!(e.sessions[&id].info_deadline, None);
    }
}
