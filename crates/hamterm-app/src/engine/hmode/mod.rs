//! hamterm-Modus in der Engine: Absprache über Steuerzeilen, Empfang
//! (Text und Blöcke getrennt), Chat in Blöcken senden. Protokoll:
//! `docs/protokolle/hamterm.md`.
//!
//! Nur die rufende Seite bietet an, sobald die Kennzeile der Zielstation
//! die Fähigkeit `H` nennt; die angerufene antwortet mit Annahme oder
//! Ablehnung. Im Modus gehen empfangene Daten durch den `BlockDecoder`:
//! Text läuft den bisherigen Weg (`rx_stream`), Blöcke werden je Kanal
//! verarbeitet. Eigene automatische Zeilen (Kennzeile, Stationsdaten)
//! bleiben Klartext, Eingaben des Nutzers gehen als Chat-Blöcke. Ab
//! Version 2 wird der Chat je Richtung mit `zchat` gepackt (CHAT/1),
//! sofern das kürzer ist. Ab Version 3 läuft vorher ein Handshake mit
//! Stationsschlüsseln, und jeder Block trägt ein Prüfzeichen (`sec`).

use serde::{Deserialize, Serialize};

use super::state::Engine;
use super::{Event, SessionId, TransferState};
use crate::hmode::frame::{
    self, Block, BlockDecoder, Piece, CH_CHAT, CH_CONTROL, CH_FILE, MAX_PAYLOAD, OVERHEAD,
};
use crate::hmode::zchat::{ChatUnz, ChatZ, Packed, DICT_VERSION};
use crate::incoming::CAP_MODE;
use crate::peer::{
    mode_accept_line, mode_offer_line, mode_reject_line, parse_control, ControlLine,
};

const CR: u8 = 0x0D;
const LF: u8 = 0x0A;

mod enc;
mod file;
mod sec;
pub use enc::{
    EncMethod, EncryptionInfo, ENC_ANSWER_MS, ENC_NO_ANSWER, ENC_NO_DISPUTED, ENC_NO_EMERGENCY,
    ENC_NO_GROUP, ENC_NO_USER, MSG_EMERGENCY_OFF, MSG_ENC_DISPUTED, MSG_PLAIN_LOCKED,
};
pub use file::{
    FILE_WINDOW_BLOCKS, MSG_MODE_NO_COMP, MSG_MODE_ONLY_HAMTERM, MSG_MODE_WAIT, MSG_NOT_IN_MODE,
    MSG_RX_OFF,
};
pub use sec::{
    HamtermNote, SecurityInfo, TrustLevel, WHY_AUTH_TIMEOUT, WHY_BYE_UNVERIFIED, WHY_DATA_MISSING,
};

#[cfg(test)]
pub(crate) mod duo;
#[cfg(test)]
mod enc_tests;
#[cfg(test)]
mod sec_tests;
#[cfg(test)]
mod tests;

/// So lange (ms) wartet die anbietende Seite mindestens auf Annahme oder
/// Ablehnung; bei langsamen Wegen `T1 × N2 + 10 s` (wie der Nachlauf).
pub const OFFER_TIMEOUT_MS: u64 = 30_000;
/// Fehler von `SetCompression` (ein) im hamterm-Modus.
pub const MSG_MODE_COMP: &str = "Im hamterm-Modus ist //COMP nicht nötig";

/// Zähler gehen höchstens in diesem Abstand (ms) als `Hamterm`-Ereignis hinaus.
const STATS_INTERVAL_MS: u64 = 1_000;

/// Art auf `CH_CONTROL`: Modus beenden (leere Nutzdaten).
const KIND_BYE: u8 = 0;
/// Art auf `CH_CHAT`: Text (UTF-8, Zeilenende CR).
const KIND_TEXT: u8 = 0;
/// Art auf `CH_CHAT` ab Version 2: gepackter Text (`zchat`, Flag-Byte + hzc1).
const KIND_TEXT_Z: u8 = 1;
/// Ab dieser Version wird der Chat gepackt.
const VERSION_CHAT_Z: u8 = 2;
/// Grund des Modusendes, wenn ein gepackter Block nicht entpackt werden kann.
const WHY_ZERR: &str = "Kompressionsfehler";

/// Nach dem Ende des Modus zerlegt die Sitzung den Empfang noch eine
/// Weile weiter (Nachlauf): Nach einem Neuaufbau wiederholt der Link der
/// Gegenstelle unbestätigte Blöcke, und was sie vor unserem BYE abschickte,
/// kommt noch an. Chat-Blöcke erscheinen als Text, Datei- und
/// Steuerblöcke werden verworfen, Text läuft unverändert durch. Dauer
/// mindestens `TAIL_MS`, bei langsamen Wegen `T1 × N2 + TAIL_EXTRA_MS`.
pub const TAIL_MS: u64 = 30_000;
/// Zuschlag auf `T1 × N2` für die Nachlaufdauer (ms).
const TAIL_EXTRA_MS: u64 = 10_000;

/// Wartezeit (ms) über den Link: mindestens `min`, sonst so lange, wie
/// der Link für alle Wiederholungen braucht (`T1 × N2 + 10 s`).
fn link_wait_ms(min: u64, p: &hamterm_ax25::LinkParams) -> u64 {
    min.max(
        p.t1_init_ms
            .saturating_mul(u64::from(p.n2))
            .saturating_add(TAIL_EXTRA_MS),
    )
}

/// Nachlaufdauer (ms) für die Link-Parameter `p`.
fn tail_ms(p: &hamterm_ax25::LinkParams) -> u64 {
    link_wait_ms(TAIL_MS, p)
}

/// Frist (ms) für die Antwort auf das eigene Angebot.
pub(super) fn offer_ms(p: &hamterm_ax25::LinkParams) -> u64 {
    link_wait_ms(OFFER_TIMEOUT_MS, p)
}

/// Frist (ms) für die Antwort der Gegenstelle auf Angebot bzw. Handshake:
/// wie `offer_ms`, auf langsamen Wegen nach dem gemessenen T1 (vor der
/// ersten Messung je Digipeater länger). So lange kann die Gegenstelle mit
/// Wiederholungen brauchen, ohne dass die Verbindung abbricht.
pub(super) fn answer_ms(link: &crate::engine::session_link::SessionLink) -> u64 {
    let p = link.params();
    offer_ms(p).max(
        link.stats()
            .t1_ms
            .saturating_mul(u64::from(p.n2))
            .saturating_add(TAIL_EXTRA_MS),
    )
}

/// Abstand (ms), in dem eine fällige Frist erneut geprüft wird, solange
/// Eigenes noch unbestätigt ist.
const PENDING_RECHECK_MS: u64 = 1_000;

/// Nachlauf nach dem Modusende (siehe `TAIL_MS`).
pub(super) struct Tail {
    dec: BlockDecoder,
    until: u64,
    /// Chat endete mit CR (wie `Active::cr`).
    cr: bool,
    /// Entpacker des beendeten Modus (Version ≥ 2): gepackter Chat, der das
    /// BYE gekreuzt hat, bleibt lesbar. Nach einem Fehler bzw. Neuaufbau
    /// gesperrt (nur Blöcke mit `FLAG_RESET`).
    unz: Option<Box<ChatUnz>>,
    /// Modus mit Version ≥ 3: Blöcke werden mit `sec` (der Sitzung des
    /// beendeten Modus) geprüft; ohne abgeschlossenen Handshake ist nichts
    /// prüfbar und jeder Block wird verworfen.
    v3: bool,
    sec: Option<Box<crate::hmode::sec::Session>>,
    /// Verschlüsselungszustand des beendeten Modus: SEC-Blöcke, die das
    /// Ende gekreuzt haben, werden damit geöffnet (nie als Text gezeigt).
    enc: Option<Box<enc::Enc>>,
}

/// Empfangener Block nach Prüfung bzw. Öffnen (ab Version 3).
pub(super) struct Rx {
    /// Block mit D (ohne Prüfzeichen) bzw. der innere Block eines SEC-Blocks.
    block: Block,
    /// Prüfzeichen bzw. AEAD-Kennzeichen gültig.
    verified: bool,
    /// Tatsächlich verwendeter Schlüssel (nur bei geöffnetem SEC-Block).
    encryption: Option<EncryptionInfo>,
    /// Klartext, während die Verschlüsselung gilt: Warnung.
    unencrypted: bool,
}

impl Rx {
    fn plain(block: Block, verified: bool) -> Rx {
        Rx {
            block,
            verified,
            encryption: None,
            unencrypted: false,
        }
    }
}

impl Tail {
    pub(super) fn deadline(&self) -> Option<u64> {
        [self.dec.next_deadline(), Some(self.until)]
            .into_iter()
            .flatten()
            .min()
    }
}

/// Zustand des hamterm-Modus einer Sitzung.
pub(super) enum HState {
    Off,
    /// Angebot mit `version` gesendet, Antwort bis `deadline` (ms); ab
    /// Version 3 mit dem eigenen Stationsschlüssel für den Handshake.
    Offered {
        deadline: u64,
        version: u8,
        key: Option<Box<sec::OwnKey>>,
    },
    Active(Box<Active>),
}

/// Laufender Modus.
pub(super) struct Active {
    /// Vereinbarte Version.
    version: u8,
    dec: BlockDecoder,
    stats: HamtermStats,
    /// Zuletzt gemeldete Zähler und Zeitpunkt (ms) dieser Meldung.
    reported: HamtermStats,
    reported_at: u64,
    /// Chat-Empfang endete mit CR (ein folgendes LF gehört dazu).
    cr: bool,
    /// Chat-Kompression je Richtung (nur ab `VERSION_CHAT_Z`), beim
    /// Modusbeginn frisch, also mit dem Wörterbuch vorgeladen.
    z: Option<Box<ChatZ>>,
    unz: Option<Box<ChatUnz>>,
    /// Datei-Kanal: Sende- und Empfangsplatz.
    tx: Option<Box<file::FileTx>>,
    rx: Option<Box<file::FileRx>>,
    /// Eigene Dateiangebote, die vor ihrer Antwort endeten (Abbruch,
    /// Frist). Jedes Angebot bekommt genau eine Antwort, in Reihenfolge:
    /// so viele Annahmen/Ablehnungen gehören noch zu ihnen.
    tx_unanswered: u32,
    /// Ab Version 3: Handshake und Prüfzeichen.
    sec: Option<Box<sec::Sec>>,
}

impl HState {
    /// Frist für die Antwort auf Angebot bzw. Handshake, falls eine läuft.
    fn answer_deadline(&mut self) -> Option<&mut u64> {
        match self {
            HState::Offered { deadline, .. } => Some(deadline),
            HState::Active(a) => a
                .sec
                .as_mut()
                .filter(|s| !s.ready())
                .and_then(|s| s.deadline.as_mut()),
            HState::Off => None,
        }
    }

    /// Nächste Frist des Modus (Angebot, Zähler, Datei-Kanäle). Ein
    /// gehaltener Blockanfang hat im Modus keine Frist (siehe `hm_tick`).
    pub(super) fn deadline(&self) -> Option<u64> {
        match self {
            HState::Off => None,
            HState::Offered { deadline, .. } => Some(*deadline),
            HState::Active(a) => {
                let dirty = a.stats != a.reported || a.sec.as_ref().is_some_and(|s| s.dirty);
                let stats = dirty.then_some(a.reported_at + STATS_INTERVAL_MS);
                [
                    stats,
                    a.tx.as_ref().map(|t| t.deadline()),
                    a.rx.as_ref().map(|r| r.deadline()),
                    a.sec.as_ref().and_then(|s| s.deadline),
                    a.sec.as_ref().and_then(|s| s.enc.deadline()),
                ]
                .into_iter()
                .flatten()
                .min()
            }
        }
    }
}

/// Stand des hamterm-Modus für die Oberfläche.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HamtermInfo {
    pub state: HamtermState,
    /// Vereinbarte Protokollversion (0 = aus).
    pub protocol: u8,
    /// Version der Gegenstelle aus ihrer Kennzeile.
    pub peer_version: Option<String>,
    /// Fähigkeiten der Gegenstelle aus ihrer Kennzeile.
    pub peer_caps: String,
    /// Grund des Endes bzw. der Ablehnung.
    pub reason: Option<String>,
    pub stats: HamtermStats,
    /// Version des Wörterbuchs der Chat-Kompression (ab Modus-Version 2).
    pub dict: Option<u8>,
    /// Ab Version 3 nach abgeschlossenem Handshake: Gegenstelle, Vertrauen,
    /// Prüfcode, Prüfzeichen-Fehler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<Box<SecurityInfo>>,
    /// Version 3, Handshake läuft („Authentisierung läuft“, keine Echtheitsanzeige).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub authenticating: bool,
    /// Bekannte Gegenstelle ohne Modus mit Version 3 in dieser Verbindung
    /// bzw. bei diesem Ziel: „Gegenstelle ohne Signatur“ (9.9).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_signature: bool,
    /// Verschlüsselung endete ohne eigenes Zutun (Gegenstelle, Modusende):
    /// Eingabe gesperrt, bis der Nutzer „Klartext senden“ bestätigt (9.6).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub plaintext_locked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HamtermState {
    Off,
    Offered,
    Active,
}

/// Zähler im Modus: `payload_*` = Nutzdaten, `wire_*` = Bytes inkl.
/// Verwaltungsdaten der Blöcke.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HamtermStats {
    pub blocks_tx: u64,
    pub blocks_rx: u64,
    pub payload_tx: u64,
    pub payload_rx: u64,
    pub wire_tx: u64,
    pub wire_rx: u64,
    /// Chat: Klartext-Byte (`raw`) bzw. Nutzdaten-Byte der Chat-Blöcke (`sent`).
    pub chat_raw_tx: u64,
    pub chat_sent_tx: u64,
    pub chat_raw_rx: u64,
    pub chat_sent_rx: u64,
}

/// Teilt UTF-8-Bytes in Stücke zu höchstens `max` Byte, nur an Zeichengrenzen.
fn split_chars(text: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut end = 0;
    for (i, c) in text.char_indices() {
        let next = i + c.len_utf8();
        if next - start > max {
            out.push(&text[start..end]);
            start = end;
        }
        end = next;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

impl Engine {
    /// Darf die Sitzung den Modus jetzt eingehen? (Einstellung an, Ziel
    /// meldet `H`, Modus aus, kein //COMP, keine Übertragung.)
    fn hm_possible(&self, id: SessionId) -> Result<(), &'static str> {
        let Some(s) = self.sessions.get(&id) else {
            return Err("keine Sitzung");
        };
        if !self.settings.advanced.hamterm_mode {
            Err("eigene Einstellung aus")
        } else if !s.peer_caps.contains(CAP_MODE) {
            Err("Gegenstelle meldet den Modus nicht")
        } else if !matches!(s.hmode, HState::Off) {
            Err("Absprache läuft schon")
        } else if s.comp {
            Err("//COMP aktiv")
        } else if s.xfer.is_some() {
            Err("Dateiübertragung läuft")
        } else {
            Ok(())
        }
    }

    /// Das Stationsverzeichnis führt `call` als Mailbox (ohne Verzeichnis
    /// bzw. bei einem Fehler: nein).
    fn hm_target_is_mailbox(&self, call: &str) -> bool {
        self.directory
            .as_deref()
            .and_then(|d| d.find(call).ok().flatten())
            .is_some_and(|k| k.kind == crate::store::StationKind::Mailbox)
    }

    /// Meldet den aktuellen Stand (`Event::Hamterm`).
    fn hm_emit(&mut self, id: SessionId, reason: Option<String>, last: HamtermStats) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let mut security = None;
        let mut authenticating = false;
        let (state, protocol, stats) = match &mut s.hmode {
            HState::Off => (HamtermState::Off, 0, last),
            HState::Offered { .. } => (HamtermState::Offered, 0, last),
            HState::Active(a) => {
                a.reported = a.stats;
                a.reported_at = now;
                if let Some(sec) = a.sec.as_mut() {
                    sec.dirty = false;
                    authenticating = !sec.ready();
                    security = sec.info.clone();
                    if let Some(i) = security.as_mut() {
                        sec.enc.fill(i);
                    }
                }
                (HamtermState::Active, a.version, a.stats)
            }
        };
        let dict = (protocol >= VERSION_CHAT_Z).then_some(DICT_VERSION);
        let info = HamtermInfo {
            state,
            protocol,
            peer_version: s.peer.as_ref().map(|(_, v)| v.clone()),
            peer_caps: s.peer_caps.clone(),
            reason,
            stats,
            dict,
            security,
            authenticating,
            no_signature: s.hm_no_sig,
            plaintext_locked: s.hm_plain_lock,
        };
        self.emit(Event::Hamterm { id, info });
    }

    /// Schaltet auf `Active` mit `version` (ab Version 3 mit `sec`) und meldet es.
    fn hm_activate(&mut self, id: SessionId, version: u8, sec: Option<Box<sec::Sec>>) {
        self.hm_tail_end(id);
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let zip = version >= VERSION_CHAT_Z;
        s.hmode = HState::Active(Box::new(Active {
            version,
            dec: BlockDecoder::new(),
            stats: HamtermStats::default(),
            reported: HamtermStats::default(),
            reported_at: now,
            cr: false,
            z: zip.then(|| Box::new(ChatZ::new())),
            unz: zip.then(|| Box::new(ChatUnz::new())),
            tx: None,
            rx: None,
            tx_unanswered: 0,
            sec,
        }));
        let target = self.target(id).unwrap_or_default();
        self.hm_log(
            id,
            &format!("hamterm-Modus mit {target} aktiv (Version {version})"),
        );
        self.hm_emit(id, None, HamtermStats::default());
        if version < sec::VERSION_SEC {
            self.hm_downgrade(id, &format!("Modus mit Version {version}"));
        }
    }

    /// Kennzeile der Zielstation mit Fähigkeiten `caps` erkannt: als
    /// rufende Seite den Modus anbieten, wenn möglich.
    pub(super) fn hm_on_sid(&mut self, id: SessionId, caps: &str) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.peer_caps = caps.to_string();
        let (incoming, port) = (s.incoming, s.port);
        if caps.contains(CAP_MODE) {
            self.hm_mark_h_seen(id);
        }
        if incoming || self.hm_possible(id).is_err() {
            return;
        }
        let target = self.target(id).unwrap_or_default();
        if self.hm_target_is_mailbox(&target) {
            // Boxen schicken Text zurück; eine Box-Software mit `H` bleibt Box.
            self.debug(
                port,
                format!("hamterm-Modus: {target} ist als Mailbox eingetragen – kein Angebot"),
            );
            return;
        }
        let (max, key) = self.hm_max_version(id);
        if !self.send_auto(id, &mode_offer_line(max), "hamterm-Angebot") {
            return;
        }
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let deadline = now + answer_ms(&s.link);
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        s.hmode = HState::Offered {
            deadline,
            version: max,
            key: key.map(Box::new),
        };
        let target = self.target(id).unwrap_or_default();
        self.debug(
            port,
            format!("hamterm-Modus an {target} angeboten (Version {max})"),
        );
        self.hm_emit(id, None, HamtermStats::default());
    }

    /// Angebot der Gegenstelle: annehmen (`min(eigene, angebotene)`) oder ablehnen.
    pub(super) fn hm_on_offer(&mut self, id: SessionId, version: u8) {
        let Some(port) = self.sessions.get(&id).map(|s| s.port) else {
            return;
        };
        let target = self.target(id).unwrap_or_default();
        if self.sessions.get(&id).is_some_and(|s| s.peer.is_none()) {
            // Nie ungefragt Zeilen an Boxen, die Text zurückschicken.
            self.debug(
                port,
                format!("hamterm-Modus: Angebot von {target} ohne Kennzeile – ignoriert"),
            );
            return;
        }
        if let Err(why) = self.hm_possible(id) {
            self.debug(
                port,
                format!("hamterm-Modus: Angebot von {target} abgelehnt ({why})"),
            );
            self.send_auto(id, &mode_reject_line(), "hamterm-Ablehnung");
            return;
        }
        let (own, key) = self.hm_max_version(id);
        let v = version.min(own);
        self.debug(
            port,
            format!("hamterm-Modus: Angebot von {target} (Version {version}) angenommen"),
        );
        if let (true, Some(key)) = (v >= sec::VERSION_SEC, key) {
            // Version 3: HELLO_B im selben Paket wie die Annahmezeile (9.3).
            match self.hm_sec_accept(id, &mode_accept_line(v), &key, version, v) {
                Ok(sec) => return self.hm_activate(id, v, Some(sec)),
                // Dann ohne Signatur (höchstens Version 2) wie bei gesperrtem Tresor.
                Err(e) => self.debug(port, format!("hamterm-Modus: Version 3 nicht möglich: {e}")),
            }
        }
        let v = v.min(sec::VERSION_SEC - 1);
        // Umschalten erst nach dem Senden der Annahme (Klartext).
        if self.send_auto(id, &mode_accept_line(v), "hamterm-Annahme") {
            self.hm_activate(id, v, None);
        }
    }

    /// Annahme der Gegenstelle auf das eigene Angebot. Passt sie nicht
    /// (kein Angebot offen, Version ungültig, inzwischen //COMP oder eine
    /// Übertragung), bleibt bzw. geht der Modus aus, und ein BYE holt die
    /// Gegenstelle, die schon umgeschaltet hat, zurück ins Terminal.
    pub(super) fn hm_on_accept(&mut self, id: SessionId, version: u8) {
        let target = self.target(id).unwrap_or_default();
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        let port = s.port;
        let why = match &s.hmode {
            HState::Offered { version: max, .. } if version == 0 || version > *max => {
                format!("Gegenstelle nannte ungültige Version {version}")
            }
            HState::Offered { .. } if s.comp => "//COMP inzwischen aktiv".to_string(),
            HState::Offered { .. } if s.xfer.is_some() => {
                "Dateiübertragung läuft inzwischen".to_string()
            }
            HState::Offered { version: off, .. } => {
                let off = *off;
                let key = match self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
                    Some(HState::Offered { key, .. }) => key.take(),
                    _ => None,
                };
                if version < sec::VERSION_SEC {
                    return self.hm_activate(id, version, None);
                }
                // Version 3: HELLO_B folgt (im selben Paket) hinter der Annahme.
                match key.and_then(|k| self.hm_sec_initiator(id, k, off, version)) {
                    Some(sec) => return self.hm_activate(id, version, Some(sec)),
                    None => "Stationsschlüssel nicht verfügbar".to_string(),
                }
            }
            HState::Active(_) => {
                return self.hm_end(id, "Annahme ohne offenes Angebot", true);
            }
            HState::Off if s.peer.is_none() => {
                // Kein hamterm (z. B. Box zeigt eine Mail mit dieser Zeile): nichts senden.
                return self.debug(
                    port,
                    format!("hamterm-Modus: Annahmezeile von {target} ohne Kennzeile – ignoriert"),
                );
            }
            HState::Off => {
                self.debug(
                    port,
                    format!("hamterm-Modus: Annahme von {target} ohne Angebot – BYE gesendet"),
                );
                // Die Gegenstelle ist im Modus: ihre Blöcke unterwegs nicht als Text.
                self.hm_tail_start(id, false);
                return self.hm_send_bye(id);
            }
        };
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hmode = HState::Off;
        }
        self.debug(
            port,
            format!("hamterm-Modus: {why} – bleibt aus, BYE gesendet"),
        );
        self.hm_tail_start(id, false);
        self.hm_send_bye(id);
        self.hm_emit(id, Some(why), HamtermStats::default());
    }

    /// Sendet ein BYE ohne Prüfzeichen; seine Zustellung wird nicht gemeldet.
    fn hm_send_bye(&mut self, id: SessionId) {
        self.hm_send_bye_payload(id, Vec::new());
    }

    /// BYE mit Nutzdaten (ab Version 3 nach dem Handshake: das Prüfzeichen).
    fn hm_send_bye_payload(&mut self, id: SessionId, payload: Vec<u8>) {
        let Some(port) = self.sessions.get(&id).map(|s| s.port) else {
            return;
        };
        let bye = Block {
            channel: CH_CONTROL,
            kind: KIND_BYE,
            payload,
        };
        match frame::encode(&bye).and_then(|w| self.link_send(id, &w)) {
            Ok(sid) => {
                if let Some(s) = self.sessions.get_mut(&id) {
                    s.hidden_sends.insert(sid);
                }
            }
            Err(e) => self.debug(port, format!("hamterm-Modus: Ende nicht gesendet: {e}")),
        }
    }

    /// Bei offenem Angebot: Index nach dem Zeilenende der ersten
    /// Annahmezeile in `data`, wenn danach noch Bytes folgen (sie gehören
    /// schon zum Modus, z. B. wenn ein Knoten Pakete zusammengelegt hat).
    pub(super) fn hm_accept_split(&self, id: SessionId, data: &[u8]) -> Option<usize> {
        let offered = self
            .sessions
            .get(&id)
            .is_some_and(|s| matches!(s.hmode, HState::Offered { .. }));
        if !offered {
            return None;
        }
        let mut start = 0;
        while start < data.len() {
            let end = start + data[start..].iter().position(|&b| b == CR || b == LF)?;
            let mut next = end + 1;
            if data[end] == CR && data.get(next) == Some(&LF) {
                next += 1;
            }
            let line = String::from_utf8_lossy(&data[start..end]);
            if matches!(parse_control(&line), Some(ControlLine::ModeAccept { .. })) {
                return (next < data.len()).then_some(next);
            }
            start = next;
        }
        None
    }

    /// Ablehnung der Gegenstelle auf das eigene Angebot.
    pub(super) fn hm_on_reject(&mut self, id: SessionId) {
        let target = self.target(id).unwrap_or_default();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        if !matches!(s.hmode, HState::Offered { .. }) {
            self.debug(
                port,
                format!("hamterm-Modus: Ablehnung von {target} ohne Angebot – ignoriert"),
            );
            return;
        }
        s.hmode = HState::Off;
        self.debug(port, format!("hamterm-Modus: {target} hat abgelehnt"));
        self.hm_emit(
            id,
            Some("Gegenstelle hat den hamterm-Modus abgelehnt".into()),
            HamtermStats::default(),
        );
        self.hm_downgrade(id, "Angebot abgelehnt");
    }

    /// Empfangene Daten im Modus: in Text und Blöcke zerlegen.
    pub(super) fn hm_rx(&mut self, id: SessionId, data: &[u8]) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let HState::Active(a) = &mut s.hmode else {
            return self.rx_stream(id, data);
        };
        let pieces = a.dec.push(data, now);
        self.hm_pieces(id, pieces);
    }

    /// Verarbeitet zerlegte Empfangsdaten in Reihenfolge.
    fn hm_pieces(&mut self, id: SessionId, pieces: Vec<Piece>) {
        for p in pieces {
            match p {
                Piece::Text(t) => self.rx_stream(id, &t),
                Piece::Block(b) => self.hm_block(id, b),
            }
        }
    }

    fn hm_block(&mut self, id: SessionId, b: Block) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        let HState::Active(a) = &mut s.hmode else {
            // Modus endete mitten im Frame (z. B. BYE davor).
            self.debug(
                port,
                format!(
                    "hamterm-Block Kanal {} Art {} nach Modusende verworfen",
                    b.channel, b.kind
                ),
            );
            return;
        };
        a.stats.blocks_rx += 1;
        a.stats.payload_rx += b.payload.len() as u64;
        a.stats.wire_rx += (b.payload.len() + OVERHEAD) as u64;
        let has_sec = a.sec.is_some();
        // Ab Version 3: erst Handshake bzw. Prüfzeichen (bzw. Öffnen), dann auswerten (9.5).
        let Rx {
            block: b,
            verified,
            encryption,
            unencrypted,
        } = if has_sec {
            match self.hm_sec_filter(id, b) {
                Some(x) => x,
                None => return,
            }
        } else {
            Rx::plain(b, true)
        };
        let label = (encryption, unencrypted);
        let Some(HState::Active(a)) = self.sessions.get_mut(&id).map(|s| &mut s.hmode) else {
            return;
        };
        match (b.channel, b.kind) {
            (CH_CHAT, KIND_TEXT) => {
                if verified {
                    a.stats.chat_raw_rx += b.payload.len() as u64;
                    a.stats.chat_sent_rx += b.payload.len() as u64;
                }
                let raw = String::from_utf8_lossy(&b.payload);
                let text = crate::text::clean(&raw, &mut a.cr);
                self.hm_emit_chat(id, text, !verified, label);
            }
            (CH_CHAT, KIND_TEXT_Z) if a.unz.is_some() && !verified => {
                // Nicht bestätigt: probeweise, ohne den Verlauf zu ändern (9.5).
                let probe = a.unz.as_ref().map(|u| u.probe(&b.payload));
                match probe {
                    Some(Ok(plain)) => {
                        let raw = String::from_utf8_lossy(&plain);
                        let text = crate::text::clean(&raw, &mut a.cr);
                        self.hm_emit_chat(id, text, true, label);
                    }
                    _ => self.hm_note(id, HamtermNote::UnreadableBlock),
                }
            }
            (CH_CHAT, KIND_TEXT_Z) if a.unz.is_some() => {
                let unz = a.unz.as_mut().expect("geprüft");
                match unz.unpack(&b.payload) {
                    Ok(plain) => {
                        a.stats.chat_raw_rx += plain.len() as u64;
                        a.stats.chat_sent_rx += b.payload.len() as u64;
                        let raw = String::from_utf8_lossy(&plain);
                        let text = crate::text::clean(&raw, &mut a.cr);
                        self.hm_emit_chat(id, text, false, label);
                    }
                    Err(e) => {
                        // Verläufe passen nicht mehr: kein Neuabgleich, Modus aus.
                        self.debug(port, format!("hamterm-Modus: {WHY_ZERR}: {e}"));
                        self.hm_end(id, WHY_ZERR, true);
                    }
                }
            }
            (CH_CONTROL, KIND_BYE) if !verified => {
                // Sicherer Ausfall: ein BYE beendet auch ohne gültiges Prüfzeichen.
                self.hm_note(id, HamtermNote::EndedUnverified);
                self.hm_end(id, WHY_BYE_UNVERIFIED, false);
            }
            (CH_CONTROL, KIND_BYE) => {
                self.hm_end(id, "Gegenstelle hat den hamterm-Modus beendet", false);
            }
            (CH_FILE, _) => self.hm_file_block(id, b),
            (ch, kind) => self.debug(
                port,
                format!(
                    "hamterm-Block Kanal {ch} Art {kind} ({} B) unbekannt – verworfen",
                    b.payload.len()
                ),
            ),
        }
    }

    /// Empfangener Chat-Text an die Oberfläche (`unverified`: markieren;
    /// `label`: verwendeter Schlüssel bzw. Warnung „unverschlüsselt empfangen“).
    fn hm_emit_chat(
        &mut self,
        id: SessionId,
        text: String,
        unverified: bool,
        label: (Option<EncryptionInfo>, bool),
    ) {
        if !text.is_empty() {
            self.emit(Event::SessionData {
                id,
                text: text.clone(),
                unverified,
                encryption: label.0,
                unencrypted: label.1,
            });
            // Fernsteuerbefehle auch im Chat des hamterm-Modus.
            self.remote_feed(id, &text);
        }
    }

    /// Sendet einen Block (eigene Link-Sendung) und zählt ihn. Ab Version 3
    /// nach dem Handshake mit Prüfzeichen; vorher nur Steuerblöcke.
    fn hm_send_block(&mut self, id: SessionId, b: &Block) -> Result<u64, String> {
        let sealed = self.hm_sec_seal(id, b)?;
        let b = sealed.as_ref().unwrap_or(b);
        let wire = frame::encode(b)?;
        let sid = self.link_send(id, &wire)?;
        if let Some(HState::Active(a)) = self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
            a.stats.blocks_tx += 1;
            a.stats.payload_tx += b.payload.len() as u64;
            a.stats.wire_tx += wire.len() as u64;
        }
        Ok(sid)
    }

    /// Eingabe des Nutzers im Modus: als UTF-8 (Zeilenende CR) in
    /// Chat-Blöcke geteilt, nur an Zeichengrenzen. Ab Version 2 wird jedes
    /// Stück einzeln gepackt (CHAT/1), wenn das kürzer ist, sonst roh
    /// (CHAT/0). Liefert die Sende-Id des letzten Blocks; die Zustellung der
    /// übrigen wird verschluckt.
    pub(super) fn hm_send_chat(&mut self, id: SessionId, text: &str) -> Result<u64, String> {
        let paclen = self
            .sessions
            .get(&id)
            .map(|s| s.link.paclen())
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        // Version 3 vor dem Abschluss des Handshakes: Eingabe wartet (9.3).
        if let Some(alias) = self.hm_sec_queue(id, text) {
            return Ok(alias);
        }
        // Ein Block passt in einen I-Frame (ab Version 3 samt Prüfzeichen);
        // mindestens ein 4-Byte-Zeichen.
        let max = MAX_PAYLOAD
            .min(paclen.saturating_sub(OVERHEAD))
            .saturating_sub(self.hm_tag_room(id))
            .max(4);
        let text = text.replace("\r\n", "\n").replace('\n', "\r");
        let mut last = None;
        for part in split_chars(&text, max) {
            let b = self.hm_chat_block(id, part.as_bytes());
            let sid = match self.hm_send_block(id, &b) {
                Ok(sid) => sid,
                Err(e) => {
                    // Die Id des schon Gesendeten bekommt der Aufrufer nie.
                    if let (Some(prev), Some(s)) = (last, self.sessions.get_mut(&id)) {
                        s.hidden_sends.insert(prev);
                    }
                    return Err(e);
                }
            };
            if let Some(HState::Active(a)) = self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
                a.stats.chat_raw_tx += part.len() as u64;
                a.stats.chat_sent_tx += b.payload.len() as u64;
            }
            self.replace_last(id, &mut last, sid);
        }
        last.ok_or_else(|| "Nichts zu senden".into())
    }

    /// Chat-Block für ein Stück Klartext: gepackt (CHAT/1), wenn der Modus
    /// packt und es kürzer wird, sonst roh (CHAT/0).
    fn hm_chat_block(&mut self, id: SessionId, part: &[u8]) -> Block {
        let now = self.now_ms();
        let z = match self.sessions.get_mut(&id).map(|s| &mut s.hmode) {
            Some(HState::Active(a)) => a.z.as_mut(),
            _ => None,
        };
        let packed = z.map(|z| {
            z.set_time(now);
            z.pack(part)
        });
        match packed {
            Some(Packed::Z(payload)) => Block {
                channel: CH_CHAT,
                kind: KIND_TEXT_Z,
                payload,
            },
            _ => Block {
                channel: CH_CHAT,
                kind: KIND_TEXT,
                payload: part.to_vec(),
            },
        }
    }

    /// Eine eigene Aussendung ist bestätigt: Die Frist für die Antwort
    /// zählt ab jetzt, nicht ab dem Einreihen.
    pub(super) fn hm_delivered(&mut self, id: SessionId) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.link.has_pending_data() {
            return;
        }
        let until = now + answer_ms(&s.link);
        if let Some(d) = s.hmode.answer_deadline() {
            *d = until;
        }
    }

    /// Meldung zum Modus: im Monitor wie `debug`, im Protokoll auf Stufe
    /// Info mit der Verbindung. Nennt keine Inhalte und keine Schlüssel.
    pub(super) fn hm_log(&self, id: SessionId, text: &str) {
        if let Some(s) = self.sessions.get(&id) {
            self.link_note(s.port, &s.link, text);
        }
    }

    /// Modus beenden: gehaltene Bytes als Text ausgeben, bei `send_bye`
    /// BYE senden, `Hamterm` (aus) mit `why` melden. Ohne Modus wirkungslos.
    pub(super) fn hm_end(&mut self, id: SessionId, why: &str, send_bye: bool) {
        self.hm_end_files(id, why, send_bye, TransferState::Failed, false);
    }

    /// Wie `hm_end`, wenn der Empfang nicht mehr lückenlos ist (Neuaufbau
    /// des Links, Zielwechsel): Der Nachlauf entpackt gepackten Chat nur
    /// noch ab einem Block mit `FLAG_RESET`, sonst entstünde falscher Text.
    pub(super) fn hm_end_unsynced(&mut self, id: SessionId, why: &str, send_bye: bool) {
        self.hm_end_files(id, why, send_bye, TransferState::Failed, true);
    }

    /// Einstellung `hamterm_mode` wurde ausgeschaltet: alle Modi enden mit
    /// BYE, laufende Übertragungen gelten als vom Nutzer abgebrochen.
    pub(super) fn hm_mode_switched_off(&mut self) {
        let ids: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, s)| !matches!(s.hmode, HState::Off))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.hm_end_files(
                id,
                "hamterm-Modus ausgeschaltet",
                true,
                TransferState::Aborted,
                false,
            );
        }
    }

    /// Einstellung `emergency.enabled` wurde ausgeschaltet: laufende
    /// Verschlüsselungen enden mit `ENC_OFF`, offene Anfragen werden
    /// abgelehnt (ENC_NO 1) bzw. aufgegeben (9.6).
    pub(super) fn hm_emergency_switched_off(&mut self) {
        self.hm_enc_emergency_off();
    }

    /// `hm_end` mit Endzustand `files` für laufende Datei-Kanäle
    /// (`Failed`: Empfangsdatei bleibt, `Aborted`: Teildatei weg). `lost`:
    /// Empfang nicht lückenlos, der Entpacker geht gesperrt in den Nachlauf.
    fn hm_end_files(
        &mut self,
        id: SessionId,
        why: &str,
        send_bye: bool,
        files: TransferState,
        lost: bool,
    ) {
        self.hm_file_stop_as(id, why, files);
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        let mut cr = false;
        let mut unz = None;
        let mut sec = None;
        let (held, stats, was_active) = match std::mem::replace(&mut s.hmode, HState::Off) {
            HState::Off => return,
            HState::Offered { .. } => (Vec::new(), HamtermStats::default(), false),
            HState::Active(mut a) => {
                sec = a.sec.take();
                // Gehaltenes ist ab jetzt Text, auch ein darin erkannter Block.
                let bytes: Vec<u8> = a
                    .dec
                    .flush()
                    .into_iter()
                    .flat_map(|p| match p {
                        Piece::Text(t) => t,
                        Piece::Block(b) => frame::encode(&b).unwrap_or_default(),
                    })
                    .collect();
                cr = a.cr;
                // Nach einem Kompressionsfehler ist er schon gesperrt.
                unz = a.unz.take().map(|mut u| {
                    if lost {
                        u.lock();
                    }
                    u
                });
                (bytes, a.stats, true)
            }
        };
        let v3 = sec.is_some();
        let (mut session, queued, enc_state) = match sec.map(|s| s.finish()) {
            Some((s, q, e)) => (s, q, Some(e)),
            None => (None, Vec::new(), None),
        };
        let enc_was_on = enc_state.as_ref().is_some_and(|e| e.on());
        if was_active {
            self.hm_tail_start(id, cr);
            if let Some(t) = self.sessions.get_mut(&id).and_then(|s| s.hm_tail.as_mut()) {
                t.unz = unz;
                t.v3 |= v3;
                t.enc = enc_state.map(Box::new);
            }
        }
        // Lief die Verschlüsselung, bleibt die Eingabe gesperrt (9.6 Punkt 5).
        self.hm_enc_mode_ended(id, enc_was_on);
        self.hm_log(id, &format!("hamterm-Modus beendet: {why}"));
        if send_bye && was_active {
            // Nach dem Handshake mit Prüfzeichen, vorher ohne (9.3).
            let payload = session
                .as_mut()
                .and_then(|s| s.tag_out(sec::H_BYE, &[]).ok())
                .map(|t| t.to_vec())
                .unwrap_or_default();
            self.hm_send_bye_payload(id, payload);
        }
        if let Some(t) = self.sessions.get_mut(&id).and_then(|s| s.hm_tail.as_mut()) {
            // Die Sitzung prüft den Nachlauf und wird mit ihm gelöscht (9.4).
            if session.is_some() {
                t.sec = session;
            }
        }
        self.hm_emit(id, Some(why.to_string()), stats);
        if !held.is_empty() {
            self.rx_stream(id, &held);
        }
        // Eingaben, die auf den Handshake warteten: als Terminaltext (die
        // Gegenstelle ist nach dem BYE wieder im Terminalbetrieb).
        for (text, alias) in queued {
            match self.send_id(id, &text) {
                Ok(real) => {
                    if let Some(s) = self.sessions.get_mut(&id) {
                        s.send_alias.insert(real, alias);
                    }
                }
                Err(e) => self.debug(port, format!("Eingabe nicht gesendet: {e}")),
            }
        }
    }

    /// Nachlauf beginnen (bzw. einen laufenden verlängern); `cr` wie `Active::cr`.
    fn hm_tail_start(&mut self, id: SessionId, cr: bool) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let until = now + tail_ms(s.link.params());
        match s.hm_tail.as_mut() {
            Some(t) => t.until = t.until.max(until),
            None => {
                s.hm_tail = Some(Tail {
                    dec: BlockDecoder::new(),
                    until,
                    cr,
                    unz: None,
                    v3: false,
                    sec: None,
                    enc: None,
                })
            }
        }
    }

    /// Nachlauf: Empfangsdaten ohne Modus; Chat-Blöcke als Text, übrige
    /// Blöcke werden verworfen, Text läuft weiter. `false` = kein Nachlauf (Daten unverändert weitergeben).
    pub(super) fn hm_tail_rx(&mut self, id: SessionId, data: &[u8]) -> bool {
        let now = self.now_ms();
        let Some(t) = self.sessions.get_mut(&id).and_then(|s| s.hm_tail.as_mut()) else {
            return false;
        };
        let pieces = t.dec.push(data, now);
        self.hm_tail_pieces(id, pieces, None);
        true
    }

    /// Nachlauf: SEC-Block mit dem Zustand des beendeten Modus öffnen.
    /// Liefert den inneren Block und den verwendeten Schlüssel; ein Block
    /// unter dem Schlüssel eines aufgegebenen Wettlaufs gilt als verworfen.
    fn hm_tail_open(tail: &mut Tail, b: &Block, now: u64) -> Option<(Block, EncryptionInfo)> {
        let (s, e) = (tail.sec.as_mut()?, tail.enc.as_mut()?);
        let h = (b.channel << 4) | b.kind;
        for (sel, slot) in e.candidates(now) {
            if let Some(o) = s.try_open_in(h, &b.payload, sel.key) {
                if o.gap > 0 {
                    if let Some(u) = tail.unz.as_mut() {
                        u.lock();
                    }
                }
                if slot == enc::Slot::Race {
                    return None;
                }
                e.opened(slot);
                let inner = Block {
                    channel: b.kind,
                    kind: o.inner_kind,
                    payload: o.inner.to_vec(),
                };
                return Some((inner, sel.info()));
            }
        }
        s.note_miss();
        None
    }

    /// `taken`: Nachlauf, falls er schon aus der Sitzung genommen ist.
    fn hm_tail_pieces(&mut self, id: SessionId, pieces: Vec<Piece>, mut taken: Option<&mut Tail>) {
        let now = self.now_ms();
        let mut dropped = 0;
        for p in pieces {
            let b = match p {
                Piece::Text(t) => {
                    self.rx_stream(id, &t);
                    continue;
                }
                Piece::Block(b) => b,
            };
            // Chat, der das BYE bzw. den Neuaufbau gekreuzt hat: wie im Modus.
            let tail = match taken.as_deref_mut() {
                Some(t) => Some(t),
                None => self.sessions.get_mut(&id).and_then(|s| s.hm_tail.as_mut()),
            };
            let Some(tail) = tail else {
                dropped += 1;
                continue;
            };
            // Ab Version 3 mit der Sitzung des beendeten Modus prüfen (9.5)
            // bzw. öffnen (9.7); SEC-Blöcke erscheinen nie als Text.
            let mut label: (Option<EncryptionInfo>, bool) = (None, false);
            let (b, verified) = if tail.v3 && b.channel == crate::hmode::sec::CH_SEC {
                match Self::hm_tail_open(tail, &b, now) {
                    Some((inner, info)) if inner.channel == CH_CHAT => {
                        label.0 = Some(info);
                        (inner, true)
                    }
                    _ => {
                        dropped += 1;
                        continue;
                    }
                }
            } else if !tail.v3 || b.channel != CH_CHAT {
                (b, true)
            } else if let Some(s) = tail.sec.as_mut() {
                // Klartext, während die Verschlüsselung galt: Warnung.
                label.1 = tail.enc.as_ref().is_some_and(|e| e.rx.is_some());
                match sec::check_block(s, &b) {
                    (Some(crate::hmode::sec::Check::Hit { gap, .. }), d) => {
                        if gap > 0 {
                            if let Some(u) = tail.unz.as_mut() {
                                u.lock();
                            }
                        }
                        (Block { payload: d, ..b }, true)
                    }
                    (_, d) => (Block { payload: d, ..b }, false),
                }
            } else {
                // Kein abgeschlossener Handshake: nichts prüfbar.
                dropped += 1;
                continue;
            };
            let plain = match (b.channel, b.kind) {
                (CH_CHAT, KIND_TEXT) => Some(b.payload),
                // Gesperrter Entpacker (Fehler, Neuaufbau): nur Blöcke mit RESET.
                (CH_CHAT, KIND_TEXT_Z) if verified => {
                    tail.unz.as_mut().and_then(|u| u.unpack(&b.payload).ok())
                }
                (CH_CHAT, KIND_TEXT_Z) => tail.unz.as_ref().and_then(|u| u.probe(&b.payload).ok()),
                _ => None,
            };
            let Some(plain) = plain else {
                dropped += 1;
                continue;
            };
            let raw = String::from_utf8_lossy(&plain);
            let text = crate::text::clean(&raw, &mut tail.cr);
            self.hm_emit_chat(id, text, !verified, label);
        }
        if dropped > 0 {
            if let Some(port) = self.sessions.get(&id).map(|s| s.port) {
                self.debug(
                    port,
                    format!("hamterm-Modus aus: {dropped} nachlaufende Blöcke verworfen"),
                );
            }
        }
    }

    /// Nachlauf beenden: Gehaltenes geht als Text weiter.
    pub(super) fn hm_tail_end(&mut self, id: SessionId) {
        let Some(mut t) = self.sessions.get_mut(&id).and_then(|s| s.hm_tail.take()) else {
            return;
        };
        let pieces = t.dec.flush();
        self.hm_tail_pieces(id, pieces, Some(&mut t));
    }

    /// Fristen: Angebot ohne Antwort, Zählermeldung, Ende des Nachlaufs
    /// und dort ein gehaltener Blockanfang.
    pub(super) fn hm_tick(&mut self, id: SessionId, now: u64) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if let Some(t) = s.hm_tail.as_mut() {
            if t.until <= now {
                self.hm_tail_end(id);
            } else if t.dec.next_deadline().is_some_and(|d| d <= now) {
                let pieces = t.dec.flush();
                self.hm_tail_pieces(id, pieces, None);
            }
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        // Eigenes ist noch unterwegs: Die Gegenstelle kann nicht geantwortet
        // haben. Geht es gar nicht durch, trennt der Link von selbst.
        if s.link.has_pending_data() {
            if let Some(d) = s.hmode.answer_deadline() {
                *d = (*d).max(now + PENDING_RECHECK_MS);
            }
        }
        if matches!(s.hmode, HState::Offered { deadline, .. } if deadline <= now) {
            s.hmode = HState::Off;
            let target = self.target(id).unwrap_or_default();
            self.hm_log(id, &format!("hamterm-Modus: keine Antwort von {target}"));
            self.hm_emit(
                id,
                Some("Keine Antwort auf das Angebot".into()),
                HamtermStats::default(),
            );
            self.hm_downgrade(id, "keine Antwort auf das Angebot");
            return;
        }
        let enc_due = matches!(&s.hmode, HState::Active(a)
            if a.sec.as_ref().and_then(|x| x.enc.deadline()).is_some_and(|d| d <= now));
        if enc_due {
            self.hm_enc_tick(id, now);
        }
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let auth_late = matches!(&s.hmode, HState::Active(a)
            if a.sec.as_ref().is_some_and(|x| !x.ready() && x.deadline.is_some_and(|d| d <= now)));
        if auth_late {
            // HELLO bzw. CONFIRM nicht innerhalb der Absprache-Zeitgrenze (9.3).
            let detail = self.hm_sec_mut(id).map_or("", |s| s.waiting_for());
            self.hm_log(id, &format!("hamterm-Modus: Es fehlte {detail}"));
            self.hm_end(id, WHY_AUTH_TIMEOUT, true);
            return;
        }
        self.hm_watch_tick(id, now);
        // Im Modus wird ein gehaltener Blockanfang nie nach Frist als Text
        // freigegeben: Knoten teilen Blöcke auf, und AX.25 liefert den Rest
        // auch nach langer Wiederholung. Erst Modusende bzw. Nachlauf geben frei.
        let due = self.sessions.get(&id).is_some_and(|s| {
            matches!(&s.hmode, HState::Active(a)
                if (a.stats != a.reported || a.sec.as_ref().is_some_and(|x| x.dirty))
                    && a.reported_at + STATS_INTERVAL_MS <= now)
        });
        if due {
            self.hm_emit(id, None, HamtermStats::default());
        }
    }

    pub(super) fn hm_active(&self, id: SessionId) -> bool {
        self.sessions
            .get(&id)
            .is_some_and(|s| matches!(s.hmode, HState::Active(_)))
    }
}

#[cfg(test)]
mod split_tests {
    use super::split_chars;

    #[test]
    fn split_only_on_char_boundaries() {
        assert_eq!(split_chars("abcdef", 4), vec!["abcd", "ef"]);
        assert_eq!(split_chars("ääa", 3), vec!["ä", "äa"]);
        assert_eq!(split_chars("", 4), Vec::<&str>::new());
        assert_eq!(split_chars("€€", 4), vec!["€", "€"]);
    }
}
