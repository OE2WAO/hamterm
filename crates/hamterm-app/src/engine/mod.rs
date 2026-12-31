//! Engine: besitzt alle AX.25-Links und AXUDP-Ports, ordnet Frames zu,
//! bedient die Timer und spricht mit der Oberfläche über `Command`/`Event`.
//!
//! Die Engine läuft in einem eigenen Thread mit eigener (einfädiger)
//! tokio-Laufzeit; genau eine Task besitzt alle Links (siehe `run`).
//! `EngineHandle::command` ist synchron und wartet auf die Antwort, ist also
//! aus jedem Kontext (auch aus einer anderen tokio-Laufzeit) aufrufbar.
//!
//! Aufbau: `run` (Ereignisschleife, Timer, Ports), `state` (Zustand,
//! Kommandos, Link-Ausgaben), `routing` (Zuordnung empfangener Frames).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use hamterm_ax25::{DisconnectReason, LinkState, LinkStats};
use hamterm_transport::{DeviceReport, PortId};
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc};
use zeroize::Zeroizing;

use crate::incoming::Directory;
use crate::monitor::MonitorEntry;
use crate::own_calls::ProfileId;
use crate::settings::Settings;
use crate::transfer::sevenplus_set::SevenPlusInfo;
use crate::vault::SecretKind;

mod aprs;
mod aprs_beacon;
mod aprs_bulletin;
mod aprs_emergency;
mod aprs_msg;
mod aprs_net;
mod aprs_object;
mod aprs_query;
mod beacon;
mod comp;
mod extmodem;
mod hmode;
mod login;
mod modem_link;
mod path;
mod peer;
mod remote;
mod routing;
mod run;
mod same_channel;
mod session_link;
mod state;
mod xfer;

pub use aprs::{decode_aprs_row, APRS_DEST};
pub use aprs_beacon::AprsBeaconStatus;
pub use aprs_bulletin::{
    BulletinAction, BulletinRepeat, BulletinSent, BulletinSpec, BulletinState, BulletinWay,
    OwnBulletin,
};
pub use aprs_emergency::AprsEmergency;
pub use aprs_msg::AprsMsgAction;
pub use aprs_net::{AprsNetState, AprsNetStatus};
pub use aprs_object::{
    object_preview, ObjectPreview, ObjectRepeat, ObjectSent, ObjectSpec, ObjectState, OwnObject,
};
pub use beacon::{BeaconSpec, BeaconStatus, BEACON_MAX_BYTES};
pub use hmode::{
    EncMethod, EncryptionInfo, HamtermInfo, HamtermNote, HamtermState, HamtermStats, SecurityInfo,
    TrustLevel, ENC_ANSWER_MS, ENC_NO_ANSWER, ENC_NO_DISPUTED, ENC_NO_EMERGENCY, ENC_NO_GROUP,
    ENC_NO_USER, FILE_WINDOW_BLOCKS, MSG_EMERGENCY_OFF, MSG_ENC_DISPUTED, MSG_MODE_COMP,
    MSG_MODE_NO_COMP, MSG_MODE_ONLY_HAMTERM, MSG_MODE_WAIT, MSG_NOT_IN_MODE, MSG_PLAIN_LOCKED,
    MSG_RX_OFF, OFFER_TIMEOUT_MS, WHY_AUTH_TIMEOUT, WHY_BYE_UNVERIFIED, WHY_DATA_MISSING,
};
pub use path::{PathInfo, PathState, MSG_PATH_BUSY};
pub use xfer::{
    TransferDirection, TransferInfo, TransferProtocol, TransferState, TxCompression,
    MAX_SEND_BYTES, TRANSFER_TIMEOUT_MS,
};

/// Eingabe in einer reinen Sitzung (`Command::PureSession`, Winlink-Gateway)
/// abgewiesen: Dort spricht nur der Abgleich mit der Gegenstelle.
pub const MSG_PURE_INPUT: &str = "Verbindung gehört dem Winlink-Abgleich – keine Eingabe";

/// Kennung einer Sitzung (eindeutig für die Laufzeit der Engine).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SessionId(pub u64);

// `ApplySettings` ist groß; Kommandos sind selten, Boxen lohnt nicht.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Command {
    /// Verbindung aufbauen. `remote`/`via` als Rufzeichen-Text (`CALL-SSID`).
    Connect {
        port: PortId,
        /// SSID-Unterkonfiguration, aus deren Pool das eigene Rufzeichen kommt.
        profile: ProfileId,
        remote: String,
        via: Vec<String>,
    },
    /// Verbindung über einen Pfad (Digipeater und Knoten, siehe
    /// [`crate::route`]): AX.25 zum ersten Schritt, danach je Knoten
    /// `C <nächster>` bis zum Ziel (Stand als `Event::Path`). Ohne Knoten
    /// wie `Connect`. Antwort: `CommandReply::Session`.
    ConnectPath {
        port: PortId,
        profile: ProfileId,
        route: crate::route::Route,
    },
    /// Text senden; `\n` wird zu `\r`, Zeichensatz laut Port.
    Send {
        session: SessionId,
        text: String,
    },
    /// Sanft trennen: wartet, bis alle Daten bestätigt sind (höchstens 30 s),
    /// dann DISC und Warten auf UA. Ein weiteres `Disconnect` für dieselbe
    /// Sitzung trennt hart: ein DISC (falls noch keins unterwegs ist) und
    /// sofort lokal getrennt. Im Verbindungsaufbau bricht `Disconnect`
    /// sofort ab.
    Disconnect {
        session: SessionId,
    },
    ApplySettings(Settings),
    StartCapture(PathBuf),
    StopCapture,
    /// Programmende: alle laufenden Sitzungen ohne Warten trennen (je ein
    /// DISC, keine Wiederholung abgewartet). Antwortet erst, nachdem die
    /// Ports kurz Gelegenheit zum Senden hatten.
    DisconnectAll,
    /// Einen fehlgeschlagenen Port (belegt, Name nicht auflösbar) neu
    /// starten. Bei einem laufenden Port wirkungslos.
    RetryPort(PortId),
    /// Fremde Verbindung zwischen `a` und `b` auf dem Port mitlesen (TRACE).
    /// Antwort: `CommandReply::Trace`; der Nachlauf kommt vorher als `Event::Trace`.
    TraceStart {
        port: PortId,
        a: String,
        b: String,
    },
    /// Spur beenden.
    TraceStop {
        id: u32,
    },
    /// Bake (UI-Frame) sofort senden; mit `every_min` danach im Abstand
    /// wiederholen, bis `BeaconStop` oder Programmende.
    Beacon {
        spec: BeaconSpec,
        every_min: Option<u32>,
    },
    /// Wiederholte Bake beenden.
    BeaconStop,
    /// Alle bekannten APRS-Stationen; Antwort `CommandReply::AprsStations`.
    AprsStations,
    /// Rohframes der Spurpunkte einer Station; Antwort
    /// `CommandReply::AprsTrackFrames`.
    AprsTrackFrames {
        key: String,
    },
    /// APRS-Bake sofort senden (nur bei vollständiger Einrichtung).
    AprsBeaconNow,
    /// APRS-Bake anhalten (`true`) bzw. fortsetzen; gilt bis Programmende.
    AprsBeaconPause(bool),
    /// APRS-Nachricht einreihen; Antwort `CommandReply::AprsMsg`.
    AprsSend {
        to: String,
        text: String,
    },
    /// Eigene APRS-Nachricht: erneut senden, anhalten, fortsetzen, verwerfen.
    AprsMsgAction {
        id: i64,
        action: AprsMsgAction,
    },
    /// Eigene Bulletins; Antwort `CommandReply::AprsBulletins`.
    AprsBulletins,
    /// Bulletin senden; `replace`: neuer Text für dieses laufende.
    AprsBulletinSend {
        spec: BulletinSpec,
        replace: Option<i64>,
    },
    AprsBulletinAction {
        id: i64,
        action: BulletinAction,
    },
    /// Eigene Objekte; Antwort `CommandReply::AprsObjects`.
    AprsObjects,
    /// Objekt setzen; `replace`: neuer Inhalt für dieses.
    AprsObjectSend {
        spec: ObjectSpec,
        replace: Option<i64>,
    },
    AprsObjectAction {
        id: i64,
        action: BulletinAction,
    },
    /// Gespräch löschen: offene Nachrichten an `peer` verlassen die
    /// Warteschlange, dann wird der Verlauf in der Ablage gelöscht; danach
    /// `Event::AprsPeerDeleted`.
    AprsDeletePeer {
        own_call: String,
        peer: String,
    },
    /// Umschalter der Gespräche des eigenen APRS-Rufzeichens (nur die, die
    /// nicht auf Automatik stehen); Antwort `CommandReply::AprsRoutes`.
    AprsRoutes,
    /// Umschalter eines Gesprächs (Automatik/Funk/NET) setzen; gilt ab dem
    /// nächsten Versuch.
    AprsSetRoute {
        peer: String,
        route: crate::store::aprs::AprsRoute,
    },
    /// Stationen und Warteschlange neu aus der Ablage laden (nach dem
    /// Einspielen eines Backups mit APRS-Teil), auch bei gleichem Rufzeichen.
    AprsReload,
    /// Zustand der NET-Verbindung; Antwort `CommandReply::AprsNet`.
    AprsNetStatus,
    /// Aktueller Zustand der Bake; Antwort `CommandReply::AprsBeacon`.
    AprsBeaconStatus,
    /// NET-Client neu starten und den Passcode neu lesen (etwa nach einem
    /// neuen Passcode bei unveränderten Einstellungen).
    AprsNetRelogin,
    /// Kartenausschnitt `(Süd, West, Nord, Ost)` zusätzlich aus NET empfangen
    /// (Temperaturkarte); `None` beendet das.
    AprsNetView(Option<(f64, f64, f64, f64)>),
    /// Stationsdaten der als hamterm erkannten Zielstation anfordern
    /// (`[hamterm:info?]`); Ergebnis als `Event::PeerInfoResult`.
    FetchPeerInfo {
        session: SessionId,
    },
    /// Sperre fürs Einspielen eines Backups setzen (`true`) oder lösen.
    /// Solange sie gesetzt ist, meldet `Connect` „Einspielen läuft“ und
    /// eingehende Verbindungswünsche bekommen ein DM. Antwort:
    /// `CommandReply::Sessions` mit der Zahl laufender Sitzungen (verbunden,
    /// im Aufbau oder gerade endend).
    SetRestoring(bool),
    /// Der Nutzer hat den Vertrauensstatus eines Schlüssels des erklärten
    /// Rufzeichens `call` (ohne SSID) geändert: laufende Sitzungen lesen ihn
    /// neu aus dem Vertrauensspeicher und melden `Event::Hamterm`.
    /// Antwort: `CommandReply::None`.
    PeerTrustChanged {
        call: String,
    },
    /// Verschlüsselung anfragen (ENC_REQ, Protokoll 9.6): Stationsschlüssel
    /// (`group` = `None`) oder ein eigener Gruppenschlüssel (Kennung). Nur
    /// mit Notfallfunktionen, Version 3 nach dem Handshake und nicht
    /// strittigem Schlüssel. Antwort: `CommandReply::None`.
    EncryptionRequest {
        session: SessionId,
        group: Option<[u8; 4]>,
    },
    /// Entscheidung über die Anfrage der Gegenstelle (ENC_ACK bzw. ENC_NO 4).
    EncryptionAnswer {
        session: SessionId,
        accept: bool,
    },
    /// Verschlüsselung beenden (ENC_OFF) bzw. eigene Anfrage zurückziehen.
    EncryptionOff {
        session: SessionId,
    },
    /// Nach einem Ende der Verschlüsselung ohne eigenes Zutun: wieder im
    /// Klartext senden (hebt die Sperre auf).
    ConfirmPlaintext {
        session: SessionId,
    },
    /// Hinweis als Debug-Eintrag im Monitor (ohne Port), z. B.
    /// „Protokolldatei nicht beschreibbar“. Antwort: `CommandReply::None`.
    DebugNote(String),
    /// Fehlerhinweis für die Oberfläche (`Event::Error`) und zusätzlich als
    /// Debug-Eintrag im Monitor, z. B. „Verbindungsprotokoll nicht
    /// beschreibbar“. Antwort: `CommandReply::None`.
    ReportError(String),
    /// //COMP (Huffman je I-Frame, TNT/LinPac) ein- oder ausschalten.
    /// Einschalten sendet `//COMP 1` ungepackt, Ausschalten `//COMP 0` noch
    /// gepackt; danach gilt der neue Zustand. Ist der Zustand schon so:
    /// wirkungslos. Antwort: `CommandReply::None`.
    SetCompression {
        session: SessionId,
        on: bool,
    },
    /// Datei senden, Verfahren `protocol` (AutoBIN: Kopfzeile, Warten auf
    /// `#OK#`, Daten). Fehler: Sitzung nicht verbunden, schon eine
    /// Übertragung, Datei fehlt, leer oder größer als 10 MB, ZIP
    /// fehlgeschlagen, Verfahren nicht möglich. Antwort:
    /// `CommandReply::None`; der Verlauf kommt als `Event::Transfer`.
    /// Während des Sendens wird `Send` mit „Dateiübertragung läuft“ abgewiesen.
    SendFile {
        session: SessionId,
        path: PathBuf,
        compression: TxCompression,
        protocol: TransferProtocol,
    },
    /// Rohbytes ohne Zeichensatz senden (bei //COMP gepackt), z. B. für
    /// Tests und Werkzeuge, die Binärprotokolle von Hand sprechen. Gesperrt
    /// wie `Send` während einer Übertragung. Antwort: `CommandReply::Sent`.
    SendRaw {
        session: SessionId,
        data: Vec<u8>,
    },
    /// Roher Empfangsabgriff der Sitzung ein/aus: solange er an ist, meldet
    /// die Engine die empfangenen Info-Bytes jedes I-Frames (nach dem
    /// Entpacken bei //COMP) zusätzlich als `Event::SessionRaw`. Zugleich
    /// Automatik-Betrieb: Empfangenes geht nur noch als Rohdaten und
    /// `SessionData` hinaus; die Engine reagiert nicht darauf (keine
    /// Dateiübertragung, kein //COMP, keine Fernsteuerbefehle, keine
    /// hamterm-Erkennung) – nur die Anmelde-Automatik beim Aufbau bleibt.
    /// Endet mit der Sitzung. Antwort: `CommandReply::None`.
    RawTap {
        session: SessionId,
        on: bool,
    },
    /// Automatik-Sitzung: Binärempfang erlauben (`on`) bzw. wieder sperren.
    /// Nur solange erlaubt, startet die Zeile `#DIDADIT#` bzw. eine
    /// AutoBIN-Kopfzeile `#BIN#…` (Antwort `#OK#`) den Empfang in den
    /// Download-Ordner (Verlauf als `Event::Transfer`); YAPP und 7plus bleiben
    /// aus. Eine laufende Übertragung endet nicht beim Sperren. Antwort:
    /// `CommandReply::None`.
    AutomationDidadit {
        session: SessionId,
        on: bool,
    },
    /// Automatik-Sitzung hat ihr Ziel erreicht: `*** connected to` bzw.
    /// `*** reconnected to` im Empfangstext wechseln das Ziel nicht mehr
    /// (keine neue Anmelde-Automatik). Antwort: `CommandReply::None`.
    TargetReached {
        session: SessionId,
    },
    /// Automatik-Sitzung „rein“ (Winlink-Gateway): Die Engine sendet in
    /// dieser Sitzung nichts von sich aus – keine Anmelde-Automatik (eine
    /// schon wartende endet), keine Kennzeile, kein hamterm-Modus; nur
    /// `SendRaw` des Aufrufers geht hinaus (`Send` wird mit
    /// [`MSG_PURE_INPUT`] abgewiesen). Nur nach `RawTap` (an); endet
    /// mit der Sitzung. Antwort: `CommandReply::None`.
    PureSession {
        session: SessionId,
    },
    /// Wie `Connect`, Ziel ist ein Winlink-Gateway: Die Sitzung ist vom
    /// Anlegen an eine reine Automatik-Sitzung (wie `RawTap` an und
    /// `PureSession` in einem Schritt), bevor irgendein Frame der
    /// Gegenstelle verarbeitet wird. Antwort: `CommandReply::Session`.
    ///
    /// `local`: `None` wählt das eigene Rufzeichen wie `Connect` aus dem
    /// Pool; `Some` gibt genau dieses vor (Grundrufzeichen des Profils mit
    /// SSID aus dessen Pool).
    ConnectGateway {
        port: PortId,
        profile: ProfileId,
        remote: String,
        via: Vec<String>,
        local: Option<String>,
    },
    /// Ist `0` ein Port eines externen Modems? Antwort: `CommandReply::Flag`.
    IsModemPort(PortId),
    /// Laufende Übertragung der Sitzung abbrechen (Empfang: `.part` weg,
    /// restliche Bytes still verschlucken; Senden: keine weiteren Blöcke).
    /// Ohne Übertragung wirkungslos. Im hamterm-Modus bricht `direction`
    /// nur diese Richtung ab (`None`: beide); klassische Verfahren beachten
    /// sie nicht. Antwort: `CommandReply::None`.
    AbortTransfer {
        session: SessionId,
        direction: Option<TransferDirection>,
    },
}

/// Höchstwartezeit (ms) auf die Antwort einer Stationsdaten-Anfrage.
pub const PEER_INFO_TIMEOUT_MS: u64 = 120_000;

/// Ergebnis einer Stationsdaten-Anfrage. JSON: `{"kind": "<Variante>", ...}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum PeerInfoOutcome {
    /// Ins Verzeichnis übernommen (`entry` = Rufzeichen des Eintrags);
    /// leeres `changed` = Eintrag war schon aktuell.
    Merged {
        entry: String,
        created: bool,
        changed: Vec<String>,
    },
    /// Keine Antwort innerhalb von `PEER_INFO_TIMEOUT_MS`.
    NoAnswer,
    /// Antwort nicht lesbar (Grund im Monitor).
    Unreadable,
    /// Antwort ohne Felder: die Gegenstelle hat keine Stationsdaten hinterlegt.
    Empty,
    /// Übernahme ins Verzeichnis fehlgeschlagen.
    Failed { message: String },
}

/// Zustand eines Ports mit externem Modem (`Event::PortExtModem`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtModemPortState {
    /// Verbunden mit (Gegenstelle laut Modem); `None` ohne Verbindung.
    pub remote: Option<String>,
    /// Bandbreite der Verbindung in Hz, falls das Modem sie meldet.
    pub bandwidth: Option<u32>,
    /// Kanal belegt.
    pub busy: bool,
    /// Noch nicht gesendete Bytes im Modem.
    pub buffer: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortStatus {
    Up,
    /// Lokaler UDP-Port belegt oder gesperrt (anderes Programm, reservierter
    /// Portbereich). Die Oberfläche formuliert den Text selbst (i18n).
    Busy(u16),
    Error(String),
    /// Verbindung zum TNC getrennt (KISS über TCP: Direwolf o. Ä. nicht
    /// erreichbar; seriell: Gerät fehlt); der Port versucht selbsttätig neu
    /// zu verbinden. Text: Grund mit Hinweis, für die Anzeige fertig.
    Reconnecting(String),
    /// Port in den Einstellungen ausgeschaltet (nicht geöffnet).
    Off,
}

/// Ereignisse an die Oberfläche. JSON: `{"type": "<Variante>", ...}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Event {
    /// Neue Einträge einer Spur (TRACE).
    Trace {
        id: u32,
        items: Vec<crate::trace::TraceItem>,
    },
    SessionOpened {
        id: SessionId,
        local: String,
        remote: String,
        port: PortId,
        via: Vec<String>,
        incoming: bool,
        ssid_auto: bool,
        /// Name des Ports aus den Einstellungen (sonst leer).
        port_name: String,
    },
    SessionState {
        id: SessionId,
        state: LinkState,
        reason: Option<DisconnectReason>,
    },
    SessionData {
        id: SessionId,
        text: String,
        /// hamterm-Modus ab Version 3: nicht bestätigt (Block mit falschem
        /// Prüfzeichen bzw. Text außerhalb der Blöcke); die Oberfläche
        /// markiert ihn („nicht bestätigt“).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unverified: bool,
        /// Verschlüsselt empfangen mit diesem Schlüssel (je Block, 9.6 Punkt 8).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        encryption: Option<EncryptionInfo>,
        /// Klartext empfangen, während die Verschlüsselung gilt: Warnung
        /// „unverschlüsselt empfangen“.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unencrypted: bool,
    },
    /// Roh empfangene Info-Bytes eines I-Frames (nur bei `Command::RawTap`),
    /// unverändert und in Empfangsreihenfolge, unabhängig von Zeichensatz,
    /// Filtern, Modus und Übertragungen. Wird nicht ans Fenster weitergegeben.
    SessionRaw {
        id: SessionId,
        data: Vec<u8>,
    },
    /// Weiterverbindung über einen Knoten erkannt (`*** connected to` /
    /// `*** reconnected to` im Empfangstext): Stationen hinter der
    /// Gegenstelle, in Verbindungsreihenfolge; leer = zurück bei der
    /// Gegenstelle. Kommt nach dem `SessionData` mit der Meldung.
    SessionHops {
        id: SessionId,
        hops: Vec<String>,
    },
    /// Stand einer Verbindung über einen Pfad (`Command::ConnectPath` mit
    /// Knoten): Anfang, jeder gesendete Knotenbefehl, Ende (erreicht,
    /// gescheitert, abgebrochen). Kommt nach `SessionOpened`.
    Path {
        id: SessionId,
        info: PathInfo,
    },
    /// Alle Teilstücke eines `Command::Send` sind bestätigt
    /// (`send` = Wert aus `CommandReply::Sent`).
    Delivered {
        id: SessionId,
        send: u64,
    },
    /// Verbindung wurde während des Datenaustauschs neu aufgebaut; Daten
    /// können doppelt sein oder fehlen (siehe `docs/bekannte-einschraenkungen.md`).
    SessionReset {
        id: SessionId,
    },
    SessionStats {
        id: SessionId,
        stats: LinkStats,
    },
    Monitor(MonitorEntry),
    Port {
        id: PortId,
        status: PortStatus,
    },
    /// Was das Gerät beim Einschalten des Ports gemeldet hat (TH-D74/D75).
    PortDevice {
        id: PortId,
        device: DeviceReport,
    },
    /// Soundkarte: Eingangspegel (dBFS) und Kanal belegt (DCD), etwa 5-mal
    /// pro Sekunde. Kommt nicht ins Debug-Protokoll.
    PortAudio {
        id: PortId,
        level_dbfs: f32,
        dcd: bool,
    },
    /// Soundkarte: Sender (PTT) ein oder aus.
    PortTransmit {
        id: PortId,
        on: bool,
    },
    /// Externes Modem: Zustand des Ports (bei jeder Änderung).
    PortExtModem {
        id: PortId,
        state: ExtModemPortState,
    },
    /// Soundkarte: gemessene TXDelay (ms) der Station `call`, die auf `port`
    /// direkt gehört wurde (erster Rahmen eines Durchgangs).
    PeerTxDelay {
        port: PortId,
        call: String,
        ms: u16,
    },
    /// Soundkarte: Empfang der Station `call`, die auf `port` direkt gehört
    /// wurde: Signalqualität (0–100) und Pegel (dBFS) ihres letzten Rahmens.
    PeerSignal {
        port: PortId,
        call: String,
        quality: u8,
        level_dbfs: f32,
    },
    /// Soundkarte: `count` weitere Rahmen mit falscher Prüfsumme auf dem Port
    /// (der Absender ist nicht verlässlich lesbar).
    PortBadFrames {
        id: PortId,
        count: u32,
    },
    /// Soundkarte: `frames` weitere mit FX.25 gesendete Rahmen gehört, davon
    /// `rescued` nur dank der Fehlerkorrektur lesbar.
    PortFx25 {
        id: PortId,
        frames: u32,
        rescued: u32,
    },
    /// Wiederholte Bake gestartet, gesendet bzw. beendet (`status` = `None`);
    /// `error`: die fällige Aussendung entfiel.
    Beacon {
        status: Option<BeaconStatus>,
        error: Option<String>,
    },
    /// APRS-Stationen neu oder geändert bzw. entfernt (`removed`: Schlüssel);
    /// gebündelt, höchstens alle 500 ms, beim Start einmal für alle.
    AprsStations {
        stations: Vec<hamterm_aprs::stations::Station>,
        removed: Vec<String>,
    },
    /// Zustand der automatischen APRS-Bake.
    AprsBeacon {
        status: AprsBeaconStatus,
    },
    /// APRS-Nachricht neu oder geändert.
    AprsMessage {
        msg: crate::store::aprs::AprsMsgRow,
    },
    /// Eigene Bulletins (bei jeder Änderung alle).
    AprsBulletins {
        list: Vec<OwnBulletin>,
    },
    /// Ein eigenes Bulletin ging zum ersten Mal hinaus (Logbuch).
    AprsBulletinSent {
        sent: BulletinSent,
    },
    /// Eigene Objekte (bei jeder Änderung alle).
    AprsObjects {
        list: Vec<OwnObject>,
    },
    /// Eigenes Objekt gesetzt, geändert oder gelöscht (Logbuch).
    AprsObjectSent {
        sent: ObjectSent,
    },
    /// Notfallkennzeichen empfangen (`first`: neu, sonst weitere Aussendung).
    AprsEmergency {
        alert: AprsEmergency,
    },
    /// Die Station `key` sendet kein Notfallkennzeichen mehr.
    AprsEmergencyEnded {
        key: String,
    },
    /// Zustand der NET-Verbindung (bei jeder Änderung).
    AprsNet {
        status: AprsNetStatus,
    },
    /// Gespräch `own_call`/`peer` gelöscht.
    AprsPeerDeleted {
        own_call: String,
        peer: String,
    },
    Error {
        message: String,
    },
    /// Programmende: kommt von `DisconnectAll` vor dem Trennen.
    ShuttingDown,
    /// Eingehender Verbindungswunsch abgewiesen (Einstellung oder
    /// Höchstzahl der Verbindungen); die Gegenstelle bekam ein DM.
    /// Wiederholungen derselben (eigenes Rufzeichen, Gegenstelle, Port)
    /// innerhalb von 60 s werden nicht erneut gemeldet. `via` wie bei
    /// `SessionOpened` (Rückweg).
    IncomingRejected {
        local: String,
        remote: String,
        port: PortId,
        port_name: String,
        via: Vec<String>,
    },
    /// Begrüßungstext an einen Anrufer gesendet; kommt direkt nach dem
    /// `SessionOpened` der Sitzung. `send` wie bei `CommandReply::Sent`
    /// (Bestätigung über `Delivered`).
    Greeting {
        id: SessionId,
        text: String,
        send: u64,
        /// Antwort auf einen Fernsteuerbefehl statt Begrüßung.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reply: bool,
    },
    /// Zielstation (letzte Weiterverbindung, sonst Gegenstelle) hat sich mit
    /// der Kennzeile als hamterm ausgewiesen (`version` = `Some`) bzw. die
    /// Erkennung ist erloschen, weil das Ziel gewechselt hat (`None`).
    PeerDetected {
        id: SessionId,
        call: String,
        version: Option<String>,
    },
    /// Ergebnis von `Command::FetchPeerInfo` für die Zielstation `call`.
    PeerInfoResult {
        id: SessionId,
        call: String,
        outcome: PeerInfoOutcome,
    },
    /// Die hamterm-Gegenstelle `call` hat die eigenen Stationsangaben
    /// abgeholt (`[hamterm:info?]` beantwortet).
    PeerInfoServed {
        id: SessionId,
        call: String,
    },
    /// Anmeldeabfrage der Zielstation `call` automatisch beantwortet
    /// (`sysop` = mit dem SysOp-Passwort).
    /// Die Gegenstelle `call` hat einen Fernsteuerbefehl gesendet (beantwortet).
    RemoteCommand {
        id: SessionId,
        call: String,
        command: String,
    },
    /// `//RING`: die Gegenstelle `call` möchte den Funker erreichen.
    RemoteRing {
        id: SessionId,
        call: String,
    },
    LoginAnswered {
        id: SessionId,
        call: String,
        sysop: bool,
    },
    /// Anmeldeabfrage erkannt, aber nicht beantwortet (nichts gesendet);
    /// `reason` nennt den Grund, nie das Passwort.
    LoginFailed {
        id: SessionId,
        call: String,
        sysop: bool,
        reason: String,
    },
    /// //COMP der Sitzung umgeschaltet; `by_peer` = durch eine empfangene
    /// Zeile `//COMP 1|0|ON|OFF` (sonst eigener Befehl, getippte Zeile oder
    /// Verbindungsende).
    Compression {
        id: SessionId,
        on: bool,
        by_peer: bool,
    },
    /// Stand einer Dateiübertragung (Anfang, Fortschritt höchstens alle
    /// 500 ms, Ende immer).
    Transfer {
        id: SessionId,
        transfer: TransferInfo,
    },
    /// 7plus-Teil im Terminal erkannt und abgelegt bzw. Satz zusammengesetzt
    /// (`info.complete`, `info.path`); Fehler als `info.message` mit `have` 0.
    SevenPlus {
        id: SessionId,
        info: SevenPlusInfo,
    },
    /// Stand des hamterm-Modus: bei jedem Zustandswechsel, Änderungen der
    /// Zähler höchstens alle 1000 ms.
    Hamterm {
        id: SessionId,
        info: HamtermInfo,
    },
    /// Sichtbare Systemzeile des hamterm-Modus ab Version 3 (Zählerlücke,
    /// BYE ohne gültiges Prüfzeichen, Rufzeichen-Hinweise, „Gegenstelle
    /// ohne Signatur“); die Oberfläche formuliert den Text.
    HamtermNote {
        id: SessionId,
        note: HamtermNote,
    },
}

/// Zugriff auf gespeicherte Passwörter (Tresor) für die Anmelde-Automatik.
/// `Ok(None)` = nichts gespeichert, `Err` = Speicher nicht lesbar.
pub trait Credentials: Send {
    fn secret(&self, call: &str, kind: SecretKind) -> Result<Option<Zeroizing<String>>, String>;
    /// Anmelde-Passwort (Login/SysOp) an der Gegenstelle `call` für das
    /// eigene Grundrufzeichen `own`.
    fn login_secret(
        &self,
        _call: &str,
        _own: &str,
        _kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        Err("Passwortspeicher nicht verfügbar".into())
    }
    /// Öffnet mit dem lokalen Tresor versiegelte Daten (Gruppenschlüssel im
    /// Stationsverzeichnis), ohne auf eine Entsperr-Abfrage zu warten.
    fn open_sealed(&self, _sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        Err("Passwortspeicher nicht verfügbar".into())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CommandReply {
    None,
    Session(SessionId),
    Sent(u64),
    /// Ja/Nein (Antwort auf `IsModemPort`).
    Flag(bool),
    /// Zahl laufender Sitzungen (Antwort auf `SetRestoring`).
    Sessions(u32),
    /// Kennung der neuen Spur (Antwort auf `TraceStart`).
    Trace(u32),
    /// Alle bekannten APRS-Stationen (Antwort auf `AprsStations`).
    AprsStations(Vec<hamterm_aprs::stations::Station>),
    /// (ms, Rohframe) je Spurpunkt (Antwort auf `AprsTrackFrames`).
    AprsTrackFrames(Vec<(i64, String)>),
    /// Die angelegte Nachricht (Antwort auf `AprsSend`).
    AprsMsg(crate::store::aprs::AprsMsgRow),
    /// Eigene Bulletins (Antwort auf `AprsBulletins`).
    AprsBulletins(Vec<OwnBulletin>),
    /// Eigene Objekte (Antwort auf `AprsObjects`).
    AprsObjects(Vec<OwnObject>),
    /// Zustand der NET-Verbindung (Antwort auf `AprsNetStatus`).
    AprsNet(AprsNetStatus),
    /// Zustand der Bake (Antwort auf `AprsBeaconStatus`).
    AprsBeacon(AprsBeaconStatus),
    /// Umschalter der Gespräche (Antwort auf `AprsRoutes`).
    AprsRoutes(Vec<(String, crate::store::aprs::AprsRoute)>),
}

type Reply = std::sync::mpsc::SyncSender<Result<CommandReply, String>>;

/// Kapazität des Ereigniskanals; langsame Empfänger verpassen ältere
/// Ereignisse (`RecvError::Lagged`).
const EVENT_CAPACITY: usize = 4096;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);

pub struct EngineHandle {
    cmd: mpsc::UnboundedSender<(Command, Reply)>,
    events: broadcast::Sender<Event>,
    /// Empfänger seit dem Start: der erste `subscribe` bekommt ihn, damit
    /// frühe Ereignisse (Port bereit, Hinweise aus den Einstellungen) nicht
    /// verloren gehen.
    first: Mutex<Option<broadcast::Receiver<Event>>>,
}

impl EngineHandle {
    /// Führt ein Kommando aus und wartet auf das Ergebnis.
    pub fn command(&self, c: Command) -> Result<CommandReply, String> {
        self.command_timeout(c, COMMAND_TIMEOUT)
    }

    /// Wie `command`, aber mit eigener Höchstwartezeit (z. B. beim
    /// Programmende, das nicht hängen darf).
    pub fn command_timeout(&self, c: Command, wait: Duration) -> Result<CommandReply, String> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.cmd
            .send((c, tx))
            .map_err(|_| "Engine läuft nicht".to_string())?;
        rx.recv_timeout(wait)
            .map_err(|_| "Engine antwortet nicht".to_string())?
    }

    /// Kommando abschicken, ohne auf das Ergebnis zu warten (blockiert nie).
    pub fn post(&self, c: Command) -> Result<(), String> {
        let (tx, _rx) = std::sync::mpsc::sync_channel(1);
        self.cmd
            .send((c, tx))
            .map_err(|_| "Engine läuft nicht".to_string())
    }

    /// Ereignisse abonnieren. Der erste Aufruf liefert alle Ereignisse seit
    /// dem Start, spätere nur neue.
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        let first = self.first.lock().ok().and_then(|mut f| f.take());
        first.unwrap_or_else(|| self.events.subscribe())
    }

    /// Nur neue Ereignisse abonnieren (nie den Empfänger seit dem Start,
    /// der dem ersten `subscribe` gehört, z. B. der Weiterleitung ans Fenster).
    pub fn subscribe_new(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    /// Weiterer Zugang zur selben Engine (Kommandos und neue Ereignisse),
    /// z. B. für eine Leitung, die länger lebt als der Aufrufer. Die Engine
    /// läuft, solange irgendein Zugang besteht.
    pub(crate) fn share(&self) -> EngineHandle {
        EngineHandle {
            cmd: self.cmd.clone(),
            events: self.events.clone(),
            first: Mutex::new(None),
        }
    }
}

/// Test-Zugang ohne Engine: Kommandos landen im zurückgegebenen Kanal und
/// werden mit `CommandReply::None` beantwortet. Der Thread endet, sobald
/// der letzte Zugang (der Handle und seine `share`-Kopien) freigegeben ist.
#[cfg(test)]
pub(crate) fn test_handle() -> (EngineHandle, std::sync::mpsc::Receiver<Command>) {
    let (cmd, mut cmd_rx) = mpsc::unbounded_channel::<(Command, Reply)>();
    let (seen_tx, seen_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while let Some((c, reply)) = cmd_rx.blocking_recv() {
            let _ = seen_tx.send(c);
            let _ = reply.send(Ok(CommandReply::None));
        }
    });
    let h = EngineHandle {
        cmd,
        events: broadcast::channel(16).0,
        first: Mutex::new(None),
    };
    (h, seen_rx)
}

/// Startet die Engine in einem eigenen Thread. Endet, wenn der
/// `EngineHandle` freigegeben wird. Ohne Verzeichnis: alle Anrufer werden
/// angenommen, keine Begrüßung.
pub fn start(settings: Settings) -> EngineHandle {
    start_with(settings, EngineOptions::default())
}

/// Wie `start`; zusätzlich gehen `SessionOpened`, `SessionState`,
/// `SessionStats`, `SessionHops`, `IncomingRejected` und `ShuttingDown`
/// verlustfrei über `journal` (unabhängig vom Broadcast, der bei langsamen
/// Empfängern Ereignisse verwirft). Ist der Empfänger weg, wird das ignoriert.
pub fn start_with_journal(settings: Settings, journal: Journal) -> EngineHandle {
    start_with(
        settings,
        EngineOptions {
            journal: Some(journal),
            directory: None,
            credentials: None,
            transfer_timeout_ms: None,
            aprs: None,
        },
    )
}

/// Zusätze beim Start der Engine.
#[derive(Default)]
pub struct EngineOptions {
    /// Verlustfreier Kanal fürs Verbindungsprotokoll (siehe `start_with_journal`).
    pub journal: Option<Journal>,
    /// Stationsverzeichnis: mit Verzeichnis entscheidet die Engine nach
    /// `[incoming] accept` über Anrufer und sendet den Begrüßungstext.
    pub directory: Option<Box<dyn Directory>>,
    /// Passwortspeicher für die Anmelde-Automatik; ohne ihn werden erkannte
    /// Abfragen mit `LoginFailed` gemeldet.
    pub credentials: Option<Box<dyn Credentials>>,
    /// Frist der Dateiübertragung in ms (Warten auf `#OK#`, Empfang ohne
    /// Daten); `None` = `TRANSFER_TIMEOUT_MS` (120 s). Für Tests kürzbar.
    pub transfer_timeout_ms: Option<u64>,
    /// Ablage für APRS (Frames, Nachrichten); ohne sie läuft APRS nur im
    /// Speicher (kein Wiederaufbau beim Start).
    pub aprs: Option<Box<dyn crate::aprs_store::AprsStore>>,
}

/// Startet die Engine mit Zusätzen (Journal, Verzeichnis).
pub fn start_with(settings: Settings, opts: EngineOptions) -> EngineHandle {
    spawn(settings, opts)
}

/// Sender des verlustfreien Ereigniskanals fürs Verbindungsprotokoll.
pub type Journal = std::sync::mpsc::Sender<crate::journal::JournalMsg>;

fn spawn(settings: Settings, opts: EngineOptions) -> EngineHandle {
    spawn_inner(settings, opts, None)
}

/// Wie `start_with`, externe Modems über `ext_open` statt über TCP (Tests).
#[cfg(test)]
pub(crate) fn start_with_ext(
    settings: Settings,
    opts: EngineOptions,
    ext_open: run::ExtOpener,
) -> EngineHandle {
    spawn_inner(settings, opts, Some(ext_open))
}

fn spawn_inner(
    settings: Settings,
    opts: EngineOptions,
    ext_open: Option<run::ExtOpener>,
) -> EngineHandle {
    let (events, first) = broadcast::channel(EVENT_CAPACITY);
    let (cmd, cmd_rx) = mpsc::unbounded_channel();
    let ev = events.clone();
    let spawned = std::thread::Builder::new()
        .name("hamterm-engine".into())
        .spawn(move || {
            match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt.block_on(run::run_with(settings, cmd_rx, ev, opts, ext_open)),
                Err(e) => {
                    let _ = ev.send(Event::Error {
                        message: format!("Engine konnte nicht starten: {e}"),
                    });
                }
            }
        });
    if let Err(e) = spawned {
        let _ = events.send(Event::Error {
            message: format!("Engine-Thread konnte nicht starten: {e}"),
        });
    }
    EngineHandle {
        cmd,
        events,
        first: Mutex::new(Some(first)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Dir;
    use hamterm_ax25::{Address, Callsign, Control, Frame};

    #[test]
    fn trace_event_json() {
        use crate::trace::TraceItem;
        let e = Event::Trace {
            id: 1,
            items: vec![TraceItem::Text {
                time_ms: 2,
                from: "A".into(),
                text: "x".into(),
            }],
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"type":"Trace","id":1,"items":[{"kind":"text","time_ms":2,"from":"A","text":"x"}]}"#
        );
    }

    #[test]
    fn event_json_is_tagged_and_roundtrips() {
        let f = Frame {
            addr: Address {
                dest: Callsign::parse("OE5DXL").unwrap(),
                src: Callsign::parse("OE2WAO-1").unwrap(),
                digis: vec![],
                command: true,
            },
            control: Control::SABM { p: true },
            pid: None,
            info: vec![],
        };
        let events = vec![
            Event::Monitor(MonitorEntry::frame(5, PortId(1), Dir::Tx, &f, f.encode())),
            Event::Error {
                message: "x".into(),
            },
            Event::SessionState {
                id: SessionId(3),
                state: LinkState::Disconnected,
                reason: Some(DisconnectReason::Timeout),
            },
            Event::Port {
                id: PortId(1),
                status: PortStatus::Error("belegt".into()),
            },
            Event::Port {
                id: PortId(1),
                status: PortStatus::Busy(47101),
            },
            Event::Port {
                id: PortId(2),
                status: PortStatus::Reconnecting("keine Antwort".into()),
            },
            Event::SessionReset { id: SessionId(1) },
            Event::SessionHops {
                id: SessionId(2),
                hops: vec!["OE2XZR-8".into()],
            },
            Event::SessionOpened {
                id: SessionId(4),
                local: "OE2WAO-1".into(),
                remote: "OE5DXL".into(),
                port: PortId(1),
                via: vec![],
                incoming: false,
                ssid_auto: false,
                port_name: "HAMNET".into(),
            },
            Event::IncomingRejected {
                local: "OE2WAO".into(),
                remote: "OE9ABC".into(),
                port: PortId(1),
                port_name: "HAMNET".into(),
                via: vec!["OE2XZR".into()],
            },
            Event::Greeting {
                id: SessionId(5),
                text: "Hello OE9ABC
"
                .into(),
                send: 7,
                reply: false,
            },
            Event::ShuttingDown,
            Event::PeerDetected {
                id: SessionId(6),
                call: "OE5DXL".into(),
                version: Some("0.2.0".into()),
            },
            Event::PeerDetected {
                id: SessionId(6),
                call: "OE5DXL".into(),
                version: None,
            },
            Event::PeerInfoResult {
                id: SessionId(6),
                call: "OE5DXL".into(),
                outcome: PeerInfoOutcome::Merged {
                    entry: "OE5DXL".into(),
                    created: true,
                    changed: vec!["name".into()],
                },
            },
            Event::PeerInfoResult {
                id: SessionId(6),
                call: "OE5DXL".into(),
                outcome: PeerInfoOutcome::Failed {
                    message: "x".into(),
                },
            },
        ];
        for e in events {
            let j = serde_json::to_string(&e).unwrap();
            assert!(j.starts_with("{\"type\":"), "{j}");
            let back: Event = serde_json::from_str(&j).unwrap();
            assert_eq!(back, e);
        }
        // Form für die Oberfläche: wie `Busy`/`Error` extern getaggt.
        let j = serde_json::to_string(&Event::Port {
            id: PortId(2),
            status: PortStatus::Reconnecting("x".into()),
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"Port","id":2,"status":{"Reconnecting":"x"}}"#);
        // Gerätemeldung: leere Felder als null (Oberfläche: `DeviceReport`).
        let j = serde_json::to_string(&Event::PortDevice {
            id: PortId(3),
            device: hamterm_transport::DeviceReport {
                model: Some("TH-D75".into()),
                tnc_on: Some(false),
                ..Default::default()
            },
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PortDevice","id":3,"device":{"model":"TH-D75","firmware":null,"radio_baud":null,"band":null,"busy":null,"tnc_on":false}}"#
        );
        let j = serde_json::to_string(&Event::PortAudio {
            id: PortId(3),
            level_dbfs: -12.5,
            dcd: true,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PortAudio","id":3,"level_dbfs":-12.5,"dcd":true}"#
        );
        let j = serde_json::to_string(&Event::PortTransmit {
            id: PortId(3),
            on: true,
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"PortTransmit","id":3,"on":true}"#);
        let j = serde_json::to_string(&Event::PortExtModem {
            id: PortId(3),
            state: ExtModemPortState {
                remote: Some("N1CALL".into()),
                bandwidth: Some(500),
                busy: true,
                buffer: 12,
            },
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PortExtModem","id":3,"state":{"remote":"N1CALL","bandwidth":500,"busy":true,"buffer":12}}"#
        );
        let j = serde_json::to_string(&Event::PeerTxDelay {
            port: PortId(3),
            call: "OE2XZR-8".into(),
            ms: 280,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PeerTxDelay","port":3,"call":"OE2XZR-8","ms":280}"#
        );
        let j = serde_json::to_string(&Event::PeerSignal {
            port: PortId(3),
            call: "OE2XZR-8".into(),
            quality: 92,
            level_dbfs: -12.5,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PeerSignal","port":3,"call":"OE2XZR-8","quality":92,"level_dbfs":-12.5}"#
        );
        let j = serde_json::to_string(&Event::PortBadFrames {
            id: PortId(3),
            count: 2,
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"PortBadFrames","id":3,"count":2}"#);
        let j = serde_json::to_string(&Event::PortFx25 {
            id: PortId(3),
            frames: 4,
            rescued: 1,
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"PortFx25","id":3,"frames":4,"rescued":1}"#);
        let j = serde_json::to_string(&Event::Monitor(MonitorEntry::frame(
            5,
            PortId(1),
            Dir::Tx,
            &f,
            vec![],
        )))
        .unwrap();
        assert!(j.contains("\"type\":\"Monitor\""));
        assert!(j.contains("\"kind\":\"SABM\""));
        let j = serde_json::to_string(&Event::Greeting {
            id: SessionId(5),
            text: "x".into(),
            send: 7,
            reply: false,
        })
        .unwrap();
        assert_eq!(j, r#"{"type":"Greeting","id":5,"text":"x","send":7}"#);
        let j = serde_json::to_string(&Event::PeerInfoResult {
            id: SessionId(6),
            call: "OE5DXL".into(),
            outcome: PeerInfoOutcome::NoAnswer,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"PeerInfoResult","id":6,"call":"OE5DXL","outcome":{"kind":"NoAnswer"}}"#
        );
        let j = serde_json::to_string(&Event::LoginAnswered {
            id: SessionId(7),
            call: "OE2XZR-8".into(),
            sysop: false,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"LoginAnswered","id":7,"call":"OE2XZR-8","sysop":false}"#
        );
        let j = serde_json::to_string(&Event::LoginFailed {
            id: SessionId(7),
            call: "OE2XZR-8".into(),
            sysop: true,
            reason: "x".into(),
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"LoginFailed","id":7,"call":"OE2XZR-8","sysop":true,"reason":"x"}"#
        );
        let j = serde_json::to_string(&Event::Compression {
            id: SessionId(8),
            on: true,
            by_peer: false,
        })
        .unwrap();
        assert_eq!(
            j,
            r#"{"type":"Compression","id":8,"on":true,"by_peer":false}"#
        );
        let t = Event::Transfer {
            id: SessionId(9),
            transfer: TransferInfo {
                protocol: TransferProtocol::AutoBin,
                direction: TransferDirection::Tx,
                name: "a.zip".into(),
                path: "C:/x/a".into(),
                size: 10,
                done: 4,
                state: TransferState::Running,
                crc_ok: Some(true),
                message: Some("m".into()),
                resumable: false,
                incomplete: None,
            },
        };
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(
            j,
            r#"{"type":"Transfer","id":9,"transfer":{"protocol":"autobin","direction":"tx","name":"a.zip","path":"C:/x/a","size":10,"done":4,"state":"running","crc_ok":true,"message":"m","resumable":false}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), t);
        let t = Event::SevenPlus {
            id: SessionId(4),
            info: SevenPlusInfo {
                name: "MULTI.BIN".into(),
                part: 2,
                parts: 2,
                have: 2,
                complete: true,
                path: Some("C:/dl/multi.bin".into()),
                message: None,
            },
        };
        let j = serde_json::to_string(&t).unwrap();
        assert_eq!(
            j,
            r#"{"type":"SevenPlus","id":4,"info":{"name":"MULTI.BIN","part":2,"parts":2,"have":2,"complete":true,"path":"C:/dl/multi.bin","message":null}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), t);
        let j = serde_json::to_string(&PeerInfoOutcome::Empty).unwrap();
        assert_eq!(j, r#"{"kind":"Empty"}"#);
        let h = Event::Hamterm {
            id: SessionId(3),
            info: HamtermInfo {
                state: HamtermState::Active,
                protocol: 2,
                peer_version: Some("0.6.0".into()),
                peer_caps: "H".into(),
                reason: None,
                stats: HamtermStats {
                    blocks_tx: 1,
                    wire_tx: 9,
                    payload_tx: 3,
                    chat_raw_tx: 5,
                    chat_sent_tx: 3,
                    ..Default::default()
                },
                dict: Some(1),
                security: None,
                authenticating: false,
                no_signature: false,
                plaintext_locked: false,
            },
        };
        let j = serde_json::to_string(&h).unwrap();
        assert_eq!(
            j,
            r#"{"type":"Hamterm","id":3,"info":{"state":"active","protocol":2,"peer_version":"0.6.0","peer_caps":"H","reason":null,"stats":{"blocks_tx":1,"blocks_rx":0,"payload_tx":3,"payload_rx":0,"wire_tx":9,"wire_rx":0,"chat_raw_tx":5,"chat_sent_tx":3,"chat_raw_rx":0,"chat_sent_rx":0},"dict":1}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), h);
        // Ab Version 3: Sicherheit, Systemzeilen; ältere Ereignisse bleiben lesbar.
        let Event::Hamterm { info, .. } = &h else {
            unreachable!()
        };
        let mut info = info.clone();
        info.protocol = 3;
        info.no_signature = true;
        info.security = Some(Box::new(SecurityInfo {
            peer_call: "OE5DXL".into(),
            peer_fingerprint: "a1b2 c3d4 e5f6 0718".into(),
            peer_pubkey: "ab".repeat(32),
            trust: TrustLevel::Unconfirmed,
            check_code: "1234".into(),
            tag_failures: 2,
            encryption: None,
            enc_pending: None,
            enc_request: None,
            keychange: false,
            new_key: true,
            other_keys: false,
            call_mismatch: false,
        }));
        let h3 = Event::Hamterm {
            id: SessionId(3),
            info,
        };
        let j = serde_json::to_string(&h3).unwrap();
        assert!(
            j.contains(r#""security":{"peer_call":"OE5DXL","peer_fingerprint":"a1b2 c3d4 e5f6 0718","peer_pubkey":"abababababababababababababababababababababababababababababababab","trust":"unconfirmed","check_code":"1234","tag_failures":2,"encryption":null,"keychange":false,"new_key":true,"other_keys":false},"no_signature":true"#),
            "{j}"
        );
        assert!(!j.contains("authenticating"));
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), h3);
        // Fremdes Grundrufzeichen: Merker im JSON (sonst weggelassen).
        let mut h4 = h3.clone();
        if let Event::Hamterm { info, .. } = &mut h4 {
            if let Some(sec) = info.security.as_mut() {
                sec.call_mismatch = true;
            }
        }
        let j = serde_json::to_string(&h4).unwrap();
        assert!(
            j.contains(r#""other_keys":false,"call_mismatch":true}"#),
            "{j}"
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), h4);
        let n = Event::HamtermNote {
            id: SessionId(3),
            note: HamtermNote::BlocksMissing { count: 2 },
        };
        let j = serde_json::to_string(&n).unwrap();
        assert_eq!(
            j,
            r#"{"type":"HamtermNote","id":3,"note":{"kind":"BlocksMissing","count":2}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), n);
        // Verschlüsselung: Schlüssel je Block, Anfrage, Sperre (Task 7).
        let g = EncryptionInfo {
            method: EncMethod::Group,
            group: Some("Notfunk".into()),
            group_id: Some("0a0b0c0d".into()),
        };
        let d = Event::SessionData {
            id: SessionId(3),
            text: "x".into(),
            unverified: false,
            encryption: Some(g.clone()),
            unencrypted: false,
        };
        let j = serde_json::to_string(&d).unwrap();
        assert_eq!(
            j,
            r#"{"type":"SessionData","id":3,"text":"x","encryption":{"method":"group","group":"Notfunk","group_id":"0a0b0c0d"}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&j).unwrap(), d);
        let d = Event::SessionData {
            id: SessionId(3),
            text: "x".into(),
            unverified: false,
            encryption: None,
            unencrypted: true,
        };
        let j = serde_json::to_string(&d).unwrap();
        assert_eq!(
            j,
            r#"{"type":"SessionData","id":3,"text":"x","unencrypted":true}"#
        );
        let n = Event::HamtermNote {
            id: SessionId(3),
            note: HamtermNote::EncOn {
                by: "OE2WAO".into(),
                encryption: EncryptionInfo {
                    method: EncMethod::Station,
                    group: None,
                    group_id: None,
                },
            },
        };
        let j = serde_json::to_string(&n).unwrap();
        assert_eq!(
            j,
            r#"{"type":"HamtermNote","id":3,"note":{"kind":"EncOn","by":"OE2WAO","encryption":{"method":"station"}}}"#
        );
        let n = HamtermNote::EncRefused { reason: 5 };
        assert_eq!(
            serde_json::to_string(&n).unwrap(),
            r#"{"kind":"EncRefused","reason":5}"#
        );
    }
}
