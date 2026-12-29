//! Journal: schreibt das Verbindungsprotokoll aus dem verlustfreien
//! Ereigniskanal der Engine (`start_with_journal`) in die Datenbank.
//!
//! Fehler der Datenbank werden gemeldet (stderr, einmal je Fehlerserie
//! auch an einen Empfänger, siehe `JournalHandle::set_error_notifier`) und
//! übergangen; das Journal darf die Engine nie aufhalten.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hamterm_ax25::{DisconnectReason, LinkState};

use crate::engine::{Event, SessionId};
use crate::store::{EndReason, NewLogEntry, Store};

/// Fortschritt (Bytes, letzte Zeit) höchstens so oft je Sitzung schreiben.
const PROGRESS_INTERVAL_MS: i64 = 10_000;
/// So viele zuletzt beendete Sitzungen bleiben für nachlaufende
/// `SessionStats` bekannt (die Engine meldet die Bytes nach dem Trennen).
const RECENTLY_CLOSED: usize = 64;
/// Wie oft der Thread auf das Stoppsignal schaut.
const POLL: Duration = Duration::from_millis(50);
/// Höchstdauer für das Abarbeiten der Warteschlange nach dem Stoppsignal.
const DRAIN_BUDGET: Duration = Duration::from_millis(500);

struct Open {
    log_id: i64,
    connected: bool,
    hops: Vec<String>,
    rx: u64,
    tx: u64,
    progress_ms: i64,
}

/// Nachricht an den Journal-Thread.
// Fast jede Nachricht ist ein `Event`; ein `Box` brächte nur eine Allokation
// je Ereignis.
#[allow(clippy::large_enum_variant)]
pub enum JournalMsg {
    Event(Event),
    /// Antwort, sobald alles vorher Gesendete verarbeitet ist.
    Flush(SyncSender<()>),
    /// Wie `Flush`, danach werden `open` und `closed` verworfen und offene
    /// Einträge geschlossen.
    Reset(SyncSender<()>),
}

pub struct Journal {
    store: Store,
    open: HashMap<SessionId, Open>,
    closed: VecDeque<(SessionId, i64)>,
    shutting_down: bool,
    errors: WriteErrors,
}

/// Empfänger für Schreibfehler (darf nicht blockieren: läuft im Journal-Thread).
type Notifier = Arc<dyn Fn(String) + Send + Sync>;

/// Zwischen Journal-Thread und `JournalHandle` geteilt: der Empfänger und
/// eine Meldung, die vor dem Setzen des Empfängers anfiel.
#[derive(Default)]
struct NoteSlot {
    notifier: Option<Notifier>,
    pending: Option<String>,
}

fn notify(slot: &Mutex<NoteSlot>, msg: String) {
    let n = {
        let mut st = slot.lock().unwrap_or_else(PoisonError::into_inner);
        match &st.notifier {
            Some(n) => Some(n.clone()),
            None => {
                st.pending = Some(msg.clone());
                None
            }
        }
    };
    // Ohne gehaltene Sperre aufrufen.
    if let Some(n) = n {
        n(msg);
    }
}

/// Meldet Schreibfehler: stderr immer, den Empfänger einmal je Fehlerserie
/// (bis zum nächsten erfolgreichen Schreiben).
#[derive(Default)]
struct WriteErrors {
    reported: bool,
    slot: Arc<Mutex<NoteSlot>>,
}

impl WriteErrors {
    fn report<T>(&mut self, what: &str, r: Result<T, String>) -> Option<T> {
        match r {
            Ok(v) => {
                self.reported = false;
                Some(v)
            }
            Err(e) => {
                eprintln!("Logbuch ({what}): {e}");
                if !self.reported {
                    self.reported = true;
                    notify(
                        &self.slot,
                        format!("Logbuch nicht beschreibbar ({what}): {e}"),
                    );
                }
                None
            }
        }
    }
}

impl Journal {
    /// Vergisst alle bekannten Sitzungen (nach Ersetzen der Protokolltabellen).
    fn forget_sessions(&mut self) {
        self.open.clear();
        self.closed.clear();
    }

    /// Schließt zuerst die beim letzten Lauf offen gebliebenen Einträge.
    pub fn new(store: Store) -> Journal {
        Self::with_slot(store, Arc::default())
    }

    fn with_slot(store: Store, slot: Arc<Mutex<NoteSlot>>) -> Journal {
        let mut j = Journal {
            store,
            open: HashMap::new(),
            closed: VecDeque::new(),
            shutting_down: false,
            errors: WriteErrors {
                reported: false,
                slot,
            },
        };
        j.errors
            .report("offene Einträge schließen", j.store.close_dangling());
        j
    }

    pub fn handle(&mut self, ev: &Event, now_ms: i64) {
        match ev {
            Event::SessionOpened {
                id,
                local,
                remote,
                port,
                via,
                incoming,
                port_name,
                ..
            } => {
                // Die Engine vergibt jede Kennung nur einmal; ein zweites
                // Anlegen darf den offenen Eintrag nicht verwaisen lassen.
                if self.open.contains_key(id) {
                    tracing::warn!("Logbuch: Sitzung #{} doppelt angelegt, ignoriert", id.0);
                    return;
                }
                let e = NewLogEntry {
                    started_ms: now_ms,
                    local: local.clone(),
                    remote: remote.clone(),
                    via: via.clone(),
                    incoming: *incoming,
                    port_id: port.0,
                    port_name: port_name.clone(),
                };
                if let Some(log_id) = self
                    .errors
                    .report("Sitzung anlegen", self.store.log_open(&e))
                {
                    self.open.insert(
                        *id,
                        Open {
                            log_id,
                            connected: false,
                            hops: Vec::new(),
                            rx: 0,
                            tx: 0,
                            progress_ms: now_ms,
                        },
                    );
                }
            }
            Event::SessionState {
                id,
                state: LinkState::Connected,
                ..
            } => {
                if let Some(o) = self.open.get_mut(id) {
                    if !o.connected {
                        o.connected = true;
                        self.errors
                            .report("verbunden", self.store.log_connected(o.log_id, now_ms));
                    }
                }
            }
            Event::SessionState {
                id,
                state: LinkState::Disconnected,
                reason,
            } => {
                let Some(o) = self.open.remove(id) else {
                    return;
                };
                let end = if self.shutting_down {
                    EndReason::Shutdown
                } else {
                    match reason {
                        Some(DisconnectReason::Remote) => EndReason::Remote,
                        Some(DisconnectReason::Timeout) => EndReason::Timeout,
                        Some(DisconnectReason::Refused) => EndReason::Refused,
                        Some(DisconnectReason::Local) | None if o.connected => EndReason::Local,
                        Some(DisconnectReason::Local) | None => EndReason::Aborted,
                    }
                };
                self.errors.report(
                    "Sitzung beenden",
                    self.store.log_close(o.log_id, now_ms, end, o.rx, o.tx),
                );
                if self.closed.len() >= RECENTLY_CLOSED {
                    self.closed.pop_front();
                }
                self.closed.push_back((*id, o.log_id));
            }
            Event::SessionHops { id, hops } => {
                let Some(o) = self.open.get_mut(id) else {
                    return;
                };
                for h in hops.iter().filter(|h| !o.hops.contains(h)) {
                    self.errors
                        .report("Besuch", self.store.log_visit(o.log_id, h, now_ms));
                }
                o.hops = hops.clone();
            }
            Event::SessionStats { id, stats } => {
                if let Some(o) = self.open.get_mut(id) {
                    o.rx = stats.rx_bytes;
                    o.tx = stats.tx_bytes;
                    if now_ms - o.progress_ms >= PROGRESS_INTERVAL_MS {
                        o.progress_ms = now_ms;
                        self.errors.report(
                            "Fortschritt",
                            self.store.log_progress(o.log_id, now_ms, o.rx, o.tx),
                        );
                    }
                } else if let Some(&(_, log_id)) = self.closed.iter().find(|(s, _)| s == id) {
                    self.errors.report(
                        "Bytes nachtragen",
                        self.store.log_bytes(log_id, stats.rx_bytes, stats.tx_bytes),
                    );
                }
            }
            Event::IncomingRejected {
                local,
                remote,
                port,
                port_name,
                via,
            } => {
                let e = NewLogEntry {
                    started_ms: now_ms,
                    local: local.clone(),
                    remote: remote.clone(),
                    via: via.clone(),
                    incoming: true,
                    port_id: port.0,
                    port_name: port_name.clone(),
                };
                self.errors.report("Abweisung", self.store.log_rejected(&e));
            }
            Event::AprsEmergency { alert } if alert.first => {
                self.errors
                    .report("Notfall", self.store.log_emergency(alert));
            }
            Event::AprsBulletinSent { sent } => {
                self.errors
                    .report("Bulletin", self.store.log_bulletin(sent));
            }
            Event::AprsObjectSent { sent } => {
                self.errors.report("Objekt", self.store.log_object(sent));
            }
            Event::ShuttingDown => self.shutting_down = true,
            _ => {}
        }
    }

    /// Programmende: alle noch offenen Einträge mit `Shutdown` schließen.
    pub fn finish(&mut self, now_ms: i64) {
        for (_, o) in self.open.drain() {
            self.errors.report(
                "Sitzung beenden",
                self.store
                    .log_close(o.log_id, now_ms, EndReason::Shutdown, o.rx, o.tx),
            );
        }
    }
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Wie [`JournalHandle::flush`] über einen Sender (aus [`JournalHandle::sender`]),
/// z. B. vor einer Logbuch-Abfrage, damit eben beendete Verbindungen schon drinstehen.
pub fn flush_via(tx: &Sender<JournalMsg>, wait: Duration) -> Result<(), String> {
    let (ack_tx, ack) = mpsc::sync_channel(1);
    tx.send(JournalMsg::Flush(ack_tx))
        .map_err(|_| "Logbuch ist beendet".to_string())?;
    ack.recv_timeout(wait)
        .map_err(|_| "Logbuch antwortet nicht".to_string())
}

/// Journal in eigenem Thread; siehe `spawn_journal`.
pub struct JournalHandle {
    tx: Sender<JournalMsg>,
    stop: Arc<AtomicBool>,
    done: Receiver<()>,
    thread: Option<JoinHandle<()>>,
    slot: Arc<Mutex<NoteSlot>>,
}

impl JournalHandle {
    /// Sender für `start_with_journal`.
    pub fn sender(&self) -> Sender<JournalMsg> {
        self.tx.clone()
    }

    /// Empfänger für „Verbindungsprotokoll nicht beschreibbar“ (einmal je
    /// Fehlerserie, bis wieder ein Schreiben gelingt). Ein Fehler von vorher
    /// wird sofort nachgereicht. Der Empfänger darf nicht blockieren (er
    /// läuft im Journal-Thread).
    pub fn set_error_notifier(&self, f: Box<dyn Fn(String) + Send + Sync>) {
        let n: Notifier = Arc::from(f);
        let pending = {
            let mut st = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            st.notifier = Some(n.clone());
            st.pending.take()
        };
        if let Some(msg) = pending {
            n(msg);
        }
    }

    /// Blockiert, bis alle vorher gesendeten Ereignisse verarbeitet sind
    /// (höchstens `wait`). Nötig vor dem Ersetzen der Protokolltabellen.
    pub fn flush(&self, wait: Duration) -> Result<(), String> {
        flush_via(&self.tx, wait)
    }

    /// Wie `flush`; danach kennt das Journal keine Sitzungen mehr. Das
    /// Einspielen muss nach dem Ersetzen von `log` `reset` aufrufen (nach
    /// dem Ersetzen, damit keine verspätete Statistik eine eingespielte
    /// Zeile mit gleicher Id überschreibt).
    pub fn reset(&self, wait: Duration) -> Result<(), String> {
        let (ack_tx, ack) = mpsc::sync_channel(1);
        self.tx
            .send(JournalMsg::Reset(ack_tx))
            .map_err(|_| "Logbuch ist beendet".to_string())?;
        ack.recv_timeout(wait)
            .map_err(|_| "Logbuch antwortet nicht".to_string())
    }

    /// Verarbeitet die schon geschickten Ereignisse, schließt offene
    /// Einträge (`Shutdown`) und beendet den Thread; wartet höchstens `wait`.
    ///
    /// Muss beim Programmende aufgerufen werden, und zwar erst, nachdem
    /// `Command::DisconnectAll` zurückgekehrt ist: sonst fehlen die
    /// Trennungen und das Ende `Shutdown` (bzw. die Einträge bleiben bis
    /// zum nächsten Start offen).
    pub fn finish(mut self, wait: Duration) {
        self.stop.store(true, Ordering::SeqCst);
        match self.done.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => {
                eprintln!("Logbuch: Abschluss dauert zu lange, übergangen");
            }
            _ => {
                if let Some(t) = self.thread.take() {
                    let _ = t.join();
                }
            }
        }
    }
}

/// Stoppsignal: das schon Geschickte noch verarbeiten, bis die Warteschlange
/// leer ist, höchstens aber `DRAIN_BUDGET` lang (bei Dauerverkehr wird sie
/// nie leer; was danach kommt, gehört nicht mehr zum Programmende).
fn drain(rx: &Receiver<JournalMsg>, j: &mut Journal) {
    let until = Instant::now() + DRAIN_BUDGET;
    while Instant::now() < until {
        match rx.try_recv() {
            Ok(m) => dispatch(j, m),
            Err(_) => break,
        }
    }
}

fn dispatch(j: &mut Journal, m: JournalMsg) {
    match m {
        JournalMsg::Event(e) => j.handle(&e, wall_ms()),
        JournalMsg::Reset(ack) => {
            j.forget_sessions();
            // Eingespielte Einträge, die beim Sichern noch offen waren, gehören
            // zu keiner laufenden Sitzung mehr: wie beim Start schließen.
            j.errors
                .report("offene Einträge schließen", j.store.close_dangling());
            let _ = ack.send(());
        }
        JournalMsg::Flush(ack) => {
            // Empfänger kann das Warten schon aufgegeben haben.
            let _ = ack.send(());
        }
    }
}

/// Startet das Journal in einem eigenen Thread; Zeitpunkt eines Ereignisses
/// ist die Systemzeit beim Empfang.
pub fn spawn_journal(store: Store) -> JournalHandle {
    let (tx, rx) = mpsc::channel::<JournalMsg>();
    let (done_tx, done) = mpsc::sync_channel(1);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let slot: Arc<Mutex<NoteSlot>> = Arc::default();
    let note_slot = slot.clone();
    let thread = std::thread::Builder::new()
        .name("hamterm-journal".into())
        .spawn(move || {
            let mut j = Journal::with_slot(store, note_slot);
            loop {
                match rx.recv_timeout(POLL) {
                    Ok(m) => dispatch(&mut j, m),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                // Nach jedem Ereignis prüfen, nicht erst nach einer Ruhepause:
                // sonst endet das Journal bei Dauerverkehr nie.
                if flag.load(Ordering::SeqCst) {
                    drain(&rx, &mut j);
                    break;
                }
            }
            j.finish(wall_ms());
            let _ = done_tx.send(());
        });
    let thread = match thread {
        Ok(t) => Some(t),
        Err(e) => {
            eprintln!("Logbuch: Thread konnte nicht starten: {e}");
            None
        }
    };
    JournalHandle {
        tx,
        stop,
        done,
        thread,
        slot,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{LogEntry, LogFilter};
    use hamterm_ax25::LinkStats;
    use hamterm_transport::PortId;

    const S1: SessionId = SessionId(1);
    const S2: SessionId = SessionId(2);

    fn opened(id: SessionId, remote: &str) -> Event {
        Event::SessionOpened {
            id,
            local: "OE2WAO-1".into(),
            remote: remote.into(),
            port: PortId(1),
            via: vec!["OE2XGR".into()],
            incoming: false,
            ssid_auto: false,
            port_name: "HAMNET".into(),
        }
    }

    fn state(id: SessionId, state: LinkState, reason: Option<DisconnectReason>) -> Event {
        Event::SessionState { id, state, reason }
    }

    fn connected(id: SessionId) -> Event {
        state(id, LinkState::Connected, None)
    }

    fn disconnected(id: SessionId, reason: Option<DisconnectReason>) -> Event {
        state(id, LinkState::Disconnected, reason)
    }

    fn hops(id: SessionId, h: &[&str]) -> Event {
        Event::SessionHops {
            id,
            hops: h.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn stats(id: SessionId, rx: u64, tx: u64) -> Event {
        Event::SessionStats {
            id,
            stats: LinkStats {
                rx_bytes: rx,
                tx_bytes: tx,
                ..Default::default()
            },
        }
    }

    fn log(j: &Journal) -> Vec<LogEntry> {
        j.store.query_log(&LogFilter::default()).unwrap()
    }

    fn by_remote<'a>(l: &'a [LogEntry], remote: &str) -> &'a LogEntry {
        l.iter().find(|e| e.remote == remote).unwrap()
    }

    /// Spielt Ereignisse ab: Zeitpunkt `t0 + 100 * i`.
    fn play(j: &mut Journal, t0: i64, evs: &[Event]) {
        for (i, e) in evs.iter().enumerate() {
            j.handle(e, t0 + 100 * i as i64);
        }
    }

    fn memory() -> Journal {
        Journal::new(Store::open_memory().unwrap())
    }

    #[test]
    fn journal_writes_only_the_first_reception_of_an_emergency() {
        let mut j = memory();
        let mut alert = crate::engine::AprsEmergency {
            key: "OE0BBB-9".into(),
            name: "OE0BBB-9".into(),
            from: "OE0BBB-9".into(),
            kind: hamterm_aprs::EmergencyKind::Emergency,
            sign: hamterm_aprs::EmergencySign::MicE,
            text: "Hilfe".into(),
            pos: None,
            symbol: None,
            port: 1,
            port_name: "Funk".into(),
            via: None,
            local: String::new(),
            time_ms: 5000,
            first: true,
        };
        j.handle(
            &Event::AprsEmergency {
                alert: alert.clone(),
            },
            5000,
        );
        alert.first = false;
        j.handle(&Event::AprsEmergency { alert }, 65_000);
        let l = log(&j);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].end, Some(EndReason::Emergency));
        assert_eq!(
            (l[0].remote.as_str(), l[0].note.as_str()),
            ("OE0BBB-9", "Hilfe")
        );
    }

    #[test]
    fn journal_writes_rejected_entry() {
        let mut j = memory();
        j.handle(
            &Event::IncomingRejected {
                local: "OE2WAO".into(),
                remote: "OE9ABC".into(),
                port: PortId(1),
                port_name: "HAMNET".into(),
                via: vec!["OE2XZR".into()],
            },
            5000,
        );
        let l = log(&j);
        assert_eq!(l.len(), 1);
        let e = &l[0];
        assert_eq!(e.end, Some(EndReason::Rejected));
        assert_eq!(e.started_ms, 5000);
        assert_eq!(e.ended_ms, Some(5000));
        assert_eq!(e.connected_ms, None);
        assert_eq!((e.rx_bytes, e.tx_bytes), (0, 0));
        assert_eq!((e.local.as_str(), e.remote.as_str()), ("OE2WAO", "OE9ABC"));
        assert_eq!(e.via, vec!["OE2XZR".to_string()]);
        assert_eq!((e.port_id, e.port_name.as_str()), (1, "HAMNET"));
        assert!(e.incoming);
    }

    #[test]
    fn full_session_is_logged() {
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                opened(S1, "OE2XZR"),
                connected(S1),
                hops(S1, &["OE2XZR-8"]),
                hops(S1, &[]),
                hops(S1, &["OE5DXL"]),
                stats(S1, 300, 20),
                disconnected(S1, Some(DisconnectReason::Local)),
            ],
        );
        let l = log(&j);
        assert_eq!(l.len(), 1);
        let e = &l[0];
        assert_eq!(e.visits, vec!["OE2XZR-8".to_string(), "OE5DXL".to_string()]);
        assert_eq!((e.rx_bytes, e.tx_bytes), (300, 20));
        assert_eq!(e.end, Some(EndReason::Local));
        assert_eq!(e.started_ms, 1000);
        assert_eq!(e.connected_ms, Some(1100));
        assert_eq!(e.ended_ms.unwrap() - e.connected_ms.unwrap(), 1600 - 1100);
        assert_eq!(e.local, "OE2WAO-1");
        assert_eq!(e.via, vec!["OE2XGR".to_string()]);
        assert_eq!((e.port_id, e.port_name.as_str()), (1, "HAMNET"));
        assert!(!e.incoming);
    }

    #[test]
    fn late_stats_after_disconnect_update_bytes() {
        // Die Engine meldet die letzten Zähler erst nach dem Trennen.
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                opened(S1, "OE2XZR"),
                connected(S1),
                disconnected(S1, Some(DisconnectReason::Local)),
                stats(S1, 300, 20),
            ],
        );
        let e = &log(&j)[0];
        assert_eq!((e.rx_bytes, e.tx_bytes), (300, 20));
        assert_eq!(e.end, Some(EndReason::Local));
        assert_eq!(e.ended_ms, Some(1200));
    }

    #[test]
    fn progress_is_written_at_most_every_10s() {
        let mut j = memory();
        j.handle(&opened(S1, "OE2XZR"), 0);
        j.handle(&connected(S1), 10);
        j.handle(&stats(S1, 5, 1), 9_000);
        assert_eq!(log(&j)[0].rx_bytes, 0, "noch keine 10 s");
        j.handle(&stats(S1, 7, 2), 10_000);
        assert_eq!((log(&j)[0].rx_bytes, log(&j)[0].tx_bytes), (7, 2));
        j.handle(&stats(S1, 9, 3), 19_000);
        assert_eq!(log(&j)[0].rx_bytes, 7);
        j.handle(&stats(S1, 11, 4), 20_000);
        assert_eq!(log(&j)[0].rx_bytes, 11);
    }

    #[test]
    fn never_connected_local_is_aborted() {
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                opened(S1, "OE2XZR"),
                disconnected(S1, Some(DisconnectReason::Local)),
                opened(S2, "OE5DXL"),
                disconnected(S2, None),
            ],
        );
        let l = log(&j);
        assert_eq!(by_remote(&l, "OE2XZR").end, Some(EndReason::Aborted));
        assert_eq!(by_remote(&l, "OE2XZR").connected_ms, None);
        assert_eq!(by_remote(&l, "OE5DXL").end, Some(EndReason::Aborted));
    }

    #[test]
    fn refused_and_timeout_map_directly() {
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                opened(S1, "OE2XZR"),
                disconnected(S1, Some(DisconnectReason::Refused)),
                opened(S2, "OE5DXL"),
                connected(S2),
                disconnected(S2, Some(DisconnectReason::Timeout)),
                opened(SessionId(3), "OE1ABC"),
                connected(SessionId(3)),
                disconnected(SessionId(3), Some(DisconnectReason::Remote)),
                opened(SessionId(4), "OE3ABC"),
                disconnected(SessionId(4), Some(DisconnectReason::Timeout)),
            ],
        );
        let l = log(&j);
        assert_eq!(by_remote(&l, "OE2XZR").end, Some(EndReason::Refused));
        assert_eq!(by_remote(&l, "OE5DXL").end, Some(EndReason::Timeout));
        assert_eq!(by_remote(&l, "OE1ABC").end, Some(EndReason::Remote));
        assert_eq!(by_remote(&l, "OE3ABC").end, Some(EndReason::Timeout));
    }

    #[test]
    fn shutdown_marks_end() {
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                opened(S1, "OE2XZR"),
                connected(S1),
                opened(S2, "OE5DXL"),
                stats(S2, 40, 4),
                Event::ShuttingDown,
                disconnected(S1, Some(DisconnectReason::Local)),
            ],
        );
        assert_eq!(by_remote(&log(&j), "OE5DXL").end, None);
        j.finish(5000);
        let l = log(&j);
        assert_eq!(by_remote(&l, "OE2XZR").end, Some(EndReason::Shutdown));
        let two = by_remote(&l, "OE5DXL");
        assert_eq!(two.end, Some(EndReason::Shutdown));
        assert_eq!(two.ended_ms, Some(5000));
        assert_eq!((two.rx_bytes, two.tx_bytes), (40, 4));
    }

    #[test]
    fn restart_closes_dangling() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let mut j = Journal::new(Store::open(&p).unwrap());
            play(&mut j, 1000, &[opened(S1, "OE2XZR"), connected(S1)]);
            assert_eq!(log(&j)[0].end, None);
        }
        let j = Journal::new(Store::open(&p).unwrap());
        let e = &log(&j)[0];
        assert_eq!(e.end, Some(EndReason::Shutdown));
        assert_eq!(e.ended_ms, Some(1100));
    }

    #[test]
    fn events_for_unknown_sessions_are_ignored() {
        let mut j = memory();
        play(
            &mut j,
            1000,
            &[
                connected(S1),
                hops(S1, &["OE2XZR-8"]),
                stats(S1, 1, 1),
                disconnected(S1, None),
            ],
        );
        assert!(log(&j).is_empty());
    }

    #[test]
    fn hop_change_after_disconnect_is_ignored() {
        let mut j = memory();
        j.handle(&opened(S1, "OE2XZR"), 0);
        j.handle(&connected(S1), 10);
        j.handle(&hops(S1, &["OE2XZR-8"]), 100);
        j.handle(&hops(S1, &["OE5XBL"]), 200);
        j.handle(&disconnected(S1, Some(DisconnectReason::Remote)), 300);
        // Verspätete Meldung nach dem Ende: kein weiterer Besuch.
        j.handle(&hops(S1, &["OE5XBL", "OE5DXL"]), 400);
        assert_eq!(log(&j)[0].visits, vec!["OE2XZR-8", "OE5XBL"]);
    }

    #[test]
    fn second_open_with_same_id_keeps_first_entry() {
        let db = Store::open_memory().unwrap();
        let mut j = Journal::new(db);
        j.handle(&opened(S1, "OE2XZR"), 1000);
        j.handle(&opened(S1, "OE5DXL"), 2000);
        j.handle(&disconnected(S1, Some(DisconnectReason::Remote)), 3000);
        let l = j.store.query_log(&LogFilter::default()).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].remote, "OE2XZR");
        assert_eq!(l[0].end, Some(EndReason::Remote));
    }

    #[test]
    fn handle_finish_processes_queued_events() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let h = spawn_journal(Store::open(&p).unwrap());
        let tx = h.sender();
        for e in [
            opened(S1, "OE2XZR"),
            connected(S1),
            hops(S1, &["OE2XZR-8"]),
            disconnected(S1, Some(DisconnectReason::Remote)),
            stats(S1, 12, 3),
            opened(S2, "OE5DXL"),
        ] {
            tx.send(JournalMsg::Event(e)).unwrap();
        }
        h.finish(Duration::from_secs(10));
        let db = Store::open(&p).unwrap();
        let l = db.query_log(&LogFilter::default()).unwrap();
        assert_eq!(l.len(), 2);
        let one = by_remote(&l, "OE2XZR");
        assert_eq!(one.end, Some(EndReason::Remote));
        assert_eq!(one.visits, vec!["OE2XZR-8".to_string()]);
        assert_eq!((one.rx_bytes, one.tx_bytes), (12, 3));
        assert!(one.started_ms > 1_600_000_000_000, "Wanduhrzeit");
        assert_eq!(by_remote(&l, "OE5DXL").end, Some(EndReason::Shutdown));
        // Engine hält ihren Sender noch: Senden darf nicht blockieren oder panicken.
        let _ = tx.send(JournalMsg::Event(Event::ShuttingDown));
    }

    #[test]
    fn handle_finish_ends_under_continuous_traffic() {
        // Ereignisse kommen ohne Pause (nie 50 ms Ruhe): `finish` muss
        // trotzdem abschließen, statt in die Wartezeit zu laufen.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let h = spawn_journal(Store::open(&p).unwrap());
        let tx = h.sender();
        tx.send(JournalMsg::Event(opened(S1, "OE2XZR"))).unwrap();
        tx.send(JournalMsg::Event(connected(S1))).unwrap();
        let run = Arc::new(AtomicBool::new(true));
        let flag = run.clone();
        let noise = std::thread::spawn(move || {
            while flag.load(Ordering::SeqCst) {
                let _ = tx.send(JournalMsg::Event(stats(SessionId(99), 1, 1)));
                std::thread::sleep(Duration::from_millis(1));
            }
        });
        std::thread::sleep(Duration::from_millis(200));
        let t = std::time::Instant::now();
        h.finish(Duration::from_secs(3));
        let took = t.elapsed();
        run.store(false, Ordering::SeqCst);
        noise.join().unwrap();
        assert!(took < Duration::from_secs(2), "finish dauerte {took:?}");
        let db = Store::open(&p).unwrap();
        let l = db.query_log(&LogFilter::default()).unwrap();
        assert_eq!(by_remote(&l, "OE2XZR").end, Some(EndReason::Shutdown));
    }

    #[test]
    fn journal_flush_waits_for_pending_events() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let h = spawn_journal(Store::open(&p).unwrap());
        let tx = h.sender();
        // Zweite Verbindung hält die Schreibsperre: das Journal blockiert.
        let lock = Store::open(&p).unwrap();
        lock.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        let released = Arc::new(AtomicBool::new(false));
        let flag = released.clone();
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
            lock.conn.execute_batch("COMMIT").unwrap();
        });
        tx.send(JournalMsg::Event(opened(S1, "OE2XZR"))).unwrap();
        tx.send(JournalMsg::Event(connected(S1))).unwrap();
        tx.send(JournalMsg::Event(disconnected(
            S1,
            Some(DisconnectReason::Remote),
        )))
        .unwrap();
        // Über einen Sender (Logbuch-Abfrage der Oberfläche) wie über den Griff.
        flush_via(&h.sender(), Duration::from_secs(10)).unwrap();
        assert!(
            released.load(Ordering::SeqCst),
            "flush kehrte vor Ende der Sperre zurück"
        );
        let db = Store::open(&p).unwrap();
        let l = db.query_log(&LogFilter::default()).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].end, Some(EndReason::Remote));
        releaser.join().unwrap();
        h.finish(Duration::from_secs(10));
    }

    #[test]
    fn reset_forgets_closed_sessions_after_restore() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let snap = dir.path().join("snap.db");
        {
            let other = Store::open(&dir.path().join("o.db")).unwrap();
            let id = other
                .log_open(&NewLogEntry {
                    started_ms: 5,
                    local: "OE2WAO".into(),
                    remote: "DL1ABC".into(),
                    via: vec![],
                    incoming: false,
                    port_id: 1,
                    port_name: "X".into(),
                })
                .unwrap();
            other.log_bytes(id, 50, 5).unwrap();
            other
                .snapshot_to(&snap, &[crate::backup::format::Part::Log])
                .unwrap();
        }
        let h = spawn_journal(Store::open(&p).unwrap());
        let tx = h.sender();
        for e in [
            opened(S1, "OE2XZR"),
            connected(S1),
            disconnected(S1, Some(DisconnectReason::Local)),
        ] {
            tx.send(JournalMsg::Event(e)).unwrap();
        }
        h.flush(Duration::from_secs(10)).unwrap();
        let db = Store::open(&p).unwrap();
        db.restore_tables_from(&snap, &[crate::backup::format::Part::Log])
            .unwrap();
        h.reset(Duration::from_secs(10)).unwrap();
        tx.send(JournalMsg::Event(stats(S1, 999, 9))).unwrap();
        h.flush(Duration::from_secs(10)).unwrap();
        let l = db.query_log(&LogFilter::default()).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].remote, "DL1ABC");
        assert_eq!((l[0].rx_bytes, l[0].tx_bytes), (50, 5));
        h.finish(Duration::from_secs(10));
    }

    /// Abschluss-Review 5: Einträge, die beim Erstellen der Sicherung noch
    /// offen waren, gelten nach dem Einspielen als beendet (wie beim Start).
    #[test]
    fn reset_closes_dangling_rows_from_restore() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let snap = dir.path().join("snap.db");
        {
            let other = Store::open(&dir.path().join("o.db")).unwrap();
            let id = other
                .log_open(&NewLogEntry {
                    started_ms: 5,
                    local: "OE2WAO".into(),
                    remote: "DL1ABC".into(),
                    via: vec![],
                    incoming: false,
                    port_id: 1,
                    port_name: "X".into(),
                })
                .unwrap();
            other.log_visit(id, "DL1ABC", 70).unwrap();
            other
                .snapshot_to(&snap, &[crate::backup::format::Part::Log])
                .unwrap();
        }
        let h = spawn_journal(Store::open(&p).unwrap());
        // Das Aufräumen beim Start abwarten, sonst trifft es unter Last die
        // eben eingespielten Zeilen.
        h.flush(Duration::from_secs(10)).unwrap();
        let db = Store::open(&p).unwrap();
        db.restore_tables_from(&snap, &[crate::backup::format::Part::Log])
            .unwrap();
        assert_eq!(db.query_log(&LogFilter::default()).unwrap()[0].end, None);
        h.reset(Duration::from_secs(10)).unwrap();
        let l = db.query_log(&LogFilter::default()).unwrap();
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].end, Some(EndReason::Shutdown));
        assert_eq!(l[0].ended_ms, Some(70));
        h.finish(Duration::from_secs(10));
    }

    type Got = Arc<Mutex<Vec<String>>>;

    fn collector() -> (Got, Box<dyn Fn(String) + Send + Sync>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        (got, Box::new(move |m| g.lock().unwrap().push(m)))
    }

    fn read_only(j: &Journal, on: bool) {
        let v = if on { "ON" } else { "OFF" };
        j.store
            .conn
            .execute_batch(&format!("PRAGMA query_only = {v}"))
            .unwrap();
    }

    /// Schreibfehler: einmal je Fehlerserie melden, nach einem gelungenen
    /// Schreiben gilt der nächste Fehler als neue Serie.
    #[test]
    fn write_errors_notify_once_per_series() {
        let slot: Arc<Mutex<NoteSlot>> = Arc::default();
        let (got, f) = collector();
        slot.lock().unwrap().notifier = Some(Arc::from(f));
        let mut j = Journal::with_slot(Store::open_memory().unwrap(), slot);
        read_only(&j, true);
        play(&mut j, 1000, &[opened(S1, "OE2XZR"), opened(S2, "OE5DXL")]);
        assert_eq!(got.lock().unwrap().len(), 1, "einmal je Fehlerserie");
        assert!(
            got.lock().unwrap()[0].starts_with("Logbuch nicht beschreibbar"),
            "{:?}",
            got.lock().unwrap()
        );
        read_only(&j, false);
        play(&mut j, 2000, &[opened(S1, "OE2XZR")]);
        assert_eq!(log(&j).len(), 1);
        read_only(&j, true);
        play(&mut j, 3000, &[opened(S2, "OE5DXL")]);
        assert_eq!(got.lock().unwrap().len(), 2, "neue Serie nach Erfolg");
    }

    /// Ein Fehler vor dem Setzen des Empfängers (z. B. beim Start) wird
    /// nachgereicht.
    #[test]
    fn handle_delivers_error_from_before_notifier() {
        let store = Store::open_memory().unwrap();
        store.conn.execute_batch("PRAGMA query_only = ON").unwrap();
        let h = spawn_journal(store);
        h.flush(Duration::from_secs(10)).unwrap();
        let (got, f) = collector();
        h.set_error_notifier(f);
        assert_eq!(got.lock().unwrap().len(), 1, "{:?}", got.lock().unwrap());
        h.finish(Duration::from_secs(10));
        // Programmende ohne offene Einträge: keine weitere Meldung.
        assert_eq!(got.lock().unwrap().len(), 1);
    }
}
