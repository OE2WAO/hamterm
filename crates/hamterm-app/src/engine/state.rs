//! Zustand der Engine, Kommandos und Verarbeitung der Link-Ausgaben.

use std::collections::{BTreeMap, HashMap, HashSet};

use hamterm_ax25::callsign::MAX_DIGIS;
use hamterm_ax25::{Callsign, Frame, Link, LinkOutput, LinkState, LinkStats};
use hamterm_transport::{ExtModemCmd, LiveParams, PortId};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::Instant;

use super::comp;
use super::hmode::{HState, Tail};
use super::login::LoginState;
use super::modem_link::ModemLink;
use super::session_link::SessionLink;
use super::xfer::{LineScan, Tap7, Xfer, MSG_TX_BUSY};
use super::{CommandReply, Credentials, Event, Journal, PortStatus, SessionId};
use crate::diagnostics::TARGET_ENGINE;
use crate::hops::HopTracker;
use crate::incoming::Directory;
use crate::monitor::{wall_ms, Dir, MonitorAprs, MonitorEntry};
use crate::own_calls::{profile_label, ProfileId};
use crate::pcap::PcapWriter;
use crate::peer::ControlFilter;
use crate::settings::{PortKind, PortSettings, Settings};
use crate::{ssid, text};

/// Höchstwartezeit eines sanften Trennens, danach wird hart getrennt.
pub(super) const GRACEFUL_DISCONNECT_MS: u64 = 30_000;

/// Externes Modem (langsame KW-Strecke): sanftes Trennen wartet so lange
/// ohne Fortschritt (sinkender `BUFFER`); jeder Fortschritt verlängert.
pub(super) const MODEM_DISCONNECT_MS: u64 = 120_000;

/// Getrennte Sitzungen werden so lange nach dem Schließen entfernt
/// (die Oberfläche führt ihren eigenen Verlauf).
pub(super) const REAP_AFTER_MS: u64 = 10 * 60 * 1000;

/// Höchstzahl gleichzeitig laufender Sitzungen.
pub(super) const MAX_LIVE_SESSIONS: usize = 32;

/// Abweisungen derselben (eigenes Rufzeichen, Gegenstelle, Port) innerhalb
/// dieser Frist werden nur einmal gemeldet (die Gegenstelle wiederholt
/// ihren SABM bis zu N2 mal).
pub(super) const REJECT_BUNDLE_MS: u64 = 60_000;

/// Höchstzahl gemeldeter Abweisungen (verschiedene Schlüssel) innerhalb von
/// `REJECT_BUNDLE_MS`: Rufzeichen wählt der Anrufer, gefälschte
/// Absender dürfen das Protokoll nicht beliebig füllen.
pub(super) const MAX_REJECT_REPORTS_PER_WINDOW: usize = 64;

/// Meldung, solange ein Backup eingespielt wird (`SetRestoring`).
pub(super) const MSG_RESTORING: &str = "Einspielen läuft";

/// Port-Kennung für Monitor-Einträge, die keinem Port gehören.
pub(super) const NO_PORT: PortId = PortId(0);

/// Sendeweg eines Ports: AX.25-Frames oder Aufträge an ein externes Modem.
pub(super) enum PortTx {
    Frames(mpsc::Sender<Vec<u8>>),
    /// Unbegrenzt wie im Treiber: Kein Auftrag (vor allem `Abort`) geht verloren.
    ExtModem(mpsc::UnboundedSender<ExtModemCmd>),
}

pub(super) struct Port {
    pub cfg: PortSettings,
    pub tx: PortTx,
    /// Werte, die der Port im Betrieb übernimmt.
    pub live: Option<watch::Sender<LiveParams>>,
    /// Zählt Neustarts des Ports; Meldungen alter Instanzen werden verworfen.
    pub generation: u64,
    pub forwarder: tokio::task::JoinHandle<()>,
    /// Port meldet „bereit“ (Socket gebunden).
    pub up: bool,
    /// Port ist endgültig ausgefallen (Fehlerstatus wurde gemeldet); nur
    /// ein Neustart (`RetryPort`, Einstellungen speichern) hilft.
    pub failed: bool,
    pub last_error: Option<String>,
    /// Zuletzt gemeldeter Grund von „getrennt, verbinde neu“ (KISS); `None`,
    /// solange der Port läuft. Derselbe Grund wird nicht erneut gemeldet.
    pub reconnecting: Option<String>,
}

pub(super) struct Session {
    pub port: PortId,
    pub link: SessionLink,
    /// Empfangstext (UTF-8-Reste und CRLF über Frame-Grenzen).
    pub rx: text::RxDecoder,
    /// Frist (ms), nach der ein zurückgehaltener Rest ausgegeben wird.
    pub rx_flush_at: Option<u64>,
    /// Roher Empfangsabgriff (`Command::RawTap`) an.
    pub raw_tap: bool,
    /// Sitzung einer Automatik (Mail über Funk; `Command::RawTap`): Empfang
    /// nur als Rohdaten und Anzeigetext, keine Reaktion der Engine darauf
    /// (keine Dateiübertragung, kein //COMP, keine Fernsteuerbefehle, keine
    /// hamterm-Erkennung). Nur die Anmelde-Automatik beim Aufbau bleibt.
    pub automation: bool,
    /// Automatik-Sitzung darf Binärmails empfangen, per DIDADIT oder AutoBIN
    /// (`Command::AutomationDidadit`).
    pub automation_didadit: bool,
    /// Automatik-Sitzung hat ihr Ziel erreicht (`Command::TargetReached`):
    /// Knotenmeldungen im Empfangstext wechseln das Ziel nicht mehr.
    pub target_fixed: bool,
    /// Reine Automatik-Sitzung (`Command::PureSession`): keine eigene
    /// Aussendung der Engine.
    pub pure: bool,
    /// Zeitpunkt (ms) des Schließens; Grundlage fürs Aufräumen.
    pub closed_at: Option<u64>,
    /// Sanftes Trennen angefordert: Frist (ms) für das harte Trennen.
    pub disc_deadline: Option<u64>,
    pub stats: LinkStats,
    /// Weiterverbindungen über Knoten (aus dem Empfangstext).
    pub hops: HopTracker,
    /// Entfernt hamterm-Steuerzeilen aus dem Empfangstext.
    pub ctl: ControlFilter,
    /// Zielstation als hamterm erkannt: (Rufzeichen, Version).
    pub peer: Option<(String, String)>,
    /// Zielstation, an die die eigene Kennzeile ging.
    pub sid_sent_to: Option<String>,
    /// Offene Stationsdaten-Anfrage: Frist (ms) für `NoAnswer`.
    pub info_deadline: Option<u64>,
    /// Zeitpunkt (ms) der letzten eigenen Stationsdaten-Antwort (Antwort-Limit).
    pub last_info_reply_ms: Option<u64>,
    /// Zeitpunkt (ms) der letzten eigenen Stationsdaten-Anfrage (Sperre gegen das Antwort-Limit der Gegenstelle).
    pub last_info_request_ms: Option<u64>,
    /// Vom Anrufer aufgebaut (keine Anmelde-Automatik).
    pub incoming: bool,
    /// Anmelde-Automatik: Zeilenpuffer und wartende Abfrage.
    pub login: LoginState,
    /// //COMP aktiv: jeder I-Frame wird gepackt gesendet und entpackt empfangen.
    pub comp: bool,
    /// Sende-Ids, deren `Delivered` nicht gemeldet wird (Zwischenstücke
    /// einer geteilten Sendung, interne Schaltzeilen).
    pub hidden_sends: HashSet<u64>,
    /// //COMP selbst ausgeschaltet: Empfangene Frames werden weiter entpackt
    /// (ungültig gepackte bleiben unverändert), bis die Sendung mit dieser
    /// Id (die Zeile `//COMP 0`) bestätigt ist – bis dahin kann die
    /// Gegenstelle noch gepackt senden. `u64::MAX` = bis zum Verbindungsende
    /// bzw. bis die Gegenstelle selbst `//COMP 0` sendet.
    pub comp_rx_until: Option<u64>,
    /// Laufende AutoBIN-Übertragung (höchstens eine).
    pub xfer: Option<Xfer>,
    /// Zeilen des Empfangsstroms (Kopfzeile `#BIN#`, Antworten `#OK#`).
    pub scan: LineScan,
    /// 7plus-Abzweig im rohen Empfangstext (nur Textmodus, Empfang erlaubt).
    pub tap7: Tap7,
    /// Fähigkeiten der Zielstation aus ihrer Kennzeile (leer = keine/unbekannt).
    pub peer_caps: String,
    /// hamterm-Modus (Absprache, Blöcke).
    pub hmode: HState,
    /// Nachlauf nach dem Modusende (Blöcke der Gegenstelle verwerfen).
    pub hm_tail: Option<Tail>,
    /// Zielstation war bei Verbindungsaufbau bzw. Zielwechsel schon als
    /// Version-3-Gegenstelle bekannt (Schlüssel oder `H` gesehen; 9.9).
    pub hm_known: bool,
    /// In dieser Verbindung bzw. bei diesem Ziel lief schon ein Modus mit
    /// Version 3 bzw. der Hinweis „ohne Signatur“ wurde schon gegeben.
    pub hm_v3_seen: bool,
    /// Frist (ms) für den Hinweis „Gegenstelle ohne Signatur“.
    pub hm_watch: Option<u64>,
    /// Hinweis „Gegenstelle ohne Signatur“ gilt (für `HamtermInfo`).
    pub hm_no_sig: bool,
    /// Station, für die der Hinweis „ohne Signatur“ in dieser Sitzung schon
    /// als Systemzeile kam (einmal je Station, nicht bei jedem Neuaufbau).
    pub hm_sig_noted: Option<String>,
    /// Link steht (Connected oder TimerRecovery seit dem letzten Aufbau).
    pub link_up: bool,
    /// „aufgebaut“ steht für diesen Aufbau schon im Protokoll; die Rückkehr
    /// aus TimerRecovery (Abfrage per T3, Wiederholung) erscheint nicht erneut.
    pub up_logged: std::cell::Cell<bool>,
    /// Zeitpunkt (ms) des Anlegens (`//RT`).
    pub opened_ms: u64,
    /// Angefangene Empfangszeile für die Fernsteuerbefehle.
    pub rc_line: String,
    /// Zeitpunkte (ms) beantworteter Fernsteuerbefehle (Begrenzung je Minute).
    pub rc_times: Vec<u64>,
    /// `//RT`: Kennung der laufenden Umlaufzeit-Messung und Startzeit (ms).
    pub rt_probe: Option<(String, u64)>,
    /// Verschlüsselung endete ohne eigenes Zutun: Eingaben und Dateien
    /// werden abgewiesen, bis der Nutzer „Klartext senden“ bestätigt (9.6).
    pub hm_plain_lock: bool,
    /// Gemeldete Sende-Id je echter Sende-Id (Eingaben, die auf den
    /// Handshake warteten, bekamen einen Platzhalter).
    pub send_alias: HashMap<u64, u64>,
    /// Laufender Aufbau über einen Pfad (`Command::ConnectPath`).
    pub path: Option<crate::route::step::PathStepper>,
}

impl Session {
    /// Empfang im Textmodus: //COMP-Zeilen werden erkannt, die Bytes gehen
    /// an den Text-Dekoder. Während eines AutoBIN-Empfangs `false`: die
    /// Bytes gehen in die Datei, keine Erkennung.
    pub(super) fn text_mode(&self) -> bool {
        !self.xfer.as_ref().is_some_and(Xfer::binary_rx)
    }
}

pub(super) struct Engine {
    /// Laufende Wiederholung einer Bake.
    pub(super) beacon: Option<super::beacon::BeaconRun>,
    /// APRS: Stationstabelle, Dupe-Filter, Ablage.
    pub(super) aprs: super::aprs::AprsState,
    /// Alle Einstellungen; `apply` ersetzt sie zur Laufzeit.
    pub settings: Settings,
    /// Stationsverzeichnis für die Entscheidung über Anrufer; ohne
    /// Verzeichnis wird jeder angenommen, ohne Begrüßung.
    pub directory: Option<Box<dyn Directory>>,
    /// Passwortspeicher für die Anmelde-Automatik.
    pub credentials: Option<Box<dyn Credentials>>,
    /// Zuletzt gemeldete Abweisung (ms) je (eigenes Rufzeichen, Gegenstelle, Port).
    rejected: HashMap<(String, String, PortId), u64>,
    /// Hinweis auf die Obergrenze im laufenden Fenster schon gegeben.
    reject_cap_noted: bool,
    /// Letzte Eingabe des Funkers (ms, `//ACTIVITY`).
    pub last_input_ms: Option<u64>,
    /// Gehörte Stationen (`//MHEARD`).
    pub heard: HashMap<String, super::remote::Heard>,
    pub ports: HashMap<PortId, Port>,
    pub sessions: BTreeMap<SessionId, Session>,
    next_session: u64,
    events: broadcast::Sender<Event>,
    /// Verlustfreier Kanal fürs Verbindungsprotokoll (nur Lebenszyklus).
    journal: Option<Journal>,
    capture: Option<PcapWriter>,
    /// Klartext gepackter hamterm-Chats für den Monitor.
    mon_chat: crate::monitor_chat::ChatWatch,
    /// Mitlesen fremder Verbindungen (TRACE).
    trace: crate::trace::TraceWatch,
    start: Instant,
    /// Backup wird eingespielt: keine neuen Verbindungen (`SetRestoring`).
    pub restoring: bool,
    /// Frist der Dateiübertragung (ms); `None` = 120 s (`EngineOptions`).
    pub transfer_timeout_ms: Option<u64>,
    /// Teildateien, die gerade ein DIDADIT-/YAPP-Empfang offen hat.
    pub open_parts: crate::transfer::files::OpenParts,
    /// Höchste angebotene bzw. angenommene Version des hamterm-Modus
    /// (`MODE_VERSION`; Tests stellen kleinere ein, um eine ältere Station
    /// nachzubilden).
    pub mode_version: u8,
    /// Nächster Platzhalter für die Sende-Id einer wartenden Eingabe
    /// (weit über den Sende-Ids der Links).
    pub next_alias: u64,
    /// Laufzeitzustand der Ports mit externem Modem.
    pub(super) ext: HashMap<PortId, super::extmodem::ExtPort>,
    /// Ports, die dieselbe Frequenz hören.
    pub(super) same_channel: super::same_channel::SameChannel,
}

/// `[Port N] ` vor Protokollzeilen eines Ports (leer ohne Port).
fn port_prefix(port: PortId) -> String {
    if port == NO_PORT {
        String::new()
    } else {
        format!("[Port {}] ", port.0)
    }
}

/// Trenngrund als Text fürs Protokoll (wie `log_end_*` in der Oberfläche).
fn reason_text(r: hamterm_ax25::DisconnectReason) -> &'static str {
    use hamterm_ax25::DisconnectReason as D;
    match r {
        D::Local => "selbst getrennt",
        D::Remote => "von Gegenstelle getrennt",
        D::Timeout => "Zeitüberschreitung",
        D::Refused => "von Gegenstelle abgelehnt",
    }
}

pub(super) fn parse_call(s: &str) -> Result<Callsign, String> {
    Callsign::parse(s.trim()).map_err(|e| format!("Rufzeichen „{s}“ ungültig: {e}"))
}

impl Engine {
    /// Angaben des Rufzeichens, unter dem die Sitzung läuft (`%my…%`-Werte).
    pub(super) fn session_entry(&self, id: SessionId) -> Option<&crate::settings::CallSettings> {
        let s = self.sessions.get(&id)?;
        self.settings.call_entry(&s.link.local().call)
    }

    pub fn new(
        settings: Settings,
        events: broadcast::Sender<Event>,
        journal: Option<Journal>,
        directory: Option<Box<dyn Directory>>,
    ) -> Engine {
        Engine {
            settings,
            directory,
            credentials: None,
            rejected: HashMap::new(),
            reject_cap_noted: false,
            last_input_ms: None,
            heard: HashMap::new(),
            ports: HashMap::new(),
            sessions: BTreeMap::new(),
            next_session: 1,
            events,
            journal,
            capture: None,
            mon_chat: crate::monitor_chat::ChatWatch::new(),
            trace: crate::trace::TraceWatch::new(),
            start: Instant::now(),
            restoring: false,
            transfer_timeout_ms: None,
            open_parts: Default::default(),
            mode_version: crate::peer::MODE_VERSION,
            next_alias: 1 << 48,
            beacon: None,
            aprs: Default::default(),
            ext: HashMap::new(),
            same_channel: Default::default(),
        }
    }

    // --- Zeit ---

    /// Monotone Zeit in ms seit Start der Engine (für die Links).
    pub fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub fn instant_at(&self, ms: u64) -> Instant {
        self.start + std::time::Duration::from_millis(ms)
    }

    /// Frühester Zeitpunkt, an dem `tick` laufen muss.
    pub fn next_deadline(&self) -> Option<u64> {
        self.sessions
            .values()
            .flat_map(|s| {
                [
                    s.link.next_deadline(),
                    s.disc_deadline,
                    s.rx_flush_at,
                    s.ctl.next_deadline(),
                    s.info_deadline,
                    s.login.deadline(),
                    s.xfer.as_ref().and_then(Xfer::deadline),
                    s.hmode.deadline(),
                    s.hm_tail.as_ref().and_then(Tail::deadline),
                    s.hm_watch,
                    s.path.as_ref().and_then(|p| p.deadline()),
                    s.closed_at.map(|t| t + REAP_AFTER_MS),
                ]
            })
            .flatten()
            .chain(self.beacon_deadline())
            .chain(self.aprs_deadline())
            .min()
    }

    /// Bearbeitet abgelaufene Link-Timer, Trennfristen, zurückgehaltenen
    /// Empfangstext und räumt alte getrennte Sitzungen ab.
    pub fn tick(&mut self) {
        let now = self.now_ms();
        self.beacon_tick(now);
        self.aprs_tick(now);
        self.sessions.retain(|_, s| {
            if s.link.state() != LinkState::Disconnected {
                return true;
            }
            // Getrennt ohne Schließzeit: ab jetzt zählen.
            let closed = *s.closed_at.get_or_insert(now);
            closed + REAP_AFTER_MS > now
        });
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            let Some(s) = self.sessions.get_mut(&id) else {
                continue;
            };
            if s.rx_flush_at.is_some_and(|d| d <= now) {
                self.flush_rx(id);
            }
            self.tick_peer(id, now);
            self.hm_tick(id, now);
            self.tick_login(id, now);
            self.tick_xfer(id, now);
            self.path_tick(id, now);
            let Some(s) = self.sessions.get_mut(&id) else {
                continue;
            };
            if s.link.next_deadline().is_some_and(|d| d <= now) {
                let out = s.link.tick(now);
                self.handle_outputs(id, out);
            }
            let Some(s) = self.sessions.get_mut(&id) else {
                continue;
            };
            if s.disc_deadline.is_some_and(|d| d <= now) {
                s.disc_deadline = None;
                let port = s.port;
                let modem = matches!(s.link, SessionLink::Modem(_));
                let out = s.link.disconnect(now);
                self.debug(
                    port,
                    if modem {
                        "Modem sendet seit 120 s nichts mehr – Verbindung wird getrennt"
                    } else {
                        "Daten nach 30 s nicht bestätigt – Verbindung wird getrennt"
                    },
                );
                self.handle_outputs(id, out);
            }
        }
    }

    // --- Ereignisse ---

    pub fn emit(&self, e: Event) {
        self.log_event(&e);
        if let Some(j) = &self.journal {
            if matches!(
                e,
                Event::SessionOpened { .. }
                    | Event::SessionState { .. }
                    | Event::SessionStats { .. }
                    | Event::SessionHops { .. }
                    | Event::IncomingRejected { .. }
                    | Event::AprsEmergency { .. }
                    | Event::AprsBulletinSent { .. }
                    | Event::AprsObjectSent { .. }
                    | Event::ShuttingDown
            ) && !self.unlogged(&e)
            {
                // Fehler nur, wenn das Journal beendet ist.
                let _ = j.send(crate::journal::JournalMsg::Event(e.clone()));
            }
        }
        // Fehler nur, wenn niemand zuhört.
        let _ = self.events.send(e);
    }

    /// Neue oder abgewiesene Verbindung eines eigenen Rufzeichens, das nicht
    /// ins Logbuch soll. Folgeereignisse einer nicht angelegten Sitzung
    /// übergeht das Journal von selbst.
    fn unlogged(&self, e: &Event) -> bool {
        let (Event::SessionOpened { local, .. } | Event::IncomingRejected { local, .. }) = e else {
            return false;
        };
        self.settings.call_entry(local).is_some_and(|c| c.no_log)
    }

    pub fn debug(&self, port: PortId, text: impl Into<String>) {
        self.debug_raw(port, text, Vec::new());
    }

    /// Debug-Eintrag im Monitor; im Protokoll auf Stufe Debug (nur der Text,
    /// nie die Rohdaten).
    pub fn debug_raw(&self, port: PortId, text: impl Into<String>, raw: Vec<u8>) {
        let text = text.into();
        tracing::debug!(target: TARGET_ENGINE, "{}{text}", port_prefix(port));
        self.monitor_debug(port, text, raw);
    }

    /// Meldung zu einer Verbindung: im Monitor wie `debug`, im Protokoll auf
    /// Stufe Info mit beiden Rufzeichen. Keine Inhalte, keine Geheimnisse.
    pub(super) fn link_note(&self, port: PortId, link: &SessionLink, text: &str) {
        tracing::info!(
            target: TARGET_ENGINE,
            "Verbindung {} > {}: {text}",
            link.local(),
            link.remote()
        );
        self.monitor_debug(port, text.to_string(), Vec::new());
    }

    /// Meldung der Anmelde-Automatik: im Monitor wie `debug`, im Protokoll
    /// auf Stufe Info. Nennt nur Rufzeichen, nie Passwörter oder Antworten.
    pub fn login_note(&self, port: PortId, text: impl Into<String>) {
        let text = text.into();
        tracing::info!(target: TARGET_ENGINE, "{}{text}", port_prefix(port));
        self.monitor_debug(port, text, Vec::new());
    }

    fn monitor_debug(&self, port: PortId, text: String, raw: Vec<u8>) {
        self.emit(Event::Monitor(MonitorEntry::debug(
            wall_ms(),
            port,
            text,
            raw,
        )));
    }

    /// Wort für den Protokolleintrag eines Zustandswechsels; `None`: nichts
    /// eintragen (Zwischenzustände, Rückkehr aus TimerRecovery).
    fn state_log_word(&self, id: SessionId, state: LinkState) -> Option<&'static str> {
        let logged = self.sessions.get(&id).map(|s| &s.up_logged);
        match state {
            LinkState::Connected => {
                if logged.is_some_and(|l| l.replace(true)) {
                    return None;
                }
                Some("aufgebaut")
            }
            LinkState::Disconnected => {
                if let Some(l) = logged {
                    l.set(false);
                }
                Some("beendet")
            }
            _ => None,
        }
    }

    /// Verbindungs- und Portereignisse ins Protokoll (ohne Inhalte).
    fn log_event(&self, e: &Event) {
        match e {
            Event::SessionOpened {
                id,
                local,
                remote,
                via,
                incoming,
                ..
            } => {
                let dir = if *incoming { "eingehend" } else { "ausgehend" };
                let via = if via.is_empty() {
                    String::new()
                } else {
                    format!(" via {}", via.join(","))
                };
                tracing::info!(
                    target: TARGET_ENGINE,
                    "Verbindung {local} > {remote}{via} angelegt ({dir}, #{})",
                    id.0
                );
            }
            Event::SessionState { id, state, reason } => {
                let Some(what) = self.state_log_word(*id, *state) else {
                    return;
                };
                let who = match self.sessions.get(id) {
                    Some(s) => format!("{} > {}", s.link.local(), s.link.remote()),
                    None => format!("#{}", id.0),
                };
                match reason {
                    Some(r) => tracing::info!(
                        target: TARGET_ENGINE,
                        "Verbindung {who} {what}: {}",
                        reason_text(*r)
                    ),
                    None => tracing::info!(target: TARGET_ENGINE, "Verbindung {who} {what}"),
                }
            }
            Event::Port { id, status } => {
                let name = self
                    .ports
                    .get(id)
                    .map(|p| p.cfg.name.as_str())
                    .filter(|n| !n.is_empty())
                    .map(|n| format!("{} ({n})", id.0))
                    .unwrap_or_else(|| id.0.to_string());
                match status {
                    PortStatus::Up => {
                        tracing::info!(target: TARGET_ENGINE, "Port {name} gestartet")
                    }
                    PortStatus::Busy(p) => tracing::warn!(
                        target: TARGET_ENGINE,
                        "Port {name} ausgefallen: UDP-Port {p} belegt oder gesperrt"
                    ),
                    PortStatus::Error(t) => {
                        tracing::warn!(target: TARGET_ENGINE, "Port {name} ausgefallen: {t}")
                    }
                    PortStatus::Reconnecting(t) => tracing::warn!(
                        target: TARGET_ENGINE,
                        "Port {name} getrennt, verbinde neu: {t}"
                    ),
                    PortStatus::Off => {
                        tracing::info!(target: TARGET_ENGINE, "Port {name} ausgeschaltet")
                    }
                }
            }
            _ => {}
        }
    }

    /// Monitor-Eintrag und Mitschnitt für einen Frame.
    pub fn monitor_frame(&mut self, port: PortId, dir: Dir, frame: &Frame, raw: &[u8]) {
        self.monitor_frame_aprs(port, dir, frame, raw, None);
    }

    /// Wie `monitor_frame`, mit Verweis auf den APRS-Spurpunkt des Frames.
    pub fn monitor_frame_aprs(
        &mut self,
        port: PortId,
        dir: Dir,
        frame: &Frame,
        raw: &[u8],
        aprs: Option<MonitorAprs>,
    ) {
        let t = wall_ms();
        if let Some(w) = self.capture.as_mut() {
            if let Err(e) = w.write(t, raw) {
                self.capture = None;
                self.debug(NO_PORT, format!("Mitschnitt abgebrochen: {e}"));
            }
        }
        let mut e = MonitorEntry::frame(t, port, dir, frame, raw.to_vec());
        e.aprs = aprs;
        let plain = self.mon_chat.observe(port, frame);
        match &plain {
            Some(crate::monitor_chat::Plain::Text(p)) => e.plain = Some(p.clone()),
            Some(crate::monitor_chat::Plain::Missing) => e.plain_missing = true,
            None => {}
        }
        self.emit(Event::Monitor(e));
        for (id, items) in self.trace.observe(t, port, frame, plain.as_ref()) {
            self.emit(Event::Trace { id, items });
        }
    }

    /// Neue Spur starten: zuerst der Nachlauf als `Event::Trace`, dann die Kennung.
    pub fn trace_start(&mut self, port: PortId, a: &str, b: &str) -> u32 {
        let (id, items) = self.trace.start(wall_ms(), port, a, b);
        self.emit(Event::Trace { id, items });
        id
    }

    /// Spur beenden (unbekannte Kennung wird ignoriert).
    pub fn trace_stop(&mut self, id: u32) {
        self.trace.stop(id);
    }

    /// Sendet einen Frame über den Port (mit Monitor-Eintrag; bei der
    /// Soundkarte erst, wenn der Port ihn als `Sent` meldet – dort werden
    /// wartende Rückmeldungen zusammengefasst und Frames halten bei
    /// belegtem Kanal an).
    pub fn transmit(&mut self, port: PortId, frame: &Frame) {
        if let Some(p) = self.ports.get(&port) {
            if matches!(p.tx, PortTx::ExtModem(_)) {
                let text = format!(
                    "Port {} ist ein Modemport: kein AX.25-Frame möglich – Frame verworfen",
                    p.cfg.name
                );
                self.debug(port, text);
                return;
            }
        }
        let raw = frame.encode();
        let reports_sent = self.ports.get(&port).is_some_and(|p| {
            matches!(
                p.cfg.kind,
                PortKind::Soundcard { .. } | PortKind::SoundcardModem { .. }
            )
        });
        if !reports_sent {
            self.monitor_frame(port, Dir::Tx, frame, &raw);
        }
        let res = match self.ports.get(&port).map(|p| &p.tx) {
            Some(PortTx::Frames(tx)) => tx.try_send(raw),
            // Oben schon abgefangen.
            Some(PortTx::ExtModem(_)) => return,
            None => {
                self.debug(port, "Port nicht vorhanden – Frame verworfen");
                return;
            }
        };
        match res {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                self.debug(port, "Sendepuffer des Ports voll – Frame verworfen")
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.debug(port, "Port nicht offen – Frame verworfen")
            }
        }
    }

    /// Verarbeitet Link-Ausgaben einer Sitzung und prüft danach, ob ein
    /// angefordertes sanftes Trennen jetzt ausgeführt werden kann. Aufträge
    /// einer Modemsitzung gehen vorher und nachher an ihren Port (vorher:
    /// z. B. der Verbindungsaufbau vor den Daten der Begrüßung).
    pub fn handle_outputs(&mut self, id: SessionId, out: Vec<LinkOutput>) {
        self.flush_modem_cmds(id);
        self.process_outputs(id, out);
        self.flush_modem_cmds(id);
    }

    fn process_outputs(&mut self, id: SessionId, mut out: Vec<LinkOutput>) {
        loop {
            let Some(port) = self.sessions.get(&id).map(|s| s.port) else {
                return;
            };
            let mut reason = None;
            // Nachlauf nach eigenem //COMP-Aus endet erst nach dieser Runde:
            // `Data` desselben I-Frames folgt auf sein `Delivered`.
            let mut drain_done = false;
            for o in out {
                match o {
                    LinkOutput::Transmit(f) => self.transmit(port, &f),
                    LinkOutput::Data(d) => self.on_data(id, &d),
                    LinkOutput::Closed(r) => reason = Some(r),
                    LinkOutput::State(state) => {
                        if state == LinkState::Disconnected {
                            // Zurückgehaltener Rest kommt vor der Trennmeldung.
                            self.flush_all(id);
                            self.xfer_closed(id, "Verbindung getrennt");
                            self.comp_closed(id);
                        }
                        let now = self.now_ms();
                        // Erst aufgebaut (nicht zurück aus TimerRecovery nach
                        // einer Wiederholung oder Abfrage per T3).
                        let mut fresh = false;
                        if let Some(s) = self.sessions.get_mut(&id) {
                            s.closed_at = (state == LinkState::Disconnected).then_some(now);
                            match state {
                                LinkState::Connected => {
                                    fresh = !std::mem::replace(&mut s.link_up, true)
                                }
                                LinkState::TimerRecovery => {}
                                _ => s.link_up = false,
                            }
                        }
                        let reason = if state == LinkState::Disconnected {
                            reason.take()
                        } else {
                            None
                        };
                        self.emit(Event::SessionState { id, state, reason });
                        if state == LinkState::Connected {
                            self.login_connected(id);
                            self.path_link_up(id);
                        }
                        if state == LinkState::Disconnected {
                            self.path_closed(id);
                        }
                        if fresh {
                            self.hm_watch_start(id);
                        }
                    }
                    LinkOutput::Delivered(s) => {
                        self.hm_delivered(id);
                        drain_done |= self
                            .sessions
                            .get(&id)
                            .and_then(|x| x.comp_rx_until)
                            .is_some_and(|u| s.0 >= u);
                        let hidden = self
                            .sessions
                            .get_mut(&id)
                            .is_some_and(|x| x.hidden_sends.remove(&s.0));
                        if !hidden && !self.xfer_delivered(id, s.0) {
                            // Platzhalter einer Eingabe, die auf den Handshake wartete.
                            let send = self
                                .sessions
                                .get_mut(&id)
                                .and_then(|x| x.send_alias.remove(&s.0))
                                .unwrap_or(s.0);
                            self.emit(Event::Delivered { id, send });
                        }
                    }
                    LinkOutput::Reset => {
                        self.emit(Event::SessionReset { id });
                        self.hm_log(
                            id,
                            "neu aufgebaut, ohne getrennt zu sein (Daten können fehlen)",
                        );
                        // Ein laufender Knotenschritt des Pfads ist damit verloren.
                        self.path_reset(id);
                        // Daten können fehlen oder doppelt sein: Übertragung scheitert.
                        self.xfer_closed(id, "Verbindung neu aufgebaut");
                        // BYE (nach dem Neuaufbau gesendet): Hinter einem Knoten
                        // merkt die Gegenstelle den Neuaufbau nicht und bliebe im
                        // Modus. Direkt verbunden verwirft ihr Nachlauf das BYE.
                        self.hm_end_unsynced(id, "Verbindung neu aufgebaut", true);
                        // Neu aufgebauter Link: Erkennung gilt nicht mehr (wie beim Zielwechsel).
                        self.target_changed(id);
                        // Neu aufgebaut: eine wartende Anmeldeabfrage verfällt.
                        self.end_login(id);
                    }
                    LinkOutput::Debug(t) => self.debug(port, t),
                }
            }
            if drain_done {
                self.comp_drain_end(id);
            }
            let now = self.now_ms();
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let stats = s.link.stats();
            if stats != s.stats {
                s.stats = stats;
                self.emit(Event::SessionStats { id, stats });
            }
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            if s.disc_deadline.is_none() {
                return;
            }
            match s.link.state() {
                LinkState::Disconnected | LinkState::Disconnecting => {
                    s.disc_deadline = None;
                    return;
                }
                _ if s.link.has_pending_data() => return,
                _ => {
                    s.disc_deadline = None;
                    out = s.link.disconnect(now);
                }
            }
        }
    }

    /// Gibt einen zurückgehaltenen Empfangsrest sofort aus.
    fn flush_rx(&mut self, id: SessionId) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.rx_flush_at = None;
        let text = s.rx.flush();
        self.emit_text(id, text);
    }

    /// Gibt `data` als Text aus und den Dekoder-Rest gleich mit (Ende der
    /// Verbindung: nichts wartet mehr auf Folgebytes).
    pub(super) fn flush_text(&mut self, id: SessionId, data: &[u8]) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let mut text = s.rx.push(data);
        text.push_str(&s.rx.flush());
        s.rx_flush_at = None;
        self.emit_text(id, text);
    }

    /// Gibt alles Zurückgehaltene aus (Dekoder, Steuerzeilenfilter) und
    /// beendet eine offene Stationsdaten-Anfrage (Verbindung endet).
    fn flush_all(&mut self, id: SessionId) {
        // Zuerst: Reste nach dem Ende werden nicht mehr beantwortet.
        self.end_login(id);
        // Gehaltene Blockbytes gehen als Text in den Dekoder, dann hinaus.
        self.hm_end(id, "Verbindung getrennt", false);
        self.hm_tail_end(id);
        self.flush_rx(id);
        self.end_peer_session(id);
    }

    /// Empfangene I-Frame-Daten: entpacken (//COMP), dann im hamterm-Modus
    /// in Text und Blöcke zerlegen (`hm_rx`), sonst AutoBIN-Abzweig bzw.
    /// Text (`rx_stream`).
    fn on_data(&mut self, id: SessionId, d: &[u8]) {
        let data = self.unpack(id, d).into_owned();
        // Roher Abgriff vor allem anderen: nichts darunter kann Bytes schlucken.
        if self.sessions.get(&id).is_some_and(|s| s.raw_tap) {
            self.emit(Event::SessionRaw {
                id,
                data: data.clone(),
            });
        }
        if self
            .sessions
            .get(&id)
            .is_some_and(|s| s.automation && (s.automation_didadit || s.xfer.is_some()))
        {
            // Automatik mit erlaubtem DIDADIT (Binärmail holen).
            return self.automation_rx(id, &data);
        }
        if self.sessions.get(&id).is_some_and(|s| s.automation) {
            // Automatik: nur Anzeige, kein Modus, kein AutoBIN/7plus/YAPP/
            // DIDADIT, keine //COMP-Umschaltung.
            let now = self.now_ms();
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let text = s.rx.push(&data);
            s.rx_flush_at = s.rx.has_pending().then_some(now + text::RX_FLUSH_MS);
            self.emit_text(id, text);
            return;
        }
        if let Some(n) = self.hm_accept_split(id, &data) {
            // Annahme und erste Blöcke im selben Frame: nach der Zeile umschalten.
            self.rx_stream(id, &data[..n]);
            if !self.hm_active(id) {
                // Annahme nicht übernommen (BYE ist unterwegs): der Rest sind
                // Blöcke der Gegenstelle, kein Terminaltext.
                if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                    self.debug(
                        port,
                        format!(
                            "hamterm-Modus: {} B nach verworfener Annahme verworfen",
                            data.len() - n
                        ),
                    );
                }
                return;
            }
            return self.on_data_plain(id, &data[n..]);
        }
        self.on_data_plain(id, &data);
    }

    /// Entpackte Daten an den Modus bzw. den bisherigen Weg.
    fn on_data_plain(&mut self, id: SessionId, data: &[u8]) {
        if self.hm_active(id) {
            self.hm_rx(id, data);
        } else if !self.hm_tail_rx(id, data) {
            self.rx_stream(id, data);
        }
    }

    /// Textbytes: 7plus-Abzweig (roh, vor allem anderen), dann
    /// //COMP-Erkennung, Dekoder, Ausgabe; fertige 7plus-Teile danach an
    /// den Sammler.
    pub(super) fn text_bytes(&mut self, id: SessionId, data: &[u8]) {
        let now = self.now_ms();
        let receive = self.settings.transfer.autobin_receive;
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        let tap_on = receive && s.text_mode();
        if !tap_on && !s.tap7.is_idle() {
            // Empfang ausgeschaltet bzw. Binärmodus: Abzweig zurücksetzen,
            // zurückgehaltene Zeile zuerst als Text.
            self.tap7_reset(id, "7plus-Empfang aus");
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let mut tapped = None;
        let data = if tap_on {
            let mut out = s.tap7.feed(data);
            let pass = std::mem::take(&mut out.pass);
            tapped = Some(out);
            std::borrow::Cow::Owned(pass)
        } else {
            std::borrow::Cow::Borrowed(data)
        };
        let data: &[u8] = &data;
        // Nur im Textmodus (nicht während einer Binärübertragung) schaltet
        // eine empfangene Zeile //COMP um; sie bleibt Text. Auch im
        // hamterm-Modus: die Gegenstelle hat dann während ihres Angebots
        // umgeschaltet (Übertragung mit //COMP), ihr BYE kommt gepackt.
        let switch = if s.text_mode() {
            comp::comp_switch_in(data)
        } else {
            None
        };
        let text = s.rx.push(data);
        s.rx_flush_at = s.rx.has_pending().then_some(now + text::RX_FLUSH_MS);
        self.emit_text(id, text);
        // Umschalten nach dem Text: gilt ab dem nächsten Frame.
        if let Some(on) = switch {
            if !on {
                // Die Gegenstelle sendet ab jetzt ungepackt.
                self.comp_drain_end(id);
            }
            self.set_comp_state(id, on, true);
        }
        if let Some(out) = tapped {
            self.sevenplus_out(id, out);
        }
    }

    /// Entfernt Steuerzeilen aus dem Empfangstext, meldet den Rest und
    /// verarbeitet danach die Steuerzeilen in Reihenfolge.
    pub(super) fn emit_text(&mut self, id: SessionId, text: String) {
        if text.is_empty() {
            return;
        }
        if self.sessions.get(&id).is_some_and(|s| s.automation) {
            return self.emit_automation(id, text);
        }
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let (text, controls) = s.ctl.push(&text, now);
        // Reihenfolge: erst der Text (kann über `*** connected to` / `*** reconnected to`
        // das Ziel wechseln), dann die Steuerzeilen. Stehen Meldung und Kennzeile im
        // selben Paket, gilt die Kennzeile daher immer für das neue Ziel – auch wenn
        // sie im Paket vor der Meldung stand (Knoten schicken die Kennzeile des Ziels
        // erst nach `*** connected to`, das ist der übliche Fall).
        self.emit_plain(id, text);
        for c in controls {
            self.on_control(id, c);
        }
    }

    /// Meldet Text ohne Steuerzeilen und danach eine erkannte Weiterverbindung.
    pub(super) fn emit_plain(&mut self, id: SessionId, text: String) {
        if text.is_empty() {
            return;
        }
        // Im Modus mit Version 3 ist Text außerhalb der Blöcke nicht signiert (9.5).
        let unverified = self.hm_has_sec(id);
        self.emit(Event::SessionData {
            id,
            text: text.clone(),
            unverified,
            encryption: None,
            unencrypted: false,
        });
        // Zeilenweise: Text bis einschließlich einer Weiterverbindungs-Meldung
        // gilt noch dem alten Ziel (Anmelde-Automatik), erst danach dem neuen.
        for piece in text.split_inclusive('\n') {
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let hops = s.hops.push(piece);
            self.on_login_text(id, piece);
            if let Some(hops) = hops {
                self.emit(Event::SessionHops { id, hops });
                self.target_changed(id);
                self.login_target_changed(id);
            }
            self.path_text(id, piece);
            self.remote_feed(id, piece);
        }
    }

    /// Empfangstext einer Automatik-Sitzung: anzeigen; bis das Ziel erreicht
    /// ist, Weiterverbindungen verfolgen (die Anmelde-Automatik schaltet für
    /// das Ziel scharf), danach nur noch eine wartende Anmeldung bedienen.
    /// Keine hamterm-Steuerzeilen, keine Fernsteuerbefehle.
    fn emit_automation(&mut self, id: SessionId, text: String) {
        self.emit(Event::SessionData {
            id,
            text: text.clone(),
            unverified: false,
            encryption: None,
            unencrypted: false,
        });
        for piece in text.split_inclusive('\n') {
            let Some(s) = self.sessions.get_mut(&id) else {
                return;
            };
            let hops = if s.target_fixed {
                None
            } else {
                s.hops.push(piece)
            };
            self.on_login_text(id, piece);
            if let Some(hops) = hops {
                self.emit(Event::SessionHops { id, hops });
                self.target_changed(id);
                self.login_target_changed(id);
            }
        }
    }

    // --- Sitzungen ---

    /// Laufende Verbindungen als (eigenes Rufzeichen, Gegenstelle, Port).
    fn active(&self) -> Vec<(Callsign, Callsign, PortId)> {
        self.sessions
            .values()
            .filter(|s| s.link.state() != LinkState::Disconnected)
            .map(|s| (s.link.local().clone(), s.link.remote().clone(), s.port))
            .collect()
    }

    /// Anzahl laufender (nicht getrennter) Sitzungen.
    pub fn live_count(&self) -> usize {
        self.sessions
            .values()
            .filter(|s| s.link.state() != LinkState::Disconnected)
            .count()
    }

    /// Sitzung mit laufendem Link für (eigenes Rufzeichen, Gegenstelle, Port).
    pub fn live_session(
        &self,
        local: &Callsign,
        remote: &Callsign,
        port: PortId,
    ) -> Option<SessionId> {
        self.sessions
            .iter()
            .find(|(_, s)| {
                s.port == port
                    && s.link.state() != LinkState::Disconnected
                    && s.link.local() == local
                    && s.link.remote() == remote
            })
            .map(|(id, _)| *id)
    }

    /// Meldet einen abgewiesenen Verbindungswunsch (`IncomingRejected`),
    /// höchstens einmal je (eigenes Rufzeichen, Gegenstelle, Port) innerhalb
    /// von `REJECT_BUNDLE_MS` seit der letzten Meldung.
    pub fn report_rejected(
        &mut self,
        port: PortId,
        local: String,
        remote: String,
        via: Vec<String>,
    ) {
        let now = self.now_ms();
        self.rejected
            .retain(|_, t| now.saturating_sub(*t) < REJECT_BUNDLE_MS);
        if self.rejected.len() < MAX_REJECT_REPORTS_PER_WINDOW {
            self.reject_cap_noted = false;
        }
        let key = (local, remote, port);
        if self.rejected.contains_key(&key) {
            return;
        }
        if self.rejected.len() >= MAX_REJECT_REPORTS_PER_WINDOW {
            // Das DM ging trotzdem hinaus; nur der Protokolleintrag entfällt.
            if !self.reject_cap_noted {
                self.reject_cap_noted = true;
                self.debug(
                    port,
                    format!(
                        "Obergrenze erreicht: mehr als {MAX_REJECT_REPORTS_PER_WINDOW} \
                         abgewiesene Anrufer in 60 s – weitere werden nicht protokolliert"
                    ),
                );
            }
            return;
        }
        let (local, remote, _) = key.clone();
        self.rejected.insert(key, now);
        let port_name = self
            .ports
            .get(&port)
            .map(|p| p.cfg.name.clone())
            .unwrap_or_default();
        self.emit(Event::IncomingRejected {
            local,
            remote,
            port,
            port_name,
            via,
        });
    }

    /// Neue Sitzung anlegen; eine getrennte alte mit demselben Schlüssel
    /// wird ersetzt.
    pub fn add_session(
        &mut self,
        port: PortId,
        link: SessionLink,
        via: Vec<String>,
        incoming: bool,
        ssid_auto: bool,
        out: Vec<LinkOutput>,
    ) -> SessionId {
        let (local, remote) = (link.local().clone(), link.remote().clone());
        let link_state = link.state();
        self.sessions.retain(|_, s| {
            !(s.port == port
                && s.link.state() == LinkState::Disconnected
                && *s.link.local() == local
                && *s.link.remote() == remote)
        });
        let id = SessionId(self.next_session);
        self.next_session += 1;
        let port_name = self
            .ports
            .get(&port)
            .map(|p| p.cfg.name.clone())
            .unwrap_or_default();
        self.emit(Event::SessionOpened {
            id,
            local: local.to_string(),
            remote: remote.to_string(),
            port,
            via,
            incoming,
            ssid_auto,
            port_name,
        });
        self.sessions.insert(
            id,
            Session {
                port,
                link,
                rx: text::RxDecoder::default(),
                rx_flush_at: None,
                raw_tap: false,
                automation: false,
                target_fixed: false,
                pure: false,
                automation_didadit: false,
                // Schon getrennt angelegt (ohne State-Ausgabe): Aufräumfrist
                // läuft ab jetzt.
                closed_at: (link_state == LinkState::Disconnected).then_some(self.now_ms()),
                disc_deadline: None,
                stats: LinkStats::default(),
                hops: HopTracker::new(&remote.to_string()),
                ctl: ControlFilter::new(),
                peer: None,
                sid_sent_to: None,
                info_deadline: None,
                last_info_reply_ms: None,
                last_info_request_ms: None,
                incoming,
                login: LoginState::default(),
                comp: false,
                hidden_sends: HashSet::new(),
                comp_rx_until: None,
                xfer: None,
                scan: LineScan::default(),
                tap7: Tap7::default(),
                peer_caps: String::new(),
                hmode: HState::Off,
                hm_tail: None,
                hm_known: false,
                hm_v3_seen: false,
                hm_watch: None,
                hm_no_sig: false,
                hm_sig_noted: None,
                link_up: false,
                up_logged: std::cell::Cell::new(false),
                opened_ms: self.now_ms(),
                rc_line: String::new(),
                rc_times: Vec::new(),
                rt_probe: None,
                hm_plain_lock: false,
                send_alias: HashMap::new(),
                path: None,
            },
        );
        self.handle_outputs(id, out);
        id
    }

    /// Eingabe gesperrt, bis der Nutzer den Klartext bestätigt (9.6 Punkt 5).
    pub(super) fn plain_lock_check(&self, id: SessionId) -> Result<(), String> {
        if self.sessions.get(&id).is_some_and(|s| s.hm_plain_lock) {
            return Err(super::MSG_PLAIN_LOCKED.into());
        }
        Ok(())
    }

    /// Sperre fürs Einspielen setzen oder lösen; meldet die Zahl laufender
    /// Sitzungen (alles außer getrennt, also auch im Aufbau und beim Trennen).
    pub fn set_restoring(&mut self, on: bool) -> Result<CommandReply, String> {
        self.restoring = on;
        let n = u32::try_from(self.live_count()).unwrap_or(u32::MAX);
        Ok(CommandReply::Sessions(n))
    }

    /// Einstellungen von `port`, wenn er läuft; sonst der Grund als Text.
    pub(super) fn port_ready(&self, port: PortId) -> Result<PortSettings, String> {
        let Some(p) = self.ports.get(&port) else {
            return Err(match self.settings.ports.iter().find(|p| p.id == port) {
                Some(s) if !s.enabled => format!("Port {} ist ausgeschaltet", s.name),
                _ => format!("Port {} nicht vorhanden", port.0),
            });
        };
        if p.failed || !p.up {
            let why = match (&p.last_error, p.failed, &p.reconnecting) {
                (Some(e), true, _) => e.clone(),
                (None, true, _) => "Port ausgefallen".to_string(),
                (_, false, Some(r)) => format!("getrennt, verbinde neu ({r})"),
                (_, false, None) => "wird noch geöffnet".to_string(),
            };
            return Err(format!("Port {} nicht bereit: {why}", p.cfg.name));
        }
        Ok(p.cfg.clone())
    }

    pub fn connect(
        &mut self,
        port: PortId,
        profile: ProfileId,
        remote: &str,
        via: &[String],
    ) -> Result<CommandReply, String> {
        self.connect_as(port, profile, remote, via, None)
    }

    /// Wie `connect`; `local` gibt das eigene Rufzeichen fest vor: genau das
    /// Grundrufzeichen des Profils mit einer SSID aus dessen Pool.
    pub fn connect_as(
        &mut self,
        port: PortId,
        profile: ProfileId,
        remote: &str,
        via: &[String],
        local: Option<&str>,
    ) -> Result<CommandReply, String> {
        if self.restoring {
            return Err(MSG_RESTORING.into());
        }
        let cfg = self.port_ready(port)?;
        let params = cfg.link.clone();
        let Some((entry, prof)) = self.settings.profile(profile) else {
            return Err(format!("Unterkonfiguration {profile} nicht vorhanden"));
        };
        let label = profile_label(entry, prof);
        if !prof.has_port(port) {
            return Err(format!("Port {} ist {label} nicht zugeordnet", cfg.name));
        }
        let own = parse_call(entry.call.trim())
            .map_err(|e| format!("Eigenes Rufzeichen „{}“ ungültig: {e}", entry.call))?;
        let pool = prof.ssids.clone();
        let remote = parse_call(remote)?;
        let modem = cfg.is_ext_modem();
        if modem {
            self.ext_connect_check(port, &cfg.name, via)?;
        }
        if self.live_count() >= MAX_LIVE_SESSIONS {
            return Err(format!(
                "Höchstens {MAX_LIVE_SESSIONS} gleichzeitige Verbindungen möglich"
            ));
        }
        if via.len() > MAX_DIGIS {
            return Err(format!("Höchstens {MAX_DIGIS} Digipeater möglich"));
        }
        let via = via
            .iter()
            .map(|v| parse_call(v))
            .collect::<Result<Vec<_>, _>>()?;
        let active = self.active();
        let (local, auto) = match local {
            Some(c) => {
                let call = parse_call(c)
                    .ok()
                    .filter(|l| l.call == own.call && pool.contains(&l.ssid))
                    .ok_or_else(|| {
                        format!(
                            "Rufzeichen {c} ist auf Port {} nicht eingerichtet",
                            cfg.name
                        )
                    })?;
                (call, false)
            }
            None => ssid::choose_in_pool(
                &own,
                &pool,
                &remote,
                &active,
                self.settings.station.auto_ssid,
            )
            .map_err(|_| format!("Keine freie SSID in {label}"))?,
        };
        // Dasselbe eigene Rufzeichen nie zweimal zur selben Gegenstelle –
        // auch nicht über einen anderen Port.
        if let Some(p) = active
            .iter()
            .find(|(l, r, _)| *l == local && *r == remote)
            .map(|(_, _, p)| *p)
        {
            let name = self
                .ports
                .get(&p)
                .map(|x| x.cfg.name.clone())
                .unwrap_or_else(|| p.0.to_string());
            return Err(format!(
                "Mit {remote} besteht schon eine Verbindung als {local} (Port {name})"
            ));
        }
        let via_s = via.iter().map(Callsign::to_string).collect();
        let mut link = if modem {
            SessionLink::Modem(ModemLink::new_outgoing(local, remote, params))
        } else {
            SessionLink::Ax25(Link::new(local, remote, via, params))
        };
        let out = link.connect(self.now_ms());
        let id = self.add_session(port, link, via_s, false, auto, out);
        Ok(CommandReply::Session(id))
    }

    /// `Command::ConnectGateway`: wie `connect`, die Sitzung ist aber vom
    /// Anlegen an eine reine Automatik-Sitzung (roher Abgriff, Automatik,
    /// `pure`). Alles in einem Befehl: Kein Frame der Gegenstelle (UA,
    /// gleich danach eine hamterm-Kennung) wird verarbeitet, bevor die
    /// Sitzung rein ist – sonst böte die Engine den hamterm-Modus an und
    /// die Antwort der Gegenstelle landete im Abgriff.
    pub fn connect_gateway(
        &mut self,
        port: PortId,
        profile: ProfileId,
        remote: &str,
        via: &[String],
        local: Option<&str>,
    ) -> Result<CommandReply, String> {
        let reply = self.connect_as(port, profile, remote, via, local)?;
        if let CommandReply::Session(id) = reply {
            let pure = self.set_raw_tap(id, true).and_then(|_| self.set_pure(id));
            if let Err(e) = pure {
                let _ = self.disconnect(id);
                return Err(e);
            }
        }
        Ok(reply)
    }

    /// Eingabe des Nutzers senden (`Command::Send`): wie `send`, zusätzlich
    /// beendet jede Eingabe ein Warten der Anmelde-Automatik; nach
    /// `sys`/`priv` wartet die SysOp-Anmeldung auf eine Abfrage.
    /// Eine getippte Zeile `//COMP 1|0|ON|OFF`, die den Zustand ändert, wirkt
    /// wie `SetCompression` (die Zeile geht genau einmal hinaus).
    /// Steht in einem mehrzeiligen Text eine solche Zeile, wird bis
    /// einschließlich dieser Zeile im alten Zustand gesendet und danach
    /// umgeschaltet (wie die Gegenstelle, die nach dem Frame umschaltet).
    /// Im hamterm-Modus geht die Eingabe als Chat-Blöcke (`hm_send_chat`),
    /// auch eine getippte //COMP-Zeile.
    /// Nach einem Ende der Verschlüsselung durch die Gegenstelle (bzw. durch
    /// das Modusende) wird die Eingabe abgewiesen, bis der Nutzer
    /// `ConfirmPlaintext` gibt (Anti-Ziel: nie unbemerkt im Klartext).
    pub fn send_user(&mut self, id: SessionId, text: &str) -> Result<CommandReply, String> {
        // Reine Sitzung (Winlink-Gateway): Eingaben verfälschten B2F; die
        // Oberfläche sperrt sie auch, hier gilt es ab dem ersten Augenblick.
        if self.sessions.get(&id).is_some_and(|s| s.pure) {
            return Err(super::MSG_PURE_INPUT.into());
        }
        self.plain_lock_check(id)?;
        if self.path_busy(id) {
            return Err(super::MSG_PATH_BUSY.into());
        }
        self.last_input_ms = Some(self.now_ms());
        if self.hm_active(id) {
            self.send_check(id, false)?;
            let sid = self.hm_send_chat(id, text)?;
            self.on_user_input(id, text);
            return Ok(CommandReply::Sent(sid));
        }
        if self.sessions.get(&id).is_some_and(|s| {
            s.xfer.is_some()
                && text
                    .split('\n')
                    .any(|l| comp::parse_comp_line(l.as_bytes()).is_some_and(|on| on != s.comp))
        }) {
            // Umschalten während einer Dateiübertragung verfälschte die Daten.
            return Err(MSG_TX_BUSY.into());
        }
        let sid = match self.typed_comp(id, text) {
            Some(r) => r?,
            None => self.send_comp_lines(id, text)?,
        };
        self.on_user_input(id, text);
        Ok(CommandReply::Sent(sid))
    }

    /// Text mit eingebetteten //COMP-Zeilen: je Zustandswechsel ein eigenes
    /// Senden, danach umschalten. Liefert die Sende-Id des letzten Stücks.
    fn send_comp_lines(&mut self, id: SessionId, text: &str) -> Result<u64, String> {
        let Some(mut cur) = self.sessions.get(&id).map(|s| s.comp) else {
            return self.send_id(id, text);
        };
        let mut start = 0;
        let mut pos = 0;
        let mut last: Option<u64> = None;
        for line in text.split_inclusive('\n') {
            let line_start = pos;
            pos += line.len();
            match comp::parse_comp_line(line.as_bytes()) {
                Some(on) if on != cur => {
                    // Text davor und die Schaltzeile getrennt senden: so steht
                    // die Zeile allein in einem Frame (nie über eine Frame-Grenze
                    // geteilt) und ist das Letzte vor dem Umschalten.
                    if line_start > start {
                        let sid = self.send_id(id, &text[start..line_start])?;
                        self.replace_last(id, &mut last, sid);
                    }
                    let sid = self.send_id(id, line)?;
                    self.replace_last(id, &mut last, sid);
                    self.set_comp_state(id, on, false);
                    if !on {
                        self.comp_drain_until(id, sid);
                    }
                    cur = on;
                    start = pos;
                }
                _ => {}
            }
        }
        if start < text.len() || last.is_none() {
            let sid = self.send_id(id, &text[start..])?;
            self.replace_last(id, &mut last, sid);
        }
        last.ok_or_else(|| "Nichts zu senden".into())
    }

    /// Merkt `sid` als letzte Sendung; die Zustellung der vorigen wird verschluckt.
    pub(super) fn replace_last(&mut self, id: SessionId, last: &mut Option<u64>, sid: u64) {
        if let Some(prev) = last.replace(sid) {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.hidden_sends.insert(prev);
            }
        }
    }

    pub fn send(&mut self, id: SessionId, text: &str) -> Result<CommandReply, String> {
        self.send_id(id, text).map(CommandReply::Sent)
    }

    /// `Command::RawTap`: roher Empfangsabgriff der Sitzung ein/aus; schaltet
    /// zugleich den Automatik-Betrieb der Sitzung (`Session::automation`).
    pub fn set_raw_tap(&mut self, id: SessionId, on: bool) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        s.raw_tap = on;
        s.automation = on;
        if !on {
            s.target_fixed = false;
            s.automation_didadit = false;
            s.pure = false;
        }
        Ok(CommandReply::None)
    }

    /// `Command::PureSession`: Automatik-Sitzung ohne eigene Aussendung der
    /// Engine; eine wartende Anmelde-Automatik endet.
    pub fn set_pure(&mut self, id: SessionId) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if !s.automation {
            return Err("Reine Sitzung nur in einer Automatik-Sitzung".into());
        }
        s.pure = true;
        self.end_login(id);
        Ok(CommandReply::None)
    }

    /// `Command::AutomationDidadit`: Binärempfang (DIDADIT, AutoBIN) der
    /// Automatik-Sitzung erlauben bzw. sperren.
    pub fn set_automation_didadit(
        &mut self,
        id: SessionId,
        on: bool,
    ) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if on && !s.automation {
            return Err("DIDADIT nur in einer Automatik-Sitzung".into());
        }
        s.automation_didadit = on;
        Ok(CommandReply::None)
    }

    /// `Command::TargetReached`: Die Automatik-Sitzung ist am Ziel;
    /// Knotenmeldungen im Empfangstext gelten ab jetzt nicht mehr.
    pub fn set_target_reached(&mut self, id: SessionId) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        s.target_fixed = true;
        Ok(CommandReply::None)
    }

    /// `Command::SendRaw`: Rohbytes ohne Zeichensatz über `link_send`
    /// (bei //COMP gepackt); gesperrt wie `Send` während einer Übertragung.
    /// In einer Automatik-Sitzung beendet eine Sendung (wie eine Eingabe)
    /// das Warten der Anmelde-Automatik.
    pub fn send_raw(&mut self, id: SessionId, data: &[u8]) -> Result<CommandReply, String> {
        self.send_check(id, false)?;
        if self.sessions.get(&id).is_some_and(|s| s.automation) {
            self.end_login(id);
        }
        self.link_send(id, data).map(CommandReply::Sent)
    }

    /// Text senden (Zeichensatz laut Port, über `link_send`); liefert die Sende-Id.
    pub(super) fn send_id(&mut self, id: SessionId, text: &str) -> Result<u64, String> {
        self.send_text(id, text, false)
    }

    /// Wie `send_id`; `internal` = Sendung der laufenden Übertragung selbst
    /// (nicht durch deren Sendesperre gesperrt).
    pub(super) fn send_text(
        &mut self,
        id: SessionId,
        text: &str,
        internal: bool,
    ) -> Result<u64, String> {
        self.send_check(id, internal)?;
        let cs = self
            .sessions
            .get(&id)
            .and_then(|s| self.ports.get(&s.port))
            .map(|p| p.cfg.tx_charset)
            .unwrap_or_default();
        let data = text::encode_tx(text, cs);
        self.link_send(id, &data)
    }

    /// Darf jetzt gesendet werden? (verbunden, nicht im Trennen, keine
    /// sendegesperrte Übertragung außer bei `internal`).
    pub(super) fn send_check(&self, id: SessionId, internal: bool) -> Result<(), String> {
        let s = self
            .sessions
            .get(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        match s.link.state() {
            LinkState::Disconnected | LinkState::Disconnecting => {
                Err("Sitzung ist nicht verbunden".into())
            }
            _ if s.disc_deadline.is_some() => Err("Sitzung wird getrennt".into()),
            // Text zwischen den Binärdaten würde die Datei verfälschen.
            _ if !internal && s.xfer.as_ref().is_some_and(Xfer::blocks_send) => {
                Err(MSG_TX_BUSY.into())
            }
            _ => Ok(()),
        }
    }

    pub fn disconnect(&mut self, id: SessionId) -> Result<CommandReply, String> {
        let now = self.now_ms();
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        let port = s.port;
        // Pfad-Aufbau endet (die Verbindung zum Knoten wird getrennt).
        self.path_abort(id);
        let Some(s) = self.sessions.get_mut(&id) else {
            return Ok(CommandReply::None);
        };
        if s.xfer.as_ref().is_some_and(Xfer::blocks_send) {
            // Senden endet: sonst füllt der Nachschub die Warteschlange und
            // das sanfte Trennen wartet bis zur Frist.
            self.tx_stop_for_disconnect(id);
        }
        // hamterm-Datei: sonst schiebt der Planer weiter Blöcke nach.
        self.hm_file_stop(id, "Verbindung wird getrennt");
        let Some(s) = self.sessions.get_mut(&id) else {
            return Ok(CommandReply::None);
        };
        if s.disc_deadline.is_some() || s.link.state() == LinkState::Disconnecting {
            // Erneutes Trennen (beim Warten auf die Daten oder auf UA): hart,
            // ein DISC (falls noch keins unterwegs ist), sofort lokal getrennt.
            s.disc_deadline = None;
            let out = s.link.disconnect_now();
            self.debug(port, "Erneutes Trennen: sofort getrennt");
            self.handle_outputs(id, out);
        } else if s.link.has_pending_data()
            && matches!(
                s.link.state(),
                LinkState::Connected | LinkState::TimerRecovery
            )
        {
            // Im Verbindungsaufbau wird nicht gewartet: Der Link bricht ab
            // (ein DISC, sofort getrennt). Im Zustand `Disconnecting` trennt
            // ein erneutes Trennen sofort lokal.
            if matches!(s.link, SessionLink::Modem(_)) {
                s.disc_deadline = Some(now + MODEM_DISCONNECT_MS);
                self.debug(
                    port,
                    "Trennen wartet, bis das Modem die Daten gesendet hat (bis 120 s ohne \
                     Fortschritt; erneut Trennen = sofort)",
                );
            } else {
                s.disc_deadline = Some(now + GRACEFUL_DISCONNECT_MS);
                self.debug(
                    port,
                    "Trennen wartet auf Bestätigung der gesendeten Daten (höchstens 30 s; \
                     erneut Trennen = sofort)",
                );
            }
        } else {
            let out = s.link.disconnect(now);
            self.handle_outputs(id, out);
        }
        Ok(CommandReply::None)
    }

    /// Trennt sofort alle laufenden Sitzungen, deren eigenes Rufzeichen auf
    /// ihrem Port keiner Unterkonfiguration mehr zugeordnet ist (Port
    /// abgehakt oder Rufzeichen gelöscht). Eine Änderung nur des SSID-Pools
    /// trennt nicht. Sitzungen, die schon getrennt sind oder gerade trennen,
    /// bleiben unberührt.
    pub fn disconnect_unassigned(&mut self) {
        let now = self.now_ms();
        let ids: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                !matches!(
                    s.link.state(),
                    LinkState::Disconnected | LinkState::Disconnecting
                ) && !self
                    .settings
                    .call_allowed_on_port(&s.link.local().call, s.port)
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            let Some(s) = self.sessions.get(&id) else {
                continue;
            };
            let port = s.port;
            let local = s.link.local().to_string();
            let name = self
                .ports
                .get(&port)
                .map(|p| p.cfg.name.clone())
                .or_else(|| {
                    self.settings
                        .ports
                        .iter()
                        .find(|p| p.id == port)
                        .map(|p| p.name.clone())
                })
                .unwrap_or_else(|| port.0.to_string());
            self.debug(
                port,
                format!(
                    "Rufzeichen {local} auf Port {name} nicht mehr zugeordnet – Verbindung wird getrennt"
                ),
            );
            if let Some(s) = self.sessions.get_mut(&id) {
                s.disc_deadline = None;
                let out = s.link.disconnect(now);
                self.handle_outputs(id, out);
            }
        }
    }

    /// Programmende: trennt alle laufenden Sitzungen ohne Warten auf
    /// unbestätigte Daten (je ein DISC). Liefert die Anzahl.
    /// Laufende Übertragungen enden vorher (`.part`, Temp-ZIP weg): Die
    /// Trennmeldung kommt vor dem Beenden nicht mehr.
    pub fn disconnect_all(&mut self) -> usize {
        let now = self.now_ms();
        let busy: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.xfer.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in busy {
            self.xfer_shutdown(id);
        }
        let ids: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| {
                matches!(
                    s.link.state(),
                    LinkState::Connecting | LinkState::Connected | LinkState::TimerRecovery
                )
            })
            .map(|(id, _)| *id)
            .collect();
        for &id in &ids {
            if let Some(s) = self.sessions.get_mut(&id) {
                s.disc_deadline = None;
                let port = s.port;
                let out = s.link.disconnect(now);
                self.debug(port, "Programmende – Verbindung wird getrennt");
                self.handle_outputs(id, out);
            }
        }
        ids.len()
    }

    /// Trennt alle Sitzungen eines Ports sofort und entfernt sie (der Port
    /// wird geschlossen oder neu gestartet).
    pub fn drop_port_sessions(&mut self, port: PortId) {
        let now = self.now_ms();
        let ids: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.port == port)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(s) = self.sessions.get_mut(&id) {
                let was_open = s.link.state() != LinkState::Disconnected;
                // Ausgaben (DISC) noch über den alten Port senden, aber
                // Zustandsmeldungen selbst erzeugen. Modem: sofort `ABORT`.
                let out = match &mut s.link {
                    SessionLink::Modem(m) => m.disconnect_now(),
                    l => l.disconnect(now),
                };
                for o in out {
                    if let LinkOutput::Transmit(f) = o {
                        self.transmit(port, &f);
                    }
                }
                self.flush_modem_cmds(id);
                self.flush_all(id);
                self.xfer_closed(id, "Verbindung getrennt");
                self.comp_closed(id);
                if was_open {
                    // Vor dem Entfernen: das Protokoll nennt die Rufzeichen.
                    self.emit(Event::SessionState {
                        id,
                        state: LinkState::Disconnected,
                        reason: Some(hamterm_ax25::DisconnectReason::Local),
                    });
                }
                self.sessions.remove(&id);
            }
        }
    }

    // --- Mitschnitt ---

    pub fn start_capture(&mut self, path: &std::path::Path) -> Result<CommandReply, String> {
        let w = PcapWriter::create(path)
            .map_err(|e| format!("Mitschnitt {} nicht möglich: {e}", path.display()))?;
        self.capture = Some(w);
        self.debug(NO_PORT, format!("Mitschnitt gestartet: {}", path.display()));
        Ok(CommandReply::None)
    }

    pub fn stop_capture(&mut self) -> Result<CommandReply, String> {
        if self.capture.take().is_some() {
            self.debug(NO_PORT, "Mitschnitt beendet");
        }
        Ok(CommandReply::None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_ax25::{DisconnectReason, LinkParams};

    fn cs(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn disconnected_sessions_are_reaped_after_10_min() {
        let (tx, _rx) = broadcast::channel(64);
        let mut e = Engine::new(Settings::default(), tx, None, None);
        let link = SessionLink::Ax25(Link::new(
            cs("OE2WAO"),
            cs("OE5DXL"),
            vec![],
            LinkParams::default(),
        ));
        let id = e.add_session(PortId(1), link, vec![], false, false, vec![]);
        e.handle_outputs(
            id,
            vec![
                LinkOutput::Closed(DisconnectReason::Remote),
                LinkOutput::State(LinkState::Disconnected),
            ],
        );
        assert!(e.next_deadline().is_some(), "Aufräumfrist geplant");
        tokio::time::advance(std::time::Duration::from_millis(REAP_AFTER_MS - 1)).await;
        e.tick();
        assert!(e.sessions.contains_key(&id));
        tokio::time::advance(std::time::Duration::from_millis(2)).await;
        e.tick();
        assert!(e.sessions.is_empty());
        assert_eq!(e.next_deadline(), None);
    }

    #[test]
    fn connected_logged_once_per_setup_not_after_t3_poll() {
        let (tx, _rx) = broadcast::channel(64);
        let mut e = Engine::new(Settings::default(), tx, None, None);
        let link = SessionLink::Ax25(Link::new(
            cs("OE2WAO"),
            cs("OE5DXL"),
            vec![],
            LinkParams::default(),
        ));
        let id = e.add_session(PortId(1), link, vec![], false, false, vec![]);
        let w = |e: &Engine, s| e.state_log_word(id, s);
        assert_eq!(w(&e, LinkState::Connected), Some("aufgebaut"));
        // T3-Abfrage: TimerRecovery und zurück – kein zweiter Eintrag.
        assert_eq!(w(&e, LinkState::TimerRecovery), None);
        assert_eq!(w(&e, LinkState::Connected), None);
        assert_eq!(w(&e, LinkState::Disconnected), Some("beendet"));
        // Neuer Aufbau derselben Sitzung wird wieder eingetragen.
        assert_eq!(w(&e, LinkState::Connected), Some("aufgebaut"));
    }

    #[tokio::test(start_paused = true)]
    async fn disconnected_session_without_close_event_is_reaped() {
        let (tx, _rx) = broadcast::channel(64);
        let mut e = Engine::new(Settings::default(), tx, None, None);
        // nie verbundener Link, keine Ausgaben: kein State(Disconnected)
        let link = SessionLink::Ax25(Link::new(
            cs("OE2WAO"),
            cs("OE5DXL"),
            vec![],
            LinkParams::default(),
        ));
        let id = e.add_session(PortId(1), link, vec![], false, false, vec![]);
        assert!(e.next_deadline().is_some(), "Aufräumfrist geplant");
        tokio::time::advance(std::time::Duration::from_millis(REAP_AFTER_MS + 1)).await;
        e.tick();
        assert!(!e.sessions.contains_key(&id));
    }
}
