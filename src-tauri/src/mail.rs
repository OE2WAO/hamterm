//! Mail-Brücke: Tauri-Befehle des Mail-Bereichs und der Abgleich-Läufer.
//!
//! Der Läufer ist ein eigener Thread: er wartet auf einen Weckruf („Jetzt
//! abgleichen“, neue Mail im Postausgang) oder prüft alle 30 s, ob das
//! Intervall fällig ist. Nur er gleicht ab; zusätzlich sperrt `begin_sync`
//! gegen ein Einspielen und gegen „Verbindung prüfen“. Netzwerkzugriffe der
//! Befehle (Artikeltext, Rubrikenliste, ältere Artikel) laufen über eine
//! eigene, kurzlebige Datenbank-Verbindung, nie unter der Sperre der
//! Befehls-Verbindung. Das Passwort gelangt nie in Protokoll oder Ereignis.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use hamterm_app::diagnostics::TARGET_APP;
use hamterm_app::login::LoginMethod;
use hamterm_app::mail::crypt::OpenError;
use hamterm_app::mail::radio::engine_link::{ensure_route_contacts, EngineLink};
use hamterm_app::mail::radio::link::{BoxLink, RadioError};
use hamterm_app::mail::radio::route::{parse_route, RadioRoute};
use hamterm_app::mail::radio::run::{
    run_radio_sync_gated, RadioOptions, RadioScope, StationAnswers,
};
use hamterm_app::mail::secure::{self, Blocked, Decrypted, PersonTarget};
use hamterm_app::mail::sevenplus as outgoing7;
use hamterm_app::mail::sync::{self, MailAccount, SyncPhase, SyncProgress, SyncReport, SyncRoute};
use hamterm_app::settings::{MailSettings, Settings};
use hamterm_app::store::drafts::{DraftData, MSG_DRAFT_NOT_FOUND};
use hamterm_app::store::mail::{
    MailAccount as StoreAccount, MailCounts, MailFolder, MailGap, MailGroup, MailMessage,
};
use hamterm_app::store::stations::{Station, StationKind};
use hamterm_app::store::{StationLogin, Store};
use hamterm_app::transfer::sevenplus_set::SevenPlusInfo;
use hamterm_app::vault::{SecretKind, Vault};
use hamterm_app::Credentials;
use hamterm_transport::PortId;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use zeroize::Zeroizing;

use crate::commands::{db_call, db_unavailable, lock_vault, AppState, VaultCredentials, DB_FILE};

/// Name des Tauri-Ereignisses mit [`MailStatus`].
pub const MAIL_EVENT: &str = "mail";
/// Ereignis mit den ganzen Einstellungen, wenn das Backend sie selbst
/// geändert hat (Weg-Knöpfe); die Oberfläche übernimmt sie (`loadSettings`).
pub const SETTINGS_EVENT: &str = "settings";

/// Abstand der Intervall-Prüfung im Läufer.
const TICK: Duration = Duration::from_secs(30);
/// Erste Prüfung nach dem Start (Fenster und Tresor-Vorladen zuerst).
const START_DELAY: Duration = Duration::from_secs(10);
/// Fortschritt höchstens so oft als Ereignis (die Liste lädt jedes Mal neu).
const PROGRESS_EVERY: Duration = Duration::from_millis(700);
/// Höchstzahl Einträge einer Liste.
const LIST_LIMIT: usize = 5000;
/// Betreff: Pflicht, höchstens so viele Zeichen (Spec 5).
const SUBJECT_MAX: usize = 80;
/// Text einer neuen Mail: höchstens so viele Bytes.
const BODY_MAX: usize = 1024 * 1024;
/// Anhänge einer Mail zusammen höchstens so viele Bytes (vor base64).
pub const ATTACH_MAX: u64 = 1024 * 1024;
/// Anhänge nur an persönliche Mails (Rubriken: Verhalten der Box ungeprüft).
pub const MSG_ATTACH_PERSONAL: &str =
    "Anhänge gehen vorerst nur an persönliche Mails (Rufzeichen), nicht an Rubriken";
/// Höchstalter beim Abonnieren: Grenzen in Tagen.
const MAX_AGE_RANGE: (u32, u32) = (1, 3650);

pub const MSG_NO_HOST: &str = "Mail ist aus – bitte in den Einstellungen einen Host eintragen";
pub const MSG_TCP_OFF: &str = "TCP-Weg ist aus oder nicht eingerichtet";
pub const MSG_RADIO_OFF: &str = "Funkweg ist aus oder nicht eingerichtet";
pub const MSG_RADIO_ABORTED: &str = "Funk-Abgleich abgebrochen";
pub const MSG_MAIL_OFF: &str = "Mail ist aus – bitte TCP oder Funk einrichten";
pub const MSG_NO_PASSWORD: &str = "Kein Mail-Passwort hinterlegt";
pub const MSG_RESTORING: &str = "Einspielen läuft – Mail-Abgleich übersprungen";
pub const MSG_SYNC_RUNNING: &str = "Mail-Abgleich läuft – bitte gleich noch einmal versuchen";
pub const MSG_OUTBOX_BUSY: &str = "Abgleich läuft – bitte gleich erneut versuchen";
pub const MSG_NOT_IN_OUTBOX: &str = "Mail ist nicht mehr im Postausgang (bereits gesendet?)";
pub const MSG_NOT_FOUND: &str = "Mail nicht gefunden";
pub const MSG_WINLINK_NOT_EDITABLE: &str =
    "Winlink-Postausgang kann nicht bearbeitet werden – löschen und neu schreiben";
pub const MSG_RESTORE_WHILE_SYNC: &str =
    "Mail-Abgleich läuft – bitte nach dem Abgleich erneut einspielen";
pub const MSG_RESTORING_NET: &str = "Einspielen läuft – bitte danach erneut versuchen";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

// ------------------------------------------------------------ Zustand

/// Zustand eines Wegs (TCP oder Funk) für die Weg-Knöpfe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteState {
    /// Ein, zuletzt nicht benutzt (bzw. nicht eingerichtet/aus: siehe Felder).
    #[default]
    Idle,
    /// Letzter erfolgreicher Abgleich lief über diesen Weg.
    Active,
    /// Abgleich läuft gerade über diesen Weg.
    Running,
    /// Letzter Versuch dieses Wegs mit Fehlern.
    Failed,
}

/// Weg-Knopf: eingerichtet, ein, Zustand, Grund (bei `failed`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RouteStatus {
    pub configured: bool,
    pub enabled: bool,
    pub state: RouteState,
    /// Erster Fehlertext des letzten Versuchs (nur bei `failed`).
    pub detail: Option<String>,
}

/// Zustand für Oberfläche und Ereignis `mail`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct MailStatus {
    /// Eigenes Grundrufzeichen, dessen Stand das ist.
    pub call: String,
    /// Ein Abgleich dieses Rufzeichens läuft.
    pub running: bool,
    /// Ende des letzten Abgleichs ohne Fehler (in der Datenbank gemerkt,
    /// also auch über einen Neustart hinweg).
    pub last_ok_ms: Option<i64>,
    /// Ergebnis des letzten Abgleichs (auch mit Fehlern).
    pub last_report: Option<SyncReport>,
    pub counts: MailCounts,
    /// TCP-Weg bereit (ein und Host eingetragen). Veraltet: `tcp` nutzen.
    pub enabled: bool,
    /// Mail-Passwort (TCP) im Tresor hinterlegt.
    pub has_password: bool,
    /// Warum zuletzt nicht abgeglichen wurde (kein Passwort, Schlüsselbund
    /// gesperrt, Einspielen …); `None` nach einem Abgleich.
    pub note: Option<String>,
    /// Fortschritt des laufenden Abgleichs.
    pub progress: Option<SyncProgress>,
    /// Voraussichtlicher Beginn des nächsten Abgleichs nach Intervall; fehlt
    /// während eines Abgleichs, bei Intervall 0, ohne Mail oder Passwort.
    pub next_ms: Option<i64>,
    /// Weg-Knopf TCP.
    pub tcp: RouteStatus,
    /// Weg-Knopf Funk.
    pub radio: RouteStatus,
    /// Sitzung (Engine) des laufenden Funk-Abgleichs; die Oberfläche
    /// öffnet bzw. beschriftet damit den Tab „Mail · <Box>“.
    pub radio_session: Option<u64>,
    /// Box-Rufzeichen des Funkwegs (leer = nicht eingerichtet).
    pub radio_box: String,
}

/// Art eines Weckrufs; der stärkere gewinnt (`Route` > `Button` > `Soft`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeKind {
    /// Neue Mail im Postausgang, neues Abo: TCP sofort, Funk nur nach Intervall.
    Soft,
    /// Knopf „Abgleichen“: automatische Wahl ohne Wartezeit (auch für Funk).
    Button,
    /// „Jetzt holen“ (Inhalt, Lücke): nur Angefordertes über Funk.
    Fetch,
    /// „Jetzt über …“: nur dieser Weg.
    Route(SyncRoute),
}

impl WakeKind {
    fn rank(self) -> u8 {
        match self {
            WakeKind::Soft => 0,
            WakeKind::Fetch => 1,
            WakeKind::Button => 2,
            WakeKind::Route(_) => 3,
        }
    }
}

/// Zustand des Abgleichs eines eigenen Rufzeichens.
#[derive(Default)]
struct Inner {
    wake: Option<WakeKind>,
    /// Letzter Versuch über TCP.
    last_attempt_ms: Option<i64>,
    /// Letzter Versuch über Funk.
    last_radio_ms: Option<i64>,
    /// TCP war nicht nutzbar, Funk aber noch nicht fällig: Funk läuft, sobald
    /// sein Intervall abgelaufen ist.
    radio_owed: bool,
    last_ok_ms: Option<i64>,
    last_report: Option<SyncReport>,
    note: Option<String>,
    /// „wartet auf Port …“, solange ein anderes Rufzeichen denselben
    /// Funk-Port nutzt; gelöscht, sobald dieses Rufzeichen dran ist.
    waiting: Option<String>,
    progress: Option<SyncProgress>,
    /// Zuletzt erfolgreich gelesener Stand „Passwort hinterlegt“; ein
    /// belegter oder gesperrter Tresor ändert ihn nicht.
    has_password: bool,
    /// Weg des laufenden Abgleichs.
    current: Option<SyncRoute>,
    /// Weg des letzten fehlerfreien Abgleichs.
    active: Option<SyncRoute>,
    /// Erster Fehler des letzten Versuchs je Weg.
    tcp_error: Option<String>,
    radio_error: Option<String>,
    /// Sitzung des laufenden Funk-Abgleichs.
    radio_session: Option<u64>,
    /// „Abbrechen“ des Funk-Abgleichs dieses Rufzeichens.
    abort: Arc<AtomicBool>,
}

/// Zustand aller Rufzeichen (Schlüssel: Grundrufzeichen) und des Läufers.
#[derive(Default)]
struct Calls {
    map: HashMap<String, Inner>,
    stop: bool,
    /// Einstellungen geändert: neu planen (ohne Weckruf).
    nudge: bool,
    /// Start des Läufers (erster Abgleich nach [`START_DELAY`]).
    started_ms: Option<i64>,
    /// Rufzeichen, das der Läufer gerade abarbeitet.
    turn: Option<String>,
}

impl Calls {
    /// Zustand von `call` (angelegt, falls noch keiner da ist).
    fn of(&mut self, call: &str) -> &mut Inner {
        self.map.entry(call_without_ssid(call)).or_default()
    }
}

/// Gemeinsamer Zustand von Läufer und Befehlen.
#[derive(Default)]
pub struct MailShared {
    inner: Mutex<Calls>,
    cv: Condvar,
    /// Abgleich oder Anmeldeprüfung läuft (siehe [`begin_sync`]); der Läufer
    /// gleicht die Rufzeichen nacheinander ab, also nie zwei zugleich.
    pub(crate) running: AtomicBool,
    /// Ein Funk-Abgleich läuft; nur unter der Sperre `sending_id` geändert
    /// (siehe [`outbox_guard`]).
    radio_run: AtomicBool,
    /// Mail, die der Funk-Abgleich gerade sendet (nur sie ist gesperrt).
    sending_id: Mutex<Option<i64>>,
    /// Zuletzt gemeldeter Stand unzugeordneter Spiegel-Zeilen (siehe
    /// [`assign_mail_rows_noted`]).
    rows_noted: Mutex<Option<String>>,
    /// Winlink-Abgleiche (eigene Sperre je Rufzeichen, unabhängig vom
    /// PR-Box-Abgleich).
    pub(crate) winlink: crate::winlink::WinlinkShared,
    /// Funk-Belegung je Rufzeichen und Port (PR-Box-Funkabruf und Winlink
    /// über Packet oder Funkmodem laufen nie gleichzeitig mit demselben
    /// Rufzeichen auf demselben Port).
    pub(crate) radio_claims: RadioClaims,
}

/// Wer ein Rufzeichen auf einem Port gerade für Funk belegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioUser {
    /// PR-Box-Abruf über Funk.
    PrBox,
    /// Winlink über ein Packet-Gateway.
    WinlinkPacket,
    /// Winlink über ein Funkmodem (ARDOP, VARA).
    WinlinkModem,
}

impl RadioUser {
    fn label(self) -> &'static str {
        match self {
            RadioUser::PrBox => "PR-Box-Abruf über Funk",
            RadioUser::WinlinkPacket => "Winlink über Packet",
            RadioUser::WinlinkModem => "Winlink über Funkmodem",
        }
    }
}

/// Belegungen (Grundrufzeichen der AX.25-Quelle, Port) → Nutzer.
#[derive(Default)]
pub struct RadioClaims {
    held: Mutex<HashMap<(String, u32), RadioUser>>,
}

/// Belegung von Rufzeichen und Port; beim Verlassen frei (auch bei Panik).
pub struct RadioClaim<'a> {
    claims: &'a RadioClaims,
    key: (String, u32),
}

impl Drop for RadioClaim<'_> {
    fn drop(&mut self) {
        self.claims
            .held
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.key);
    }
}

impl RadioClaims {
    /// Belegt `call` (SSID egal) auf `port` für `user`. Ist beides schon
    /// belegt: `Err` mit dem bisherigen Nutzer (kein zweiter Aufbau).
    pub fn claim(
        &self,
        call: &str,
        port: PortId,
        user: RadioUser,
    ) -> Result<RadioClaim<'_>, RadioUser> {
        let key = (call_without_ssid(call), port.0);
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(other) = held.get(&key) {
            return Err(*other);
        }
        held.insert(key.clone(), user);
        Ok(RadioClaim { claims: self, key })
    }
}

/// Hinweis, wenn `call` auf `port` schon von `other` belegt ist.
pub fn radio_busy_text(settings: &Settings, call: &str, port: PortId, other: RadioUser) -> String {
    format!(
        "Port {} ist belegt: {} von {} läuft – bitte gleich noch einmal versuchen",
        port_label(settings, port),
        other.label(),
        call_without_ssid(call)
    )
}

/// Ergebnis des Wartens im Läufer.
#[derive(Debug, PartialEq, Eq)]
pub enum Wake {
    Stop,
    /// Weckrufe je Grundrufzeichen (nach Rufzeichen sortiert); leer, wenn
    /// nur neu geplant werden soll (geänderte Einstellungen).
    Woken(Vec<(String, WakeKind)>),
    Timeout,
}

/// Zeitpunkte für die Wegplanung.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Times {
    pub last_tcp_ms: Option<i64>,
    pub last_radio_ms: Option<i64>,
    pub started_ms: Option<i64>,
    pub radio_owed: bool,
}

impl MailShared {
    fn inner(&self) -> std::sync::MutexGuard<'_, Calls> {
        // Vergiftet nur durch Panik in einem kurzen Abschnitt: weiterarbeiten.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Sperre der gerade gesendeten Mail (kurz halten).
    fn sending(&self) -> std::sync::MutexGuard<'_, Option<i64>> {
        self.sending_id.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Weckruf für das eigene Rufzeichen `call`; je Rufzeichen gewinnt der
    /// stärkere.
    fn wake_with(&self, call: &str, kind: WakeKind) {
        tracing::debug!(target: TARGET_APP, "Mail-Weckruf {kind:?} für {call}");
        {
            let mut g = self.inner();
            let c = g.of(call);
            c.wake = Some(match c.wake {
                Some(old) if old.rank() > kind.rank() => old,
                _ => kind,
            });
        }
        self.cv.notify_all();
    }

    /// Weckruf von Hand (Knopf, „Jetzt holen“ …): ist gerade ein anderes
    /// Rufzeichen dran, bekommt `call` im selben Schritt die Notiz „wartet …“
    /// (über denselben Funk-Port mit Port, sonst allgemein). `true`, wenn
    /// sich die Notiz geändert hat (dann Stand von `call` melden).
    pub fn wake_noting(&self, settings: &Settings, call: &str, kind: WakeKind) -> bool {
        let base = call_without_ssid(call);
        let changed = {
            let mut g = self.inner();
            let note = match g.turn.clone() {
                Some(running) if running != base => {
                    let running_radio = g.of(&running).current == Some(SyncRoute::Radio);
                    let port = |c: &str| {
                        settings
                            .mail_of(c)
                            .filter(|m| m.radio_ready())
                            .map(|m| PortId(m.radio.port))
                    };
                    Some(match (port(&running), port(&base)) {
                        (Some(a), Some(b)) if running_radio && a == b => {
                            waiting_note(settings, a, &running)
                        }
                        _ => format!("wartet ({running} gleicht ab)"),
                    })
                }
                _ => None,
            };
            let c = g.of(&base);
            c.wake = Some(match c.wake {
                Some(old) if old.rank() > kind.rank() => old,
                _ => kind,
            });
            match note {
                Some(n) if c.waiting.as_ref() != Some(&n) => {
                    c.waiting = Some(n);
                    true
                }
                _ => false,
            }
        };
        tracing::debug!(target: TARGET_APP, "Mail-Weckruf {kind:?} für {base}");
        self.cv.notify_all();
        changed
    }

    /// Löscht „wartet …“ bei Rufzeichen, die in diesem Durchgang nicht
    /// eingeplant sind (z. B. abgelehnter Weckruf); liefert die geänderten.
    pub fn clear_stale_waiting(&self, queue: &[Due]) -> Vec<String> {
        let mut g = self.inner();
        let mut changed: Vec<String> = g
            .map
            .iter_mut()
            .filter(|(k, c)| c.waiting.is_some() && !queue.iter().any(|d| d.call == **k))
            .map(|(k, c)| {
                c.waiting = None;
                k.clone()
            })
            .collect();
        changed.sort();
        changed
    }

    /// Weckt den Läufer: Knopf „Abgleichen“ (automatische Wahl, ohne Wartezeit).
    /// Befehle nehmen [`MailShared::wake_noting`].
    #[cfg(test)]
    pub fn wake(&self, call: &str) {
        self.wake_with(call, WakeKind::Button);
    }

    /// Weckt den Läufer nach neuer Mail oder neuem Abo (TCP sofort, Funk nach Intervall).
    pub fn wake_soft(&self, call: &str) {
        self.wake_with(call, WakeKind::Soft);
    }

    /// Weckt den Läufer für genau diesen Weg.
    pub fn wake_route(&self, call: &str, route: SyncRoute) {
        self.wake_with(call, WakeKind::Route(route));
    }

    /// Weckt den Läufer, um nur Angefordertes über Funk zu holen.
    /// Befehle nehmen [`MailShared::wake_noting`].
    #[cfg(test)]
    pub fn wake_fetch(&self, call: &str) {
        self.wake_with(call, WakeKind::Fetch);
    }

    /// Läufer neu planen lassen (geänderte Einstellungen), ohne Weckruf:
    /// fällig ist nur, was nach Intervall fällig ist.
    pub fn nudge(&self) {
        self.inner().nudge = true;
        self.cv.notify_all();
    }

    /// Bricht den laufenden Funk-Abgleich von `call` ab (an der Box `Q`,
    /// dann trennen); andere Rufzeichen laufen weiter.
    pub fn abort_radio(&self, call: &str) {
        self.inner().of(call).abort.store(true, Ordering::SeqCst);
    }

    /// Abbruch-Kennzeichen von `call` (für Leitung und Funk-Lauf).
    fn abort_flag(&self, call: &str) -> Arc<AtomicBool> {
        self.inner().of(call).abort.clone()
    }

    /// Abbruch von `call` oder Programmende verlangt (dann kein Funk-Lauf mehr).
    fn abort_requested(&self, call: &str) -> bool {
        let mut g = self.inner();
        g.stop || g.of(call).abort.load(Ordering::SeqCst)
    }

    /// Bevor der Läufer `call` abarbeitet: alten Abbruch vergessen (außer
    /// beim Programmende). Danach verlangte Abbrüche gelten bis zum nächsten
    /// Durchgang, auch wenn sie zwischen TCP- und Funk-Teil kommen. Liefert
    /// (und verbraucht) einen Weckruf, der für `call` vor seinem Durchgang
    /// kam: der Durchgang erledigt ihn, kein zweiter in der nächsten Runde.
    fn begin_round(&self, call: &str) -> Option<WakeKind> {
        let mut g = self.inner();
        g.turn = Some(call_without_ssid(call));
        let stop = g.stop;
        let c = g.of(call);
        if !stop {
            c.abort.store(false, Ordering::SeqCst);
        }
        c.wake.take()
    }

    /// Ende des Durchgangs eines Rufzeichens.
    fn end_round(&self) {
        self.inner().turn = None;
    }

    /// Läuft gerade ein Abgleich von `call` (oder ist es im Läufer dran)?
    pub fn call_busy(&self, call: &str) -> bool {
        let base = call_without_ssid(call);
        let mut g = self.inner();
        g.turn.as_deref() == Some(base.as_str()) || g.of(call).current.is_some()
    }

    fn stopped(&self) -> bool {
        self.inner().stop
    }

    /// Beendet den Läufer (Programmende); ein laufender Abgleich endet von
    /// selbst, ein Funk-Abgleich wird abgebrochen.
    pub fn stop(&self) {
        {
            let mut g = self.inner();
            g.stop = true;
            for c in g.map.values() {
                c.abort.store(true, Ordering::SeqCst);
            }
        }
        self.cv.notify_all();
    }

    /// Wartet höchstens `timeout` auf Weckruf, Neuplanung oder Ende; liefert
    /// alle Weckrufe (und löscht sie).
    pub fn wait(&self, timeout: Duration) -> Wake {
        let g = self.inner();
        let (mut g, _) = self
            .cv
            .wait_timeout_while(g, timeout, |i| {
                !i.stop && !i.nudge && i.map.values().all(|c| c.wake.is_none())
            })
            .unwrap_or_else(|e| e.into_inner());
        if g.stop {
            return Wake::Stop;
        }
        let nudge = std::mem::take(&mut g.nudge);
        let mut wakes: Vec<(String, WakeKind)> = g
            .map
            .iter_mut()
            .filter_map(|(k, c)| c.wake.take().map(|w| (k.clone(), w)))
            .collect();
        wakes.sort_by(|a, b| a.0.cmp(&b.0));
        if wakes.is_empty() && !nudge {
            Wake::Timeout
        } else {
            Wake::Woken(wakes)
        }
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    #[cfg(test)]
    fn last_attempt_ms(&self) -> Option<i64> {
        self.inner().of("OE2WAO").last_attempt_ms
    }

    fn times(&self, call: &str) -> Times {
        let mut g = self.inner();
        let started_ms = g.started_ms;
        let c = g.of(call);
        Times {
            last_tcp_ms: c.last_attempt_ms,
            last_radio_ms: c.last_radio_ms,
            started_ms,
            radio_owed: c.radio_owed,
        }
    }

    /// Merkt den Start des Läufers (Grundlage für `next_ms` vor dem ersten Abgleich).
    pub fn set_started(&self, now_ms: i64) {
        self.inner().started_ms = Some(now_ms);
    }

    /// Setzt den Hinweis von `call`; `true`, wenn er sich geändert hat.
    fn set_note(&self, call: &str, note: Option<String>) -> bool {
        let mut g = self.inner();
        let c = g.of(call);
        let changed = c.note != note;
        c.note = note;
        changed
    }

    /// Setzt „wartet auf Port …“ von `call`; `true`, wenn geändert.
    fn set_waiting(&self, call: &str, waiting: Option<String>) -> bool {
        let mut g = self.inner();
        let c = g.of(call);
        let changed = c.waiting != waiting;
        c.waiting = waiting;
        changed
    }

    /// Verwirft den Zustand von Rufzeichen, die nicht mehr eingetragen sind.
    pub fn retain_calls(&self, settings: &Settings) {
        self.inner()
            .map
            .retain(|call, _| settings.call_entry(call).is_some());
    }

    #[cfg(test)]
    fn has_state(&self, call: &str) -> bool {
        self.inner().map.contains_key(&call_without_ssid(call))
    }
}

/// Sperre „Abgleich läuft“; wird beim Verlassen immer gelöst (auch bei Panik).
pub struct SyncGuard<'a>(&'a AtomicBool);

impl Drop for SyncGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Kennzeichen „Funk-Abgleich läuft“ (nach [`begin_sync`] setzen); beim
/// Verlassen gelöst, samt gesperrter Mail und Sitzung.
pub struct RadioRun<'a>(&'a MailShared, String);

impl<'a> RadioRun<'a> {
    pub fn begin(shared: &'a MailShared, call: &str) -> Self {
        let mut s = shared.sending();
        *s = None;
        shared.radio_run.store(true, Ordering::SeqCst);
        drop(s);
        RadioRun(shared, call.to_string())
    }
}

impl Drop for RadioRun<'_> {
    fn drop(&mut self) {
        {
            let mut s = self.0.sending();
            *s = None;
            self.0.radio_run.store(false, Ordering::SeqCst);
        }
        self.0.inner().of(&self.1).radio_session = None;
    }
}

/// Belegt die Abgleich-Sperre, wenn weder ein Abgleich noch ein Einspielen
/// läuft. Erst setzen, dann die Einspiel-Marke lesen (Gegenstück
/// [`mail_idle`]: erst Einspiel-Marke setzen, dann diese Sperre lesen); mit
/// `SeqCst` sieht so mindestens eine Seite die andere.
pub fn begin_sync<'a>(
    running: &'a AtomicBool,
    restoring: &AtomicBool,
) -> Result<SyncGuard<'a>, String> {
    if running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(MSG_SYNC_RUNNING.into());
    }
    let guard = SyncGuard(running);
    if restoring.load(Ordering::SeqCst) {
        return Err(MSG_RESTORING.into());
    }
    Ok(guard)
}

/// Für das Einspielen (nach dem Setzen der Einspiel-Marke): kein Abgleich aktiv.
pub fn mail_idle(shared: &MailShared) -> Result<(), String> {
    if shared.is_running() || shared.winlink.any_running() {
        Err(MSG_RESTORE_WHILE_SYNC.into())
    } else {
        Ok(())
    }
}

/// Fälligkeit nach Intervall: letzter Versuch + Intervall, ohne Versuch der
/// Start des Läufers + [`START_DELAY`]; `None` bei Intervall 0 oder ohne beides.
pub fn next_due_ms(
    last_attempt_ms: Option<i64>,
    started_ms: Option<i64>,
    interval_min: u32,
) -> Option<i64> {
    if interval_min == 0 {
        return None;
    }
    match last_attempt_ms {
        Some(last) => Some(last.saturating_add(i64::from(interval_min) * 60_000)),
        None => started_ms.map(|s| s.saturating_add(START_DELAY.as_millis() as i64)),
    }
}

/// Intervall (Minuten, 0 = aus) seit dem letzten Versuch abgelaufen; ohne
/// Versuch nach dem Start + [`START_DELAY`] (ohne Startzeit sofort).
pub(crate) fn is_due(
    now_ms: i64,
    last_ms: Option<i64>,
    started_ms: Option<i64>,
    interval_min: u32,
) -> bool {
    if interval_min == 0 {
        return false;
    }
    match last_ms {
        Some(last) => now_ms.saturating_sub(last) >= i64::from(interval_min) * 60_000,
        None => {
            started_ms.is_none_or(|s| now_ms >= s.saturating_add(START_DELAY.as_millis() as i64))
        }
    }
}

/// Funk-Intervall seit dem letzten Funk-Abgleich abgelaufen (0 = aus).
pub fn radio_due(now_ms: i64, last_radio_ms: Option<i64>, interval_min: u32) -> bool {
    is_due(now_ms, last_radio_ms, None, interval_min)
}

/// Was ein Durchgang tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunPlan {
    Tcp,
    Radio,
    /// Zuerst TCP; Funk, wenn TCP nicht erreichbar war (siehe [`radio_after_tcp`]).
    TcpThenRadio,
    /// Nur angeforderte Inhalte und Lücken über Funk ([`RadioScope::Fetch`]).
    RadioFetch,
}

/// Wegplanung (Spec §6). `forced`: „Jetzt über …“ → genau dieser Weg, falls
/// eingerichtet und ein. Sonst Intervall: Ist TCP ein, zuerst TCP (wenn
/// fällig; mit Funk als Rückfall), ist TCP aus, Funk im eigenen Intervall.
/// Den Knopf „Abgleichen“ (ohne Wartezeit) plant [`choose_plan`].
pub fn plan_run(
    now_ms: i64,
    forced: Option<SyncRoute>,
    settings: &MailSettings,
    last_tcp_ms: Option<i64>,
    last_radio_ms: Option<i64>,
    started_ms: Option<i64>,
) -> Option<RunPlan> {
    let tcp = settings.tcp_ready();
    let radio = settings.radio_ready();
    match forced {
        Some(SyncRoute::Tcp) => tcp.then_some(RunPlan::Tcp),
        Some(SyncRoute::Radio) => radio.then_some(RunPlan::Radio),
        None if tcp => is_due(now_ms, last_tcp_ms, started_ms, settings.interval_min)
            .then_some(tcp_plan(radio)),
        None => (radio
            && is_due(
                now_ms,
                last_radio_ms,
                started_ms,
                settings.radio.interval_min,
            ))
        .then_some(RunPlan::Radio),
    }
}

fn tcp_plan(radio: bool) -> RunPlan {
    if radio {
        RunPlan::TcpThenRadio
    } else {
        RunPlan::Tcp
    }
}

/// Plan je Weckruf: Knopf ohne Wartezeit, neue Mail mit TCP sofort, „Jetzt
/// über …“ nur dieser Weg; dazu ein nach TCP-Ausfall noch ausstehender
/// Funk-Abgleich, sobald fällig.
pub fn choose_plan(
    now_ms: i64,
    wake: Option<WakeKind>,
    settings: &MailSettings,
    t: &Times,
) -> Option<RunPlan> {
    let radio = settings.radio_ready();
    let tcp_now = || settings.tcp_ready().then(|| tcp_plan(radio));
    let auto = || {
        plan_run(
            now_ms,
            None,
            settings,
            t.last_tcp_ms,
            t.last_radio_ms,
            t.started_ms,
        )
    };
    let plan = match wake {
        Some(WakeKind::Route(r)) => {
            return plan_run(now_ms, Some(r), settings, None, None, None);
        }
        Some(WakeKind::Fetch) => return radio.then_some(RunPlan::RadioFetch),
        Some(WakeKind::Button) => tcp_now().or_else(|| radio.then_some(RunPlan::Radio)),
        Some(WakeKind::Soft) => tcp_now().or_else(auto),
        None => auto(),
    };
    // Ausstehender Funk-Lauf: mit TCP zuerst wieder TCP versuchen.
    plan.or_else(|| {
        (t.radio_owed && radio && radio_due(now_ms, t.last_radio_ms, settings.radio.interval_min))
            .then(|| tcp_now().unwrap_or(RunPlan::Radio))
    })
}

/// Ergebnis des TCP-Teils eines Durchgangs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TcpResult {
    /// Box erreicht (auch mit Anmelde- oder Protokollfehlern: kein Rückfall).
    Reached,
    /// Verbindungsaufbau gescheitert.
    Unreachable,
    /// Nicht versucht: kein Passwort oder Tresor nicht lesbar (kein Rückfall).
    Unusable,
    /// Nicht versucht: Abgleich läuft schon, Einspielen …
    Skipped,
}

/// Funk nach dem TCP-Teil: nur wenn der Verbindungsaufbau zur Box scheiterte
/// (Spec §6; fehlendes Passwort, gesperrter Tresor, Anmelde- oder
/// Protokollfehler lösen keinen Rückfall aus) und (außer beim Knopf) das
/// Funk-Intervall abgelaufen ist.
pub fn radio_after_tcp(
    tcp: TcpResult,
    button: bool,
    now_ms: i64,
    last_radio_ms: Option<i64>,
    radio_interval_min: u32,
) -> bool {
    tcp == TcpResult::Unreachable
        && (button || radio_due(now_ms, last_radio_ms, radio_interval_min))
}

/// Mail-Passwort aus dem Tresor (Schlüssel = effektiver Mail-Benutzer).
/// `Ok(None)`: keins hinterlegt; `Err`: Tresor nicht lesbar (z. B.
/// „Schlüsselbund gesperrt …“). Fragt nie nach dem Entsperren.
pub fn mail_password(
    call: &str,
    m: &MailSettings,
    creds: &dyn Credentials,
) -> Result<Option<Zeroizing<String>>, String> {
    let user = m.effective_user(call);
    if user.is_empty() {
        return Ok(None);
    }
    Ok(creds
        .secret(&user, SecretKind::Mail)?
        .filter(|p| !p.is_empty()))
}

fn route_status(
    route: SyncRoute,
    configured: bool,
    enabled: bool,
    g: &Inner,
    error: Option<&String>,
) -> RouteStatus {
    let state = if g.current == Some(route) {
        RouteState::Running
    } else if error.is_some() {
        RouteState::Failed
    } else if g.active == Some(route) {
        RouteState::Active
    } else {
        RouteState::Idle
    };
    RouteStatus {
        configured,
        enabled,
        state,
        detail: if state == RouteState::Failed {
            error.cloned()
        } else {
            None
        },
    }
}

/// Status für Oberfläche/Ereignis. Ohne Datenbank sind die Zähler leer.
pub fn build_status(
    shared: &MailShared,
    settings: &Settings,
    call: &str,
    creds: &dyn Credentials,
    store: Option<&Store>,
) -> MailStatus {
    let empty = MailSettings::default();
    let m = settings.mail_of(call).unwrap_or(&empty);
    let pw = mail_password(call, m, creds);
    let counts = store
        .and_then(|s| s.mail_of(call).counts().ok())
        .unwrap_or_default();
    let mut all = shared.inner();
    let started_ms = all.started_ms;
    let g = all.of(call);
    let vault_err = match pw {
        Ok(p) => {
            g.has_password = p.is_some();
            None
        }
        Err(e) => Some(e),
    };
    let has_password = g.has_password;
    if g.last_ok_ms.is_none() {
        // Nach dem Start: gemerkten Zeitpunkt aus der Datenbank übernehmen.
        g.last_ok_ms = store.and_then(|s| s.mail_of(call).last_sync().ok().flatten());
    }
    let running = g.current.is_some();
    let enabled = m.tcp_ready();
    let radio_next = if m.radio_ready() {
        next_due_ms(g.last_radio_ms, started_ms, m.radio.interval_min)
    } else {
        None
    };
    let next_ms = if running {
        None
    } else if enabled && has_password {
        next_due_ms(g.last_attempt_ms, started_ms, m.interval_min)
    } else {
        radio_next
    };
    let tcp = route_status(
        SyncRoute::Tcp,
        !m.host.trim().is_empty(),
        m.tcp_enabled,
        g,
        g.tcp_error.as_ref(),
    );
    let radio = route_status(
        SyncRoute::Radio,
        m.radio_configured(),
        m.radio.enabled,
        g,
        g.radio_error.as_ref(),
    );
    MailStatus {
        call: call_without_ssid(call),
        running,
        last_ok_ms: g.last_ok_ms,
        last_report: g.last_report.clone(),
        counts,
        enabled,
        has_password,
        // „wartet …“ gilt nur, solange gesetzt, und geht dann einer älteren
        // Notiz vor.
        note: vault_err
            .or_else(|| g.waiting.clone())
            .or_else(|| g.note.clone()),
        progress: if running { g.progress } else { None },
        next_ms,
        tcp,
        radio,
        radio_session: g.radio_session,
        radio_box: m.radio.box_call.trim().to_ascii_uppercase(),
    }
}

/// Eingaben für einen Abgleich (Läufer und Tests).
pub struct SyncCtx<'a> {
    pub shared: &'a MailShared,
    pub settings: &'a Settings,
    /// Eigenes Grundrufzeichen dieses Abgleichs (Spiegel, Benutzer, Absender,
    /// Box-Anmeldung).
    pub call: &'a str,
    /// Mail-Einstellungen von `call`.
    pub mail: &'a MailSettings,
    pub creds: &'a dyn Credentials,
    pub store: &'a Store,
    pub restoring: &'a AtomicBool,
    pub emit: &'a dyn Fn(MailStatus),
}

impl SyncCtx<'_> {
    fn status(&self) -> MailStatus {
        build_status(
            self.shared,
            self.settings,
            self.call,
            self.creds,
            Some(self.store),
        )
    }

    fn note(&self, reason: String) {
        note_and_emit(
            self.shared,
            self.settings,
            self.call,
            self.creds,
            Some(self.store),
            Some(reason),
            self.emit,
        );
    }
}

/// Fortschritt als Ereignis: die Liste der Oberfläche füllt sich schon
/// während des Abgleichs (höchstens alle [`PROGRESS_EVERY`]; Wechsel des
/// Schritts und Ende eines Schritts immer).
struct Progress<'a, 'b> {
    ctx: &'a SyncCtx<'b>,
    last: Cell<Option<(Instant, SyncPhase)>>,
}

impl<'a, 'b> Progress<'a, 'b> {
    fn new(ctx: &'a SyncCtx<'b>) -> Self {
        Progress {
            ctx,
            last: Cell::new(None),
        }
    }

    fn push(&self, p: SyncProgress) {
        self.ctx.shared.inner().of(self.ctx.call).progress = Some(p);
        let due = self
            .last
            .get()
            .is_none_or(|(t, ph)| ph != p.phase || t.elapsed() >= PROGRESS_EVERY);
        if due || p.done >= p.total {
            self.last.set(Some((Instant::now(), p.phase)));
            (self.ctx.emit)(self.ctx.status());
        }
    }
}

/// Ende eines Durchgangs über `route`: Bericht, Zustand des Wegs, ohne
/// Fehler „zuletzt erfolgreich“ (auch in der Datenbank, beim Rufzeichen `call`).
pub fn finish_run(
    shared: &MailShared,
    store: &Store,
    call: &str,
    route: SyncRoute,
    report: &SyncReport,
) {
    let mut all = shared.inner();
    let g = all.of(call);
    g.progress = None;
    g.current = None;
    let error = report.errors.first().cloned();
    if error.is_none() {
        g.last_ok_ms = Some(report.finished_ms);
        g.active = Some(route);
        if let Err(e) = store.mail_of(call).set_last_sync(report.finished_ms) {
            tracing::warn!(target: TARGET_APP, "Zeitpunkt des Mail-Abgleichs nicht gespeichert: {e}");
        }
    }
    match route {
        SyncRoute::Tcp => {
            g.tcp_error = error;
            if !report.tcp_unreachable {
                g.radio_owed = false;
            }
        }
        SyncRoute::Radio => g.radio_error = error,
    }
    g.last_report = Some(report.clone());
}

/// Ein Abgleich über TCP, blockierend. `Err` = nicht abgeglichen (Grund als
/// Text): Mail aus, kein Passwort, Tresor nicht lesbar, Abgleich läuft
/// schon, Einspielen läuft. Meldet `mail` zu Beginn und am Ende.
pub fn sync_once(ctx: &SyncCtx<'_>, now_ms: i64) -> Result<SyncReport, String> {
    assign_mail_rows_noted(ctx.store, ctx.settings, &ctx.shared.rows_noted);
    let acc = MailAccount::from_mail(ctx.call, ctx.mail).ok_or(MSG_NO_HOST)?;
    let pass = mail_password(ctx.call, ctx.mail, ctx.creds)?.ok_or(MSG_NO_PASSWORD)?;
    let report = {
        let _guard = begin_sync(&ctx.shared.running, ctx.restoring)?;
        {
            let mut all = ctx.shared.inner();
            let g = all.of(ctx.call);
            g.last_attempt_ms = Some(now_ms);
            g.note = None;
            g.progress = None;
            g.current = Some(SyncRoute::Tcp);
            // Weckrufe bis hierher erledigt dieser Durchgang.
            g.wake = None;
        }
        (ctx.emit)(ctx.status());
        let progress = Progress::new(ctx);
        let report = sync::run_sync_progress(&acc, &pass, ctx.store, now_ms, &|p| progress.push(p));
        finish_run(ctx.shared, ctx.store, ctx.call, SyncRoute::Tcp, &report);
        report
    };
    (ctx.emit)(ctx.status());
    Ok(report)
}

/// Aufbau der Leitung zur Box (Läufer: über die Engine; Tests: Nachbau).
/// Liefert die Leitung und die Sitzungsnummer für die Oberfläche.
/// `on_session` erfährt die Sitzung, sobald es sie gibt (vor dem Weg über
/// die Knoten).
pub type RadioConnect<'a> =
    dyn Fn(&RadioRoute, &AtomicBool, &dyn Fn(u64)) -> Result<Box<dyn BoxLink>, RadioError> + 'a;

/// Ein Abgleich über Funk, blockierend (Läufer-Thread, ohne Sperre von
/// Engine oder Einstellungen). Kein Mail-Passwort nötig: die Anmeldung an
/// der Box macht die Engine über den Box-Kontakt. `Err` = nicht versucht
/// (Funk aus, Weg ungültig, Abgleich läuft schon, Einspielen läuft, Abbruch
/// bzw. Programmende schon verlangt); Fehler auf dem Weg stehen im Bericht.
/// Das Abbruch-Flag setzt der Läufer vor jedem Durchgang zurück
/// ([`MailShared::begin_round`]); hier wird es nur gelesen, damit kein
/// Abbruch verloren geht.
pub fn radio_once(
    ctx: &SyncCtx<'_>,
    now_ms: i64,
    scope: RadioScope,
    connect: &RadioConnect<'_>,
) -> Result<SyncReport, String> {
    assign_mail_rows_noted(ctx.store, ctx.settings, &ctx.shared.rows_noted);
    let m = ctx.mail;
    if !m.radio_ready() {
        return Err(MSG_RADIO_OFF.into());
    }
    let route = parse_route(&m.radio.via, &m.radio.box_call)?;
    let report = {
        let _guard = begin_sync(&ctx.shared.running, ctx.restoring)?;
        if ctx.shared.abort_requested(ctx.call) {
            return Err(MSG_RADIO_ABORTED.into());
        }
        // Nie gleichzeitig mit Winlink über Packet desselben Rufzeichens
        // auf demselben Port (kein zweiter Verbindungsaufbau).
        let port = PortId(m.radio.port);
        let _claim = ctx
            .shared
            .radio_claims
            .claim(ctx.call, port, RadioUser::PrBox)
            .map_err(|other| radio_busy_text(ctx.settings, ctx.call, port, other))?;
        let _radio = RadioRun::begin(ctx.shared, ctx.call);
        {
            // Weckrufe bleiben stehen: was während des TCP-Teils kam, gilt
            // für den nächsten Durchgang.
            let mut all = ctx.shared.inner();
            let g = all.of(ctx.call);
            // Nur Holen ersetzt keinen Abgleich: Intervall und ausstehender
            // Funk-Lauf bleiben.
            if scope == RadioScope::Full {
                g.last_radio_ms = Some(now_ms);
                g.radio_owed = false;
            }
            g.note = None;
            g.progress = None;
            g.current = Some(SyncRoute::Radio);
        }
        (ctx.emit)(ctx.status());
        let started = Instant::now();
        let abort_flag = ctx.shared.abort_flag(ctx.call);
        let abort: &AtomicBool = &abort_flag;
        let on_session = |session: u64| {
            ctx.shared.inner().of(ctx.call).radio_session = Some(session);
            (ctx.emit)(ctx.status());
        };
        let mut report = match connect(&route, abort, &on_session) {
            Err(e) => SyncReport {
                route: SyncRoute::Radio,
                errors: vec![format!("Funk: {e}")],
                finished_ms: chrono::Utc::now().timestamp_millis(),
                ..SyncReport::default()
            },
            Ok(mut link) => {
                let opts = RadioOptions {
                    own_call: call_without_ssid(ctx.call),
                    board_titles: m.radio.board_titles,
                    scope,
                    box_call: m.radio.box_call.trim().to_ascii_uppercase(),
                    box_type: m.radio.box_type,
                    station: station_answers(ctx.settings, ctx.call, &m.radio.box_call),
                };
                let progress = Progress::new(ctx);
                let shared = ctx.shared;
                run_radio_sync_gated(
                    link.as_mut(),
                    ctx.store,
                    &opts,
                    now_ms,
                    abort,
                    &|p| progress.push(p),
                    &|id| *shared.sending() = id,
                )
            }
        };
        // Dauer samt Wegaufbau.
        report.duration_ms = started.elapsed().as_millis() as i64;
        finish_run(ctx.shared, ctx.store, ctx.call, SyncRoute::Radio, &report);
        report
    };
    (ctx.emit)(ctx.status());
    Ok(report)
}

/// Antworten für den ersten Besuch einer BPQ-/FBB-Box: Name und QTH des
/// eigenen Rufzeichens (Optionen → Station), Heimat-Box = Box-Rufzeichen
/// ohne SSID.
fn station_answers(settings: &Settings, call: &str, box_call: &str) -> StationAnswers {
    let entry = settings.call_entry(call);
    StationAnswers {
        name: entry.map(|c| c.name.trim().to_string()).unwrap_or_default(),
        qth: entry.map(|c| c.qth.trim().to_string()).unwrap_or_default(),
        home_bbs: call_without_ssid(box_call),
    }
}

/// Rufzeichen ohne SSID, groß (eigenes Fach in der Box).
fn call_without_ssid(call: &str) -> String {
    call.trim()
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
}

// ------------------------------------------------------------ Läufer

/// Startet den Läufer-Thread (einmal, nach `app.manage(AppState)`).
pub fn spawn_runner(app: AppHandle) {
    if let Err(e) = std::thread::Builder::new()
        .name("mail".into())
        .spawn(move || runner_loop(&app))
    {
        tracing::error!(target: TARGET_APP, "Mail-Läufer nicht gestartet: {e}");
    }
}

fn runner_loop(app: &AppHandle) {
    let state = app.state::<AppState>();
    let shared = state.mail.clone();
    let creds = VaultCredentials(state.vault.clone());
    let emit = |s: MailStatus| {
        let _ = app.emit(MAIL_EVENT, s);
    };
    let mut store: Option<Store> = None;
    shared.set_started(now_ms());
    shared.winlink.set_started(now_ms());
    let mut delay = START_DELAY;
    loop {
        let wakes = match shared.wait(delay) {
            Wake::Stop => break,
            Wake::Woken(w) => w,
            Wake::Timeout => Vec::new(),
        };
        let settings = settings_of(&state);
        // Entfernte Rufzeichen: ihr Zustand wird verworfen.
        shared.retain_calls(&settings);
        shared.winlink.retain_calls(&settings);
        // Winlink im Intervall: eigene Threads, unabhängig vom PR-Box-Abgleich.
        crate::winlink::start_due(app, &settings);
        let restoring = state.restore_flag().load(Ordering::SeqCst);
        let (queue, refused) = plan_round(now_ms(), &settings, &shared, &wakes, restoring);
        // „wartet …“ von Rufzeichen, die diesmal nicht drankommen, ist überholt.
        for call in shared.clear_stale_waiting(&queue) {
            emit(build_status(
                &shared,
                &settings,
                &call,
                &creds,
                store.as_ref(),
            ));
        }
        for (call, why) in refused {
            note_and_emit(
                &shared,
                &settings,
                &call,
                &creds,
                store.as_ref(),
                Some(why.into()),
                &emit,
            );
        }
        if !queue.is_empty() && store.is_none() {
            // Eigene Verbindung zuerst: auch Hinweis-Ereignisse tragen so die Zähler.
            match open_net_store(state.config_dir.as_path(), state.store_error()) {
                Ok(s) => store = Some(s),
                Err(e) => {
                    for d in &queue {
                        note_and_emit(
                            &shared,
                            &settings,
                            &d.call,
                            &creds,
                            None,
                            Some(e.clone()),
                            &emit,
                        );
                    }
                }
            }
        }
        if let (false, Some(st)) = (queue.is_empty(), store.as_ref()) {
            let engine = state.engine.clone();
            let conn_settings = settings.clone();
            let connect = move |call: &str,
                                m: &MailSettings,
                                route: &RadioRoute,
                                abort: &AtomicBool,
                                on: &dyn Fn(u64)| {
                let port = PortId(m.radio.port);
                // Unterkonfiguration des Mail-Rufzeichens auf diesem Port; fehlt sie,
                // bricht der Abgleich mit dieser Meldung ab (kein Ersatz).
                let profile = conn_settings
                    .mail_profile_for_port(call, port)
                    .map_err(RadioError::Route)?;
                let (link, _) =
                    EngineLink::connect(&engine, port, profile, route, m.charset, abort, &|id| {
                        on(id.0)
                    })?;
                Ok(Box::new(link) as Box<dyn BoxLink>)
            };
            let env = RoundEnv {
                shared: &shared,
                settings: &settings,
                creds: &creds,
                store: st,
                restoring: state.restore_flag(),
                emit: &emit,
                connect: &connect,
            };
            run_round(&env, &queue);
        }
        delay = round_wait(now_ms(), &settings, &shared);
        if let Some(w) = shared.winlink.next_wait(now_ms(), &settings) {
            delay = delay.min(w);
        }
    }
}

/// Ein fälliges Rufzeichen eines Durchgangs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    /// Grundrufzeichen.
    pub call: String,
    pub wake: Option<WakeKind>,
    pub plan: RunPlan,
}

impl Due {
    /// Knopf, „Jetzt holen“ oder „Jetzt über …“: jeder Grund als Hinweis.
    fn forced(&self) -> bool {
        is_forced(self.wake)
    }

    /// Funk-Port, falls dieser Durchgang (auch nur als Rückfall) über Funk geht.
    fn radio_port(&self, settings: &Settings) -> Option<PortId> {
        match self.plan {
            RunPlan::Tcp => None,
            _ => settings.mail_of(&self.call).map(|m| PortId(m.radio.port)),
        }
    }
}

fn is_forced(wake: Option<WakeKind>) -> bool {
    matches!(
        wake,
        Some(WakeKind::Button | WakeKind::Fetch | WakeKind::Route(_))
    )
}

/// Port, wie ihn die Oberfläche zeigt: sein Name, sonst seine Nummer.
pub(crate) fn port_label(settings: &Settings, port: PortId) -> String {
    settings
        .ports
        .iter()
        .find(|p| p.id == port && !p.name.trim().is_empty())
        .map_or_else(|| port.0.to_string(), |p| p.name.trim().to_string())
}

/// Notiz eines Rufzeichens, das auf den Funk-Port wartet.
fn waiting_note(settings: &Settings, port: PortId, running_call: &str) -> String {
    format!(
        "wartet auf Port {} ({running_call} gleicht ab)",
        port_label(settings, port)
    )
}

/// Plant einen Durchgang: je eingetragenem Rufzeichen mit eigenem Takt und
/// eigenem Weckruf. Reihenfolge: Knopf/Weg zuerst (stärkerer Weckruf vor),
/// dann nach Fälligkeit, sonst wie in den Einstellungen. Dazu die Rufzeichen,
/// deren Knopf/Weg nichts zu tun fand, mit Grund. Während eines Einspielens
/// laufen nur Knopf/Weg.
pub fn plan_round(
    now_ms: i64,
    settings: &Settings,
    shared: &MailShared,
    wakes: &[(String, WakeKind)],
    restoring: bool,
) -> (Vec<Due>, Vec<(String, &'static str)>) {
    let mut due: Vec<(u8, i64, usize, Due)> = Vec::new();
    let mut refused = Vec::new();
    for (i, c) in settings.calls.iter().enumerate() {
        let call = call_without_ssid(&c.call);
        if call.is_empty() {
            continue;
        }
        let wake = wakes.iter().find(|(k, _)| *k == call).map(|(_, w)| *w);
        let forced = is_forced(wake);
        if !forced && restoring {
            continue;
        }
        let m = &c.mail;
        let t = shared.times(&call);
        let Some(plan) = choose_plan(now_ms, wake, m, &t) else {
            if forced {
                let why = match wake {
                    Some(WakeKind::Route(SyncRoute::Tcp)) => MSG_TCP_OFF,
                    Some(WakeKind::Route(SyncRoute::Radio) | WakeKind::Fetch) => MSG_RADIO_OFF,
                    _ => MSG_MAIL_OFF,
                };
                refused.push((call, why));
            }
            continue;
        };
        let rank = if forced {
            wake.map_or(0, |w| w.rank() + 1)
        } else {
            0
        };
        let tcp_due = m
            .tcp_ready()
            .then(|| next_due_ms(t.last_tcp_ms, t.started_ms, m.interval_min))
            .flatten();
        let radio_due_at = m
            .radio_ready()
            .then(|| next_due_ms(t.last_radio_ms, t.started_ms, m.radio.interval_min))
            .flatten();
        let at = match (tcp_due, radio_due_at) {
            (Some(a), Some(b)) => a.min(b),
            (a, b) => a.or(b).unwrap_or(now_ms),
        };
        due.push((rank, at, i, Due { call, wake, plan }));
    }
    due.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    (due.into_iter().map(|d| d.3).collect(), refused)
}

/// Leitung zur Box für das Rufzeichen `call` mit seinen Mail-Einstellungen
/// (Läufer: über die Engine; Tests: Nachbau).
pub type CallConnect<'a> = dyn Fn(
        &str,
        &MailSettings,
        &RadioRoute,
        &AtomicBool,
        &dyn Fn(u64),
    ) -> Result<Box<dyn BoxLink>, RadioError>
    + 'a;

/// Eingaben eines Durchgangs über mehrere Rufzeichen.
pub struct RoundEnv<'a> {
    pub shared: &'a MailShared,
    pub settings: &'a Settings,
    pub creds: &'a dyn Credentials,
    pub store: &'a Store,
    pub restoring: &'a AtomicBool,
    pub emit: &'a dyn Fn(MailStatus),
    pub connect: &'a CallConnect<'a>,
}

impl RoundEnv<'_> {
    fn emit_call(&self, call: &str) {
        (self.emit)(build_status(
            self.shared,
            self.settings,
            call,
            self.creds,
            Some(self.store),
        ));
    }
}

/// Arbeitet die fälligen Rufzeichen nacheinander ab (nie zwei Abgleiche
/// zugleich, also auch nie zwei über denselben Funk-Port). Beginnt der
/// Funk-Teil eines Rufzeichens, bekommen die noch wartenden Rufzeichen mit
/// Funk über denselben Port die Notiz „wartet auf Port …“; sie verschwindet,
/// sobald sie selbst dran sind. Der Fehler eines Rufzeichens hält die
/// anderen nicht auf.
pub fn run_round(env: &RoundEnv<'_>, queue: &[Due]) {
    for (i, d) in queue.iter().enumerate() {
        if env.shared.stopped() {
            break;
        }
        let pending = env.shared.begin_round(&d.call);
        let replanned = pending.and_then(|w| stronger_plan(env, d, w));
        let d = replanned.as_ref().unwrap_or(d);
        if env.shared.set_waiting(&d.call, None) {
            env.emit_call(&d.call);
        }
        let radio_start = || {
            let Some(port) = d.radio_port(env.settings) else {
                return;
            };
            let note = waiting_note(env.settings, port, &d.call);
            for later in &queue[i + 1..] {
                if later.radio_port(env.settings) == Some(port)
                    && env.shared.set_waiting(&later.call, Some(note.clone()))
                {
                    env.emit_call(&later.call);
                }
            }
        };
        exec_due(env, d, &radio_start);
        env.shared.end_round();
    }
}

/// Weckruf `w`, der für `d.call` vor seinem Durchgang kam: ist er stärker als
/// der geplante, wird mit ihm neu geplant (sonst erledigt der Durchgang ihn
/// mit). Findet der stärkere nichts zu tun, bleibt er für die nächste Runde
/// stehen (dort mit Grund abgelehnt).
fn stronger_plan(env: &RoundEnv<'_>, d: &Due, w: WakeKind) -> Option<Due> {
    if Some(w.rank()) <= d.wake.map(WakeKind::rank) {
        return None;
    }
    let m = env.settings.mail_of(&d.call)?;
    let t = env.shared.times(&d.call);
    match choose_plan(now_ms(), Some(w), m, &t) {
        Some(plan) => Some(Due {
            call: d.call.clone(),
            wake: Some(w),
            plan,
        }),
        None => {
            env.shared.wake_with(&d.call, w);
            None
        }
    }
}

/// Ein Durchgang für ein Rufzeichen nach seinem Plan.
fn exec_due(env: &RoundEnv<'_>, d: &Due, radio_start: &dyn Fn()) {
    let Some(m) = env.settings.mail_of(&d.call) else {
        return;
    };
    let ctx = SyncCtx {
        shared: env.shared,
        settings: env.settings,
        call: &d.call,
        mail: m,
        creds: env.creds,
        store: env.store,
        restoring: env.restoring,
        emit: env.emit,
    };
    let forced = d.forced();
    let now = now_ms();
    let connect = |route: &RadioRoute, abort: &AtomicBool, on: &dyn Fn(u64)| {
        (env.connect)(&d.call, m, route, abort, on)
    };
    let radio_scoped = |scope: RadioScope| {
        radio_start();
        if let Err(reason) = radio_once(&ctx, now_ms(), scope, &connect) {
            tracing::info!(target: TARGET_APP, "Mail-Abgleich über Funk übersprungen ({}): {reason}", d.call);
            if forced {
                ctx.note(reason);
            }
        }
    };
    let radio = || radio_scoped(RadioScope::Full);
    match d.plan {
        RunPlan::Tcp => {
            run_tcp(&ctx, now, forced);
        }
        RunPlan::Radio => radio(),
        RunPlan::RadioFetch => radio_scoped(RadioScope::Fetch),
        RunPlan::TcpThenRadio => {
            let tcp = run_tcp(&ctx, now, forced);
            let button = matches!(d.wake, Some(WakeKind::Button));
            let last_radio = env.shared.times(&d.call).last_radio_ms;
            let iv = m.radio.interval_min;
            if env.shared.abort_requested(&d.call) {
                // Abbruch oder Programmende während des TCP-Teils: kein Funk.
            } else if radio_after_tcp(tcp, button, now_ms(), last_radio, iv) {
                tracing::info!(target: TARGET_APP, "TCP nicht erreichbar – Mail-Abgleich von {} über Funk", d.call);
                radio();
            } else if tcp == TcpResult::Unreachable {
                // Funk wartet auf sein Intervall und läuft dann.
                env.shared.inner().of(&d.call).radio_owed = true;
            }
        }
    }
}

/// TCP-Teil eines Durchgangs. Ohne Passwort bzw. mit gesperrtem Tresor wird
/// TCP nicht versucht (Fehler am TCP-Knopf, Hinweis; kein Funk-Rückfall).
fn run_tcp(ctx: &SyncCtx<'_>, now: i64, forced: bool) -> TcpResult {
    let unusable = |reason: String, note: bool| {
        let changed = {
            let mut all = ctx.shared.inner();
            let g = all.of(ctx.call);
            let changed = g.tcp_error.as_ref() != Some(&reason);
            g.tcp_error = Some(reason.clone());
            // Kein Rückfall: ein ausstehender Funk-Lauf (TCP war vorher
            // unerreichbar) entfällt, sonst plant der Läufer ihn immer wieder.
            g.radio_owed = false;
            changed
        };
        let noted = note && ctx.shared.set_note(ctx.call, Some(reason.clone()));
        if noted {
            tracing::warn!(target: TARGET_APP, "Mail-Abgleich über TCP nicht möglich: {reason}");
        }
        if noted || changed {
            (ctx.emit)(ctx.status());
        }
        TcpResult::Unusable
    };
    match mail_password(ctx.call, ctx.mail, ctx.creds) {
        Err(e) => return unusable(e, true),
        Ok(None) => return unusable(MSG_NO_PASSWORD.into(), forced),
        Ok(Some(_)) => {}
    }
    match sync_once(ctx, now) {
        Ok(rep) if rep.tcp_unreachable => TcpResult::Unreachable,
        Ok(_) => TcpResult::Reached,
        Err(reason) => {
            tracing::info!(target: TARGET_APP, "Mail-Abgleich übersprungen: {reason}");
            if forced {
                ctx.note(reason);
            }
            TcpResult::Skipped
        }
    }
}

/// Wartezeit bis zur nächsten Prüfung: bis zur Fälligkeit (damit der
/// Countdown der Oberfläche stimmt), höchstens [`TICK`], mindestens 1 s.
fn next_wait(now_ms: i64, last_attempt_ms: Option<i64>, interval_min: u32) -> Duration {
    match next_due_ms(last_attempt_ms, None, interval_min) {
        Some(due) if due > now_ms => {
            Duration::from_millis((due - now_ms) as u64).clamp(Duration::from_secs(1), TICK)
        }
        _ => TICK,
    }
}

/// Wartezeit des Läufers nach Wegen: TCP-Intervall, ohne TCP das
/// Funk-Intervall; ein ausstehender Funk-Abgleich kann früher fällig sein.
fn runner_wait(now_ms: i64, m: &MailSettings, t: &Times) -> Duration {
    let radio = || next_wait(now_ms, t.last_radio_ms, m.radio.interval_min);
    let mut d = if m.tcp_ready() {
        next_wait(now_ms, t.last_tcp_ms, m.interval_min)
    } else if m.radio_ready() {
        radio()
    } else {
        TICK
    };
    if t.radio_owed && m.radio_ready() {
        d = d.min(radio());
    }
    d
}

/// Wartezeit des Läufers über alle Rufzeichen: die kürzeste ihres eigenen Takts.
fn round_wait(now_ms: i64, settings: &Settings, shared: &MailShared) -> Duration {
    settings
        .calls
        .iter()
        .filter(|c| c.mail.any_configured())
        .map(|c| runner_wait(now_ms, &c.mail, &shared.times(&c.call)))
        .min()
        .unwrap_or(TICK)
}

fn note_and_emit(
    shared: &MailShared,
    settings: &Settings,
    call: &str,
    creds: &dyn Credentials,
    store: Option<&Store>,
    note: Option<String>,
    emit: &dyn Fn(MailStatus),
) {
    let text = note.clone();
    if shared.set_note(call, note) {
        if let Some(t) = text {
            tracing::warn!(target: TARGET_APP, "Mail-Abgleich nicht möglich: {t}");
        }
        emit(build_status(shared, settings, call, creds, store));
    }
}

/// Eigene Verbindung zur Datenbank für Netzwerkzugriffe (Läufer, Artikel
/// holen …), damit die Befehls-Verbindung nie während Netz-I/O gesperrt ist.
pub(crate) fn open_net_store(
    config_dir: &Path,
    store_error: Option<&str>,
) -> Result<Store, String> {
    if store_error.is_some() {
        return Err(db_unavailable(store_error));
    }
    Store::open(&config_dir.join(DB_FILE))
}

// ------------------------------------------------------------ Hilfen der Befehle

/// Prüft eine neue oder geänderte Mail im Postausgang des Rufzeichens
/// `call` (Heimat-Box aus dessen Mail-Einstellungen).
pub fn validate_outgoing(
    settings: &Settings,
    call: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), String> {
    let home = settings
        .mail_of(call)
        .map(MailSettings::effective_home_bbs)
        .unwrap_or_default();
    sync::smtp_address(to, &home)?;
    let subj = subject.trim();
    if subj.is_empty() {
        return Err("Betreff fehlt".into());
    }
    if subj.chars().count() > SUBJECT_MAX {
        return Err(format!("Betreff zu lang (höchstens {SUBJECT_MAX} Zeichen)"));
    }
    if subj.contains(['\r', '\n']) {
        return Err("Betreff darf keinen Zeilenumbruch enthalten".into());
    }
    if body.len() > BODY_MAX {
        return Err("Text zu lang (höchstens 1 MB)".into());
    }
    Ok(())
}

/// Netzwerkzugriff eines Befehls (Artikeltext, Rubrikenliste, ältere
/// Artikel) nur, wenn kein Einspielen läuft. Ein Einspielen, das erst
/// währenddessen beginnt, berührt die Mail-Tabellen nicht (nie im Backup).
pub fn net_allowed(restoring: &AtomicBool) -> Result<(), String> {
    if restoring.load(Ordering::SeqCst) {
        Err(MSG_RESTORING_NET.into())
    } else {
        Ok(())
    }
}

/// Text eines Rubrik-Artikels nach Bedarf holen (Netz, mit dem Konto des
/// Rufzeichens der Mail); sonst die Mail so, wie sie gespeichert ist.
pub fn get_with_fetch(
    store: &Store,
    settings: &Settings,
    restoring: &AtomicBool,
    id: i64,
) -> Result<MailMessage, String> {
    let m = store.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?;
    if m.body.is_some() || m.folder != MailFolder::Board {
        return Ok(m);
    }
    let acc = MailAccount::from_settings(settings, &m.own_call).ok_or(MSG_NO_HOST)?;
    net_allowed(restoring)?;
    sync::fetch_article(&acc, store, id)
}

/// Sperre für Änderungen an einer Mail im Postausgang: ohne Abgleich die
/// Abgleich-Sperre (hält einen neuen ab, solange geändert wird); während
/// eines Funk-Abgleichs die Sperre der gesendeten Mail (hält die Wahl der
/// nächsten Mail an; der Lauf liest jede Mail erst danach neu).
#[must_use]
pub struct OutboxGuard<'a> {
    _sync: Option<SyncGuard<'a>>,
    _sending: Option<std::sync::MutexGuard<'a, Option<i64>>>,
}

/// Sperre für Änderungen am Postausgang: nicht während eines TCP-Abgleichs
/// (der Läufer könnte die Mail gerade senden); während eines Funk-Abgleichs
/// nur nicht die Mail `id`, die er gerade sendet.
fn outbox_guard(shared: &MailShared, id: i64) -> Result<OutboxGuard<'_>, String> {
    let sending = shared.sending();
    if shared.radio_run.load(Ordering::SeqCst) {
        return if *sending == Some(id) {
            Err(MSG_OUTBOX_BUSY.to_string())
        } else {
            Ok(OutboxGuard {
                _sync: None,
                _sending: Some(sending),
            })
        };
    }
    drop(sending);
    shared
        .running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .map(|_| OutboxGuard {
            _sync: Some(SyncGuard(&shared.running)),
            _sending: None,
        })
        .map_err(|_| MSG_OUTBOX_BUSY.to_string())
}

/// Mail im Postausgang ändern (nach `validate_outgoing`).
pub fn update_outbox(
    shared: &MailShared,
    store: &Store,
    id: i64,
    to: &str,
    subject: &str,
    body: &str,
    charset: hamterm_app::settings::MailCharset,
) -> Result<(), String> {
    // Winlink sendet die gespeicherte Rohfassung: Bearbeiten ließe Anzeige
    // und gesendete Nachricht auseinanderlaufen.
    if store
        .mail_get_visible(id)?
        .is_some_and(|m| m.account == StoreAccount::Winlink)
    {
        return Err(MSG_WINLINK_NOT_EDITABLE.into());
    }
    let _guard = outbox_guard(shared, id)?;
    // Mail mit Anhang: mit neuem Text und den bisherigen Anhängen neu bauen.
    let mime = match store.mail_get_visible(id)? {
        Some(m) if m.folder == MailFolder::Outbox && !m.has_raw && !m.encrypted => {
            !store.mail_raw_headers(id)?.unwrap_or_default().is_empty()
        }
        _ => false,
    };
    let ok = if mime {
        if !secure::is_person_address(to) {
            return Err(MSG_ATTACH_PERSONAL.into());
        }
        let v = store.mail_view(id)?.ok_or(MSG_NOT_IN_OUTBOX)?;
        let mut files = Vec::new();
        for a in &v.attachments {
            files.push(attachment_of(store, id, a.index)?);
        }
        let named: Vec<(String, Vec<u8>)> = files.into_iter().map(|(a, d)| (a.name, d)).collect();
        let (headers, mail) = mime_mail(body, charset, &named);
        store.mail_update_outbox_mime(id, to.trim(), subject.trim(), &mail, &headers)?
    } else {
        store.mail_update_outbox(id, to.trim(), subject.trim(), body)?
    };
    if ok {
        Ok(())
    } else {
        Err(MSG_NOT_IN_OUTBOX.into())
    }
}

/// MIME-Mail aus Text und Dateien (Name, Inhalt).
pub fn mime_mail(
    text: &str,
    charset: hamterm_app::settings::MailCharset,
    files: &[(String, Vec<u8>)],
) -> (String, String) {
    use hamterm_app::mail::mime;
    let out: Vec<mime::OutFile> = files
        .iter()
        .map(|(n, d)| mime::OutFile { name: n, data: d })
        .collect();
    mime::build_mixed(
        text,
        mime::charset_label(charset),
        &out,
        &mime::new_boundary(),
    )
}

/// Datei für einen Anhang (Oberfläche: Name und Größe anzeigen).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailFileInfo {
    pub path: String,
    pub name: String,
    pub size: u64,
}

/// Name und Größe der Dateien; Fehler, wenn eine keine lesbare Datei ist.
pub fn files_info(paths: &[String]) -> Result<Vec<MailFileInfo>, String> {
    paths
        .iter()
        .map(|p| {
            let meta = std::fs::metadata(p).map_err(|e| format!("{p}: {e}"))?;
            if !meta.is_file() {
                return Err(format!("{p}: keine Datei"));
            }
            let name = Path::new(p)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.clone());
            Ok(MailFileInfo {
                path: p.clone(),
                name,
                size: meta.len(),
            })
        })
        .collect()
}

/// Fehler, wenn die Anhänge zusammen größer als [`ATTACH_MAX`] sind.
fn check_attach_total(total: u64) -> Result<(), String> {
    if total > ATTACH_MAX {
        return Err(format!(
            "Anhänge zu groß ({} KB, höchstens {} KB)",
            total.div_ceil(1024),
            ATTACH_MAX / 1024
        ));
    }
    Ok(())
}

/// Liest die Anhänge (zusammen höchstens [`ATTACH_MAX`]).
pub fn read_attachments(paths: &[String]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let info = files_info(paths)?;
    check_attach_total(info.iter().map(|f| f.size).sum())?;
    info.into_iter()
        .map(|f| {
            let data = std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.path))?;
            Ok((f.name, data))
        })
        .collect()
}

/// Weiterleiten: Anhänge `indices` der Mail `id` mitnehmen.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ForwardFrom {
    pub id: i64,
    pub indices: Vec<u32>,
}

/// Hängt die weitergeleiteten Anhänge an `files` (zusammen höchstens
/// [`ATTACH_MAX`]).
pub fn add_forwarded(
    store: &Store,
    fwd: Option<&ForwardFrom>,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let Some(fwd) = fwd else { return Ok(()) };
    for &i in &fwd.indices {
        let (a, data) = attachment_of(store, fwd.id, i)?;
        files.push((a.name, data));
    }
    check_attach_total(files.iter().map(|(_, d)| d.len() as u64).sum())
}

/// Neue Mail in den Postausgang des Rufzeichens `call`, mit Anhängen als
/// MIME-Mail (nur an Personen).
pub fn queue_in(
    settings: &Settings,
    call: &str,
    store: &Store,
    to: &str,
    subject: &str,
    body: &str,
    files: &[(String, Vec<u8>)],
) -> Result<i64, String> {
    let mail = store.mail_of(call);
    if files.is_empty() {
        return mail.queue(to.trim(), subject.trim(), body);
    }
    if !secure::is_person_address(to) {
        return Err(MSG_ATTACH_PERSONAL.into());
    }
    let (headers, body_mime) = mime_mail(body, charset_of(settings, call), files);
    mail.queue_mime(to.trim(), subject.trim(), &body_mime, &headers)
}

#[tauri::command]
pub async fn mail_files_info(paths: Vec<String>) -> Result<Vec<MailFileInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || files_info(&paths))
        .await
        .map_err(|e| e.to_string())?
}

/// Lokal löschen; Postausgang nur, wenn kein Abgleich läuft.
pub fn delete_mail(shared: &MailShared, store: &Store, id: i64) -> Result<(), String> {
    let m = store.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?;
    // Winlink: nur lokal (der CMS löscht zugestellte Nachrichten selbst).
    if m.account == StoreAccount::Winlink {
        return crate::winlink::delete_local(&shared.winlink, store, &m);
    }
    let _guard = match m.folder {
        MailFolder::Outbox => Some(outbox_guard(shared, id)?),
        _ => None,
    };
    store.mail_delete_local(id)
}

/// Rufzeichen einer Winlink-Mail (für deren Zähler); `None` bei PR-Box
/// oder unbekannter Kennung.
fn winlink_call_of(store: &Store, id: i64) -> Result<Option<String>, String> {
    Ok(store
        .mail_get(id)?
        .filter(|m| m.account == StoreAccount::Winlink)
        .map(|m| m.own_call))
}

/// Gelesen setzen; liefert das Rufzeichen, wenn es eine Winlink-Mail war.
fn mark_read_in(store: &Store, id: i64, read: bool) -> Result<Option<String>, String> {
    let wl = winlink_call_of(store, id)?;
    store.mail_mark_read(id, read)?;
    Ok(wl)
}

/// Lokal löschen; liefert das Rufzeichen, wenn es eine Winlink-Mail war.
fn delete_in(shared: &MailShared, store: &Store, id: i64) -> Result<Option<String>, String> {
    let wl = winlink_call_of(store, id)?;
    delete_mail(shared, store, id)?;
    Ok(wl)
}

/// Entwurf, wie ihn das Schreibfenster öffnet: Inhalt, Konto und
/// Rufzeichen; Anhänge mit Name und Größe, nicht (mehr) vorhandene Dateien
/// in `missing` (Hinweis, der Rest bleibt).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailDraft {
    pub id: i64,
    pub call: String,
    pub account: StoreAccount,
    pub draft: DraftData,
    pub files: Vec<MailFileInfo>,
    pub missing: Vec<String>,
}

/// Entwurf von `call` im Konto `account` speichern (`id` = `None`: neu).
/// Gehört der Entwurf `id` desselben Rufzeichens dem anderen Konto („Senden
/// über“ geändert), wandert er zuerst dorthin (eine Transaktion).
pub fn draft_save_in(
    store: &Store,
    call: &str,
    account: StoreAccount,
    id: Option<i64>,
    draft: &DraftData,
) -> Result<i64, String> {
    store.mail_draft_save(call, account, id, draft)
}

/// Entwurf `id` zum Öffnen.
pub fn draft_get_in(store: &Store, id: i64) -> Result<MailDraft, String> {
    let m = store
        .mail_get(id)?
        .filter(|m| m.folder == MailFolder::Drafts)
        .ok_or(MSG_DRAFT_NOT_FOUND)?;
    let draft = match m.account {
        StoreAccount::PrBox => store.mail_of(&m.own_call).draft(id)?,
        StoreAccount::Winlink => store.winlink_of(&m.own_call).draft(id)?,
    }
    .ok_or(MSG_DRAFT_NOT_FOUND)?;
    let mut files = Vec::new();
    let mut missing = Vec::new();
    for p in &draft.files {
        match files_info(std::slice::from_ref(p)) {
            Ok(mut f) => files.append(&mut f),
            Err(_) => missing.push(p.clone()),
        }
    }
    Ok(MailDraft {
        id,
        call: m.own_call,
        account: m.account,
        draft,
        files,
        missing,
    })
}

/// Entwurf `id` löschen (nur Entwürfe).
pub fn draft_delete_in(shared: &MailShared, store: &Store, id: i64) -> Result<(), String> {
    match store.mail_get_visible(id)? {
        Some(m) if m.folder == MailFolder::Drafts => delete_mail(shared, store, id),
        _ => Err(MSG_DRAFT_NOT_FOUND.into()),
    }
}

/// Anhang nicht (mehr) vorhanden.
const MSG_NO_ATTACHMENT: &str = "Anhang nicht gefunden";
/// Größte Bildvorschau (Byte).
const PREVIEW_MAX: usize = 8 * 1024 * 1024;

/// Anhang `index` der Mail (Datenbank, ohne Dateizugriff).
pub fn attachment_of(
    store: &Store,
    id: i64,
    index: u32,
) -> Result<(hamterm_app::mail::mime::Attachment, Vec<u8>), String> {
    store
        .mail_attachment(id, index)?
        .ok_or_else(|| MSG_NO_ATTACHMENT.to_string())
}

/// Anhang schreiben: nach `path` (vom Nutzer gewählt) bzw. ohne in den
/// Download-Ordner; liegt dort schon eine Datei gleichen Namens, unter
/// `name (2).ext` usw. Liefert den Pfad der Datei.
pub fn save_attachment_in(
    settings: &Settings,
    name: &str,
    data: &[u8],
    path: Option<&str>,
) -> Result<String, String> {
    let target = match path {
        Some(p) => std::path::PathBuf::from(p),
        None => {
            let dir = settings.transfer.effective_download_dir();
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Download-Ordner nicht anlegbar: {e}"))?;
            // Der Name ist schon beim Lesen der Mail bereinigt; hier noch
            // einmal, damit kein Pfadanteil den Download-Ordner verlässt.
            let name = hamterm_app::transfer::files::safe_name(name);
            hamterm_app::transfer::files::unique_path(&dir, &name)
        }
    };
    std::fs::write(&target, data).map_err(|e| format!("Anhang nicht gespeichert: {e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

/// Bildvorschau eines Anhangs als `data:`-URL.
pub fn preview_of(a: &hamterm_app::mail::mime::Attachment, data: &[u8]) -> Result<String, String> {
    use base64::Engine as _;
    let mime = a.image.ok_or("Kein Bild")?;
    if data.len() > PREVIEW_MAX {
        return Err("Bild zu groß für die Vorschau".into());
    }
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(data)
    ))
}

/// 7plus-Teile einer Mail samt Herkunft (`true` = Rohbytes). Nur
/// Datenbank, kein Dateizugriff (läuft unter der Sperre der Befehls-Verbindung).
pub fn sevenplus_parts(
    store: &Store,
    settings: &Settings,
    id: i64,
) -> Result<(Vec<Vec<u8>>, bool), String> {
    // Zeichensatz der Box des Rufzeichens, dem die Mail gehört.
    let m = store.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?;
    hamterm_app::mail::sevenplus::mail_parts(store, charset_of(settings, &m.own_call), id)
}

/// Stand der ersten 7plus-Stelle (Sammler im Download-Ordner, ohne Ablegen).
pub fn sevenplus_check_in(
    settings: &Settings,
    (parts, from_raw): &(Vec<Vec<u8>>, bool),
) -> Option<SevenPlusInfo> {
    hamterm_app::mail::sevenplus::check_parts(
        parts,
        *from_raw,
        &settings.transfer.effective_download_dir(),
    )
}

/// Alle 7plus-Teile im Download-Ordner ablegen und ggf. zusammensetzen.
pub fn sevenplus_collect_in(
    settings: &Settings,
    (parts, from_raw): &(Vec<Vec<u8>>, bool),
) -> Vec<SevenPlusInfo> {
    hamterm_app::mail::sevenplus::collect_parts(
        parts,
        *from_raw,
        &settings.transfer.effective_download_dir(),
    )
}

/// Vorschau „Datei als 7plus senden“: 8.3-Name, Größe, Zeilen je Teil,
/// Teile; `too_big`, wenn die Datei für 7plus (bzw. 10 MB) zu groß ist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SevenPlusPlan {
    pub name: String,
    pub size: u64,
    pub lines: u16,
    pub parts: u16,
    pub too_big: bool,
}

/// Ergebnis von „Datei als 7plus senden“: je Teil eine Mail im Postausgang.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SevenPlusQueued {
    pub name: String,
    pub parts: u16,
    pub mail_ids: Vec<i64>,
}

fn file_meta(path: &Path) -> Result<(std::fs::Metadata, String), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    if !meta.is_file() {
        return Err("Keine Datei".into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("Dateiname fehlt")?;
    Ok((meta, name))
}

/// Plan für eine Datei (nur Größe, liest den Inhalt nicht).
pub fn sevenplus_plan_file(path: &Path, lines: Option<u16>) -> Result<SevenPlusPlan, String> {
    let (meta, name) = file_meta(path)?;
    let size = meta.len();
    match outgoing7::plan_for(&name, size, lines) {
        Ok((name, lines, parts)) => Ok(SevenPlusPlan {
            name,
            size,
            lines,
            parts,
            too_big: false,
        }),
        Err(_) if size > 0 && outgoing7::check_size(size).is_err() => Ok(SevenPlusPlan {
            name: outgoing7::name83_upper(&name),
            size,
            lines: 0,
            parts: 0,
            too_big: true,
        }),
        Err(e) => Err(e),
    }
}

/// Datei lesen (1 Byte bis 10 MB, für 7plus höchstens 8 094 720 Bytes),
/// kodieren und jeden Teil wie eine neue Mail prüfen. Ohne Datenbank.
pub fn sevenplus_prepare(
    settings: &Settings,
    call: &str,
    path: &Path,
    to: &str,
    lines: Option<u16>,
) -> Result<outgoing7::OutgoingSet, String> {
    use std::io::Read;
    let (meta, name) = file_meta(path)?;
    outgoing7::check_size(meta.len())?;
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| {
            f.take(hamterm_app::engine::MAX_SEND_BYTES + 1)
                .read_to_end(&mut data)
        })
        .map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    // Änderungszeit als DOS-Zeit (Ortszeit) für die Stopzeile, sonst jetzt.
    let mtime = meta
        .modified()
        .map(chrono::DateTime::<chrono::Local>::from)
        .unwrap_or_else(|_| chrono::Local::now());
    let dos = hamterm_app::transfer::autobin::dos_time(mtime.naive_local());
    let set = outgoing7::outgoing(&data, &name, dos, lines)?;
    for p in &set.parts {
        validate_outgoing(settings, call, to, &p.subject, &p.preview)?;
    }
    Ok(set)
}

/// Alle Teile in einer Transaktion in den Postausgang (ganz oder gar nicht).
pub fn sevenplus_queue(
    store: &Store,
    call: &str,
    to: &str,
    set: &outgoing7::OutgoingSet,
) -> Result<SevenPlusQueued, String> {
    let parts: Vec<(&str, &str, &[u8])> = set
        .parts
        .iter()
        .map(|p| (p.subject.as_str(), p.preview.as_str(), p.bytes.as_slice()))
        .collect();
    let mail_ids = store.mail_of(call).queue_raw_set(to.trim(), &parts)?;
    Ok(SevenPlusQueued {
        name: set.name.clone(),
        parts: set.parts.len() as u16,
        mail_ids,
    })
}

/// [`sevenplus_prepare`] und [`sevenplus_queue`] zusammen (wie der Befehl
/// `sevenplus_send`, der dazwischen nur die Datenbank sperrt).
#[cfg(test)]
fn sevenplus_send_in(
    settings: &Settings,
    store: &Store,
    path: &Path,
    to: &str,
    lines: Option<u16>,
) -> Result<SevenPlusQueued, String> {
    let call = settings.default_call().unwrap_or("").to_string();
    let set = sevenplus_prepare(settings, &call, path, to, lines)?;
    sevenplus_queue(store, &call, to, &set)
}

pub(crate) fn settings_of(state: &AppState) -> Settings {
    match state.settings.lock() {
        Ok(s) => s.clone(),
        Err(e) => e.into_inner().clone(),
    }
}

/// Eingetragenes eigenes Rufzeichen `call` als Grundrufzeichen; sonst der
/// Fehler für die Befehle (nie ein anderes Rufzeichen als Ersatz).
pub fn mail_call_in(settings: &Settings, call: &str) -> Result<String, String> {
    settings
        .call_entry(call)
        .map(|e| call_without_ssid(&e.call))
        .ok_or_else(|| {
            format!(
                "Rufzeichen {} ist nicht eingetragen",
                call.trim().to_ascii_uppercase()
            )
        })
}

/// Mail-Einstellungen von `call` (unbekannt: Voreinstellung, also aus).
fn mail_settings_of(settings: &Settings, call: &str) -> MailSettings {
    settings.mail_of(call).cloned().unwrap_or_default()
}

/// Zeichensatz der Box von `call` (unbekannt: Voreinstellung).
fn charset_of(settings: &Settings, call: &str) -> hamterm_app::settings::MailCharset {
    settings
        .mail_of(call)
        .map(|m| m.charset)
        .unwrap_or_default()
}

/// Ordnet Zeilen des Spiegels ohne Rufzeichen (Stand bis 0.8.0) zu: an das
/// einmal gemerkte Rufzeichen, beim ersten Mal an das Umstellungs-Ziel der
/// Einstellungen bzw. das Standard-Rufzeichen. Ist das gemerkte Rufzeichen
/// nicht (mehr) eingetragen, bleiben die Zeilen unzugeordnet. Fehler werden
/// protokolliert; liefert die Zahl zugeordneter Zeilen.
pub fn assign_mail_rows(store: &Store, settings: &Settings) -> usize {
    assign_mail_rows_noted(store, settings, &Mutex::new(None))
}

/// Löscht das gespeicherte Umstellungs-Ziel (`pending_mail_owner`), sobald
/// die alten Mail-Zeilen ein Ziel haben: keine unzugeordneten Zeilen mehr
/// oder das Ziel ist in der Datenbank gemerkt. `true`, wenn gelöscht (dann
/// Einstellungen speichern).
pub fn settle_pending_mail_owner(store: &Store, settings: &mut Settings) -> bool {
    if settings.pending_mail_owner.is_none() {
        return false;
    }
    let settled = match store.mail_unassigned() {
        Ok(0) => true,
        Ok(_) => matches!(store.mail_migration_owner_stored(), Ok(Some(_))),
        Err(_) => false,
    };
    if settled {
        settings.pending_mail_owner = None;
    }
    settled
}

/// Wie [`assign_mail_rows`]; `noted` merkt sich den zuletzt behandelten
/// Stand (Zahl unzugeordneter Zeilen, Ziel, Ziel eingetragen). Ist er
/// unverändert (übrig gebliebene Doppelte), geschieht nichts und nichts
/// wird erneut gemeldet.
pub fn assign_mail_rows_noted(
    store: &Store,
    settings: &Settings,
    noted: &Mutex<Option<String>>,
) -> usize {
    let run = || -> Result<usize, String> {
        let left = store.mail_unassigned()?;
        if left == 0 {
            return Ok(0);
        }
        let candidate = settings
            .mail_migration_target()
            .or_else(|| settings.default_call().map(str::to_string))
            .unwrap_or_default();
        let owner = store.mail_migration_owner(&candidate)?;
        let registered = owner
            .as_deref()
            .is_some_and(|o| settings.call_entry(o).is_some());
        let situation = format!("{left}:{}:{registered}", owner.as_deref().unwrap_or(""));
        {
            let mut g = noted.lock().unwrap_or_else(|e| e.into_inner());
            if g.as_deref() == Some(situation.as_str()) {
                return Ok(0);
            }
            *g = Some(situation);
        }
        let Some(owner) = owner else {
            tracing::info!(target: TARGET_APP, "Mail-Spiegel bleibt unzugeordnet: kein eigenes Rufzeichen");
            return Ok(0);
        };
        if !registered {
            tracing::warn!(
                target: TARGET_APP,
                "Mail-Spiegel bleibt unzugeordnet: Rufzeichen {owner} ist nicht mehr eingetragen"
            );
            return Ok(0);
        }
        let n = store.migrate_mail_to(&owner)?;
        // Übrig gebliebene Doppelte: dieser Stand ist gemeldet.
        let left = store.mail_unassigned()?;
        *noted.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("{left}:{owner}:true"));
        Ok(n)
    };
    run().unwrap_or_else(|e| {
        tracing::warn!(target: TARGET_APP, "Mail-Spiegel nicht zugeordnet: {e}");
        0
    })
}

/// TCP-Konto von `call` für einen Befehl.
fn account_of(settings: &Settings, call: &str) -> Result<MailAccount, String> {
    MailAccount::from_settings(settings, call).ok_or_else(|| MSG_NO_HOST.to_string())
}

/// Status von `call` mit der Befehls-Verbindung (kurz gesperrt). Blockiert:
/// nur außerhalb des Haupt-Threads.
fn status_blocking(state: &AppState, call: &str) -> MailStatus {
    let settings = settings_of(state);
    let creds = VaultCredentials(state.vault.clone());
    let guard = state
        .command_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    build_status(&state.mail, &settings, call, &creds, guard.as_ref())
}

/// Ereignis `mail` mit dem Stand jedes eingetragenen Rufzeichens.
pub(crate) fn emit_status_blocking(app: &AppHandle) {
    let state = app.state::<AppState>();
    for c in settings_of(&state).calls {
        emit_call_status_blocking(app, &c.call);
    }
}

/// Ereignis `mail` mit dem Stand von `call`.
pub(crate) fn emit_call_status_blocking(app: &AppHandle, call: &str) {
    let state = app.state::<AppState>();
    let status = status_blocking(&state, call);
    let _ = app.emit(MAIL_EVENT, status);
}

/// Eintrag der Rufzeichen-Übersicht (Auswahl im Mail-Bereich, Seitenleiste).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailOverview {
    pub call: String,
    /// Mail-Zugang eingetragen (TCP-Host oder Funk).
    pub configured: bool,
    /// Ungelesene persönliche Mails beider Konten (`unread_prbox + unread_winlink`).
    pub unread: i64,
    /// Ungelesene der PR-Box.
    pub unread_prbox: i64,
    /// Ungelesene des Winlink-Kontos (0 bei geschlossener Regel).
    pub unread_winlink: i64,
    /// Ein Abgleich dieses Rufzeichens läuft.
    pub running: bool,
    /// Winlink wirksam eingerichtet („Winlink nutzen“ an und freigegeben).
    pub winlink: bool,
    /// Winlink-Konto in der Oberfläche zeigen (wirksam an oder Mails/Abgleich vorhanden).
    pub winlink_visible: bool,
}

/// Übersicht aller eigenen Rufzeichen: Standard-Rufzeichen zuerst, dann in
/// der Reihenfolge der Einstellungen. Ohne Datenbank sind die Zähler 0.
pub fn overview_in(
    shared: &MailShared,
    settings: &Settings,
    store: Option<&Store>,
) -> Vec<MailOverview> {
    let default = settings.default_call().map(call_without_ssid);
    let mut calls: Vec<&hamterm_app::own_calls::CallSettings> = settings.calls.iter().collect();
    calls.sort_by_key(|c| Some(call_without_ssid(&c.call)) != default);
    calls
        .into_iter()
        .map(|c| {
            let call = call_without_ssid(&c.call);
            // Wirksame Regel (Hauptschalter der Notfallfunktionen).
            let gate = settings.emergency_on();
            let enabled = settings.winlink_effective(&c.winlink).enabled;
            let unread_prbox = store.map_or(0, |s| {
                s.mail_of(&call).counts().map_or(0, |n| n.inbox_unread)
            });
            let wl_counts = store.and_then(|s| s.winlink_of(&call).counts().ok());
            let unread_winlink = if gate {
                wl_counts.as_ref().map_or(0, |n| n.inbox_unread)
            } else {
                0
            };
            let winlink_visible = gate
                && (enabled
                    || wl_counts
                        .as_ref()
                        .is_some_and(|n| n.inbox_unread > 0 || n.outbox > 0 || n.drafts > 0)
                    || store
                        .and_then(|s| s.winlink_of(&call).last_sync().ok().flatten())
                        .is_some());
            MailOverview {
                configured: c.mail.any_configured(),
                unread: unread_prbox + unread_winlink,
                unread_prbox,
                unread_winlink,
                running: shared.inner().of(&call).current.is_some(),
                winlink: enabled,
                winlink_visible,
                call,
            }
        })
        .collect()
}

/// Eingetragene Rufzeichen (aus `new`), deren Mail-Einstellungen sich
/// gegenüber `old` geändert haben (neu eingetragene zählen als geändert).
pub fn changed_mail_calls(old: &Settings, new: &Settings) -> Vec<String> {
    new.calls
        .iter()
        .filter(|c| old.mail_of(&c.call) != Some(&c.mail))
        .map(|c| call_without_ssid(&c.call))
        .collect()
}

/// Rufzeichen-Übersicht für die Oberfläche.
#[tauri::command]
pub async fn mail_overview(app: AppHandle) -> Result<Vec<MailOverview>, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let guard = state
            .command_store()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Ok(overview_in(&state.mail, &settings, guard.as_ref()))
    })
    .await
}

/// Führt `f` außerhalb des Haupt-Threads aus.
async fn blocking<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|e| format!("Mail-Zugriff abgebrochen: {e}"))?
}

/// Netzwerkzugriff eines Befehls mit eigener Datenbank-Verbindung.
fn with_net_store<T>(
    state: &AppState,
    f: impl FnOnce(&Store) -> Result<T, String>,
) -> Result<T, String> {
    let store = open_net_store(state.config_dir.as_path(), state.store_error())?;
    f(&store)
}

// ------------------------------------------------------------ Befehle

/// Liste eines Kontos (ohne Angabe: PR-Box) ohne Text, neueste zuerst;
/// `board` nur für Rubriken (Winlink hat keine).
pub fn list_in(
    store: &Store,
    call: &str,
    account: Option<StoreAccount>,
    folder: MailFolder,
    board: &str,
    filter: &str,
) -> Result<Vec<MailMessage>, String> {
    match account.unwrap_or_default() {
        StoreAccount::Winlink if folder == MailFolder::Board => Ok(Vec::new()),
        StoreAccount::Winlink => store.winlink_of(call).list(folder, filter, LIST_LIMIT),
        StoreAccount::PrBox => {
            let board = if folder == MailFolder::Board {
                board
            } else {
                ""
            };
            store.mail_of(call).list(folder, board, filter, LIST_LIMIT)
        }
    }
}

/// Alle Mails eines Ordners bzw. einer Rubrik eines Kontos (ohne Angabe:
/// PR-Box) lokal als gelesen; liefert die Anzahl.
pub fn mark_all_read_in(
    store: &Store,
    call: &str,
    account: Option<StoreAccount>,
    folder: MailFolder,
    board: &str,
) -> Result<usize, String> {
    match account.unwrap_or_default() {
        StoreAccount::Winlink if folder == MailFolder::Board => Ok(0),
        StoreAccount::Winlink => store.winlink_of(call).mark_all_read(folder),
        StoreAccount::PrBox => {
            let board = if folder == MailFolder::Board {
                board
            } else {
                ""
            };
            store.mail_of(call).mark_all_read(folder, board)
        }
    }
}

/// Liste ohne Text, neueste zuerst; `board` nur für Rubriken; `account`
/// fehlt = PR-Box.
#[tauri::command]
pub async fn mail_list(
    state: State<'_, AppState>,
    call: String,
    folder: MailFolder,
    board: String,
    filter: String,
    account: Option<StoreAccount>,
) -> Result<Vec<MailMessage>, String> {
    let call = mail_call_in(&settings_of(&state), &call)?;
    db_call(&state, move |s| {
        list_in(s, &call, account, folder, &board, &filter)
    })
    .await
}

/// Zahl der Mail-Einträge eines Rufzeichens (für die Rückfrage vor dem
/// Löschen des Rufzeichens). Ein nicht eingetragenes Rufzeichen hat keine.
#[tauri::command]
pub async fn mail_count_call(state: State<'_, AppState>, call: String) -> Result<usize, String> {
    db_call(&state, move |s| s.mail_count_call(&call)).await
}

/// Eine Mail samt Text; einen Rubrik-Artikel ohne Text holt hamterm dabei
/// aus der Box (eigene kurze Verbindung).
#[tauri::command]
pub async fn mail_get(app: AppHandle, id: i64, net: Option<bool>) -> Result<MailMessage, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let m = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_view(id)?.ok_or_else(|| MSG_NOT_FOUND.to_string())
        })?;
        // `net` = false: nur die Datenbank (z. B. über Funk geholter Beitrag
        // ohne nutzbares TCP), kein NNTP.
        if m.body.is_some() || m.folder != MailFolder::Board || net == Some(false) {
            return Ok(m);
        }
        let settings = settings_of(&state);
        net_allowed(state.restore_flag())?;
        with_net_store(&state, |s| {
            get_with_fetch(s, &settings, state.restore_flag(), id)?;
            s.mail_view(id)?.ok_or_else(|| MSG_NOT_FOUND.to_string())
        })
    })
    .await
}

/// Anhang einer Mail speichern; ohne `path` in den Download-Ordner.
#[tauri::command]
pub async fn mail_attachment_save(
    app: AppHandle,
    id: i64,
    index: u32,
    path: Option<String>,
) -> Result<String, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let (a, data) =
            crate::commands::with_db(state.command_store(), state.store_error(), |s| {
                attachment_of(s, id, index)
            })?;
        save_attachment_in(&settings_of(&state), &a.name, &data, path.as_deref())
    })
    .await
}

/// Bildvorschau eines Anhangs (`data:`-URL).
#[tauri::command]
pub async fn mail_attachment_preview(
    app: AppHandle,
    id: i64,
    index: u32,
) -> Result<String, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let (a, data) =
            crate::commands::with_db(state.command_store(), state.store_error(), |s| {
                attachment_of(s, id, index)
            })?;
        preview_of(&a, &data)
    })
    .await
}

#[tauri::command]
pub async fn mail_mark_read(app: AppHandle, id: i64, read: bool) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let wl = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            mark_read_in(s, id, read)
        })?;
        if let Some(call) = wl {
            crate::winlink::emit_status(app, &call);
        }
        emit_status_blocking(app);
        Ok(())
    })
    .await
}

/// Alle Mails eines Ordners bzw. einer Rubrik lokal als gelesen; liefert die Anzahl.
#[tauri::command]
pub async fn mail_mark_all_read(
    app: AppHandle,
    call: String,
    folder: MailFolder,
    board: String,
    account: Option<StoreAccount>,
) -> Result<usize, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&settings_of(&state), &call)?;
        let n = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            mark_all_read_in(s, &call, account, folder, &board)
        })?;
        // Zähler des Winlink-Kontos (eigenes Ereignis); PR-Box-Stand wie
        // bisher (Übersicht mit den Ungelesenen beider Konten).
        if account == Some(StoreAccount::Winlink) {
            crate::winlink::emit_status(app, &call);
        }
        emit_status_blocking(app);
        Ok(n)
    })
    .await
}

/// Originalkopf einer Mail (Posteingang/Rubrik). Fehlt er bei einem
/// Rubrik-Artikel, holt hamterm den Artikel dafür erneut (Netz).
#[tauri::command]
pub async fn mail_headers(app: AppHandle, id: i64) -> Result<String, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let stored = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_raw_headers(id)?
                .ok_or_else(|| MSG_NOT_FOUND.to_string())
        })?;
        if !stored.is_empty() {
            return Ok(stored);
        }
        // Konto des Rufzeichens, dem die Mail gehört.
        let own = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            Ok(s.mail_get(id)?.ok_or(MSG_NOT_FOUND)?.own_call)
        })?;
        let acc = account_of(&settings_of(&state), &own)?;
        net_allowed(state.restore_flag())?;
        with_net_store(&state, |s| sync::article_headers(&acc, s, id))
    })
    .await
}

/// Verteiler des jüngsten eigenen Beitrags an die Rubrik (Kurzname); leer, wenn keiner.
#[tauri::command]
pub async fn mail_last_dist(
    state: State<'_, AppState>,
    call: String,
    board: String,
) -> Result<String, String> {
    let call = mail_call_in(&settings_of(&state), &call)?;
    db_call(&state, move |s| {
        Ok(s.mail_of(&call).last_dist(&board)?.unwrap_or_default())
    })
    .await
}

/// Lokal löschen (persönlich: beim nächsten Abgleich auch in der Box).
/// Stößt keinen Abgleich an.
#[tauri::command]
pub async fn mail_delete(app: AppHandle, id: i64) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let wl = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            delete_in(&state.mail, s, id)
        })?;
        if let Some(call) = wl {
            crate::winlink::emit_status(app, &call);
        }
        emit_status_blocking(app);
        Ok(())
    })
    .await
}

/// Stand beider Konten von `call` melden (Zähler der Entwürfe).
fn emit_both(app: &AppHandle, call: &str) {
    emit_status_blocking(app);
    crate::winlink::emit_status(app, call);
}

/// Entwurf speichern (`id` fehlt: neu); `account` fehlt = PR-Box. Liefert
/// die Kennung. Nur lokal, stößt keinen Abgleich an.
#[tauri::command]
pub async fn mail_draft_save(
    app: AppHandle,
    call: String,
    account: Option<StoreAccount>,
    id: Option<i64>,
    draft: DraftData,
) -> Result<i64, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&settings_of(&state), &call)?;
        let id = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            draft_save_in(s, &call, account.unwrap_or_default(), id, &draft)
        })?;
        emit_both(app, &call);
        Ok(id)
    })
    .await
}

/// Entwurf zum Öffnen im Schreibfenster.
#[tauri::command]
pub async fn mail_draft_get(app: AppHandle, id: i64) -> Result<MailDraft, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            draft_get_in(s, id)
        })
    })
    .await
}

/// Entwurf löschen (nach dem Senden oder von Hand).
#[tauri::command]
pub async fn mail_draft_delete(app: AppHandle, id: i64) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            let call = s.mail_get(id)?.map(|m| m.own_call).unwrap_or_default();
            draft_delete_in(&state.mail, s, id)?;
            Ok(call)
        })?;
        emit_both(app, &call);
        Ok(())
    })
    .await
}

/// Entwurf von `call` ins Konto `account` verschieben; `false`, wenn `id` kein Entwurf dieses Rufzeichens ist.
#[tauri::command]
pub async fn mail_draft_move(
    app: AppHandle,
    call: String,
    id: i64,
    account: StoreAccount,
) -> Result<bool, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&settings_of(&state), &call)?;
        let moved = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_draft_move(&call, id, account)
        })?;
        emit_both(app, &call);
        Ok(moved)
    })
    .await
}

/// Neue Mail in den Postausgang; stößt den Abgleich an. Liefert die Kennung.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn mail_queue(
    app: AppHandle,
    call: String,
    to: String,
    subject: String,
    body: String,
    attachments: Option<Vec<String>>,
    forward: Option<ForwardFrom>,
) -> Result<i64, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        validate_outgoing(&settings, &call, &to, &subject, &body)?;
        let mut files = read_attachments(attachments.as_deref().unwrap_or_default())?;
        let id = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            add_forwarded(s, forward.as_ref(), &mut files)?;
            queue_in(&settings, &call, s, &to, &subject, &body, &files)
        })?;
        emit_status_blocking(app);
        state.mail.wake_soft(&call);
        Ok(id)
    })
    .await
}

/// Schalter „verschlüsseln“ an eine Person: gewählter Schlüssel oder Grund
/// der Sperre.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailEncryptTarget {
    pub target: Option<PersonTarget>,
    pub blocked: Option<Blocked>,
}

pub fn encrypt_target_in(settings: &Settings, store: &Store, to: &str) -> MailEncryptTarget {
    match secure::person_target(settings, store, to) {
        Ok(t) => MailEncryptTarget {
            target: Some(t),
            blocked: None,
        },
        Err(b) => MailEncryptTarget {
            target: None,
            blocked: Some(b),
        },
    }
}

#[tauri::command]
pub async fn mail_encrypt_target(
    state: State<'_, AppState>,
    call: String,
    to: String,
) -> Result<MailEncryptTarget, String> {
    let settings = settings_of(&state);
    mail_call_in(&settings, &call)?;
    db_call(&state, move |s| Ok(encrypt_target_in(&settings, s, &to))).await
}

/// Verschlüsselte Mail prüfen, versiegeln und in den Postausgang legen. Die
/// fertige Mail wird im Zeichensatz der Box gespeichert und später
/// unverändert gesendet (nie neu verschlüsselt).
#[allow(clippy::too_many_arguments)]
pub fn queue_encrypted_in(
    settings: &Settings,
    call: &str,
    store: &Store,
    vault: &mut Vault,
    to: &str,
    subject: &str,
    body: &str,
    group: Option<&str>,
) -> Result<i64, String> {
    if !secure::emergency_on(settings) {
        return Err(secure::MSG_EMERGENCY_OFF.into());
    }
    validate_outgoing(settings, call, to, subject, body)?;
    let group = group.map(crate::commands::group_id_from_hex).transpose()?;
    let now = u32::try_from(chrono::Utc::now().timestamp()).unwrap_or(u32::MAX);
    let env = secure::seal_outgoing(
        settings,
        call,
        store,
        vault,
        to.trim(),
        subject.trim(),
        body,
        group,
        now,
    )?;
    let raw = hamterm_app::mail::parse::encode_text(&env, charset_of(settings, call));
    store
        .mail_of(call)
        .queue_encrypted(to.trim(), subject.trim(), body, &raw)
}

#[tauri::command]
pub async fn mail_queue_encrypted(
    app: AppHandle,
    call: String,
    to: String,
    subject: String,
    body: String,
    group: Option<String>,
) -> Result<i64, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        let id = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            let mut v = lock_vault(&state.vault)?;
            queue_encrypted_in(
                &settings,
                &call,
                s,
                &mut v,
                &to,
                &subject,
                &body,
                group.as_deref(),
            )
        })?;
        emit_status_blocking(app);
        state.mail.wake_soft(&call);
        Ok(id)
    })
    .await
}

/// Ergebnis des Entschlüsselns für den Leser (Fehler als Code).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MailDecryptResult {
    pub mail: Option<Decrypted>,
    pub error: Option<OpenError>,
}

/// Öffnet die Mail `id` mit dem Stationsschlüssel des Rufzeichens, dem sie
/// gehört (nie mit dem eines anderen).
pub fn decrypt_in(store: &Store, vault: &mut Vault, id: i64) -> Result<MailDecryptResult, String> {
    let m = store.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?;
    Ok(match secure::decrypt_mail(store, vault, &m.own_call, &m) {
        Ok(d) => MailDecryptResult {
            mail: Some(d),
            error: None,
        },
        Err(e) => MailDecryptResult {
            mail: None,
            error: Some(e),
        },
    })
}

/// Empfangene verschlüsselte Mail öffnen (jedes Mal aus der Rohfassung).
#[tauri::command]
pub async fn mail_decrypt(app: AppHandle, id: i64) -> Result<MailDecryptResult, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            let mut v = lock_vault(&state.vault)?;
            decrypt_in(s, &mut v, id)
        })
    })
    .await
}

/// Mail im Postausgang ändern (löscht den Fehlertext); stößt nichts an.
#[tauri::command]
pub async fn mail_update_outbox(
    app: AppHandle,
    id: i64,
    to: String,
    subject: String,
    body: String,
) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        // Heimat-Box und Zeichensatz des Rufzeichens, dem die Mail gehört.
        let m = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            Ok(s.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?)
        })?;
        if m.account == StoreAccount::Winlink {
            return Err(MSG_WINLINK_NOT_EDITABLE.into());
        }
        let own = m.own_call;
        validate_outgoing(&settings, &own, &to, &subject, &body)?;
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            update_outbox(
                &state.mail,
                s,
                id,
                &to,
                &subject,
                &body,
                charset_of(&settings, &own),
            )
        })?;
        emit_status_blocking(app);
        Ok(())
    })
    .await
}

/// Weg aus der Oberfläche (`"tcp"` / `"radio"`).
fn route_of(route: &str) -> Result<SyncRoute, String> {
    match route {
        "tcp" => Ok(SyncRoute::Tcp),
        "radio" => Ok(SyncRoute::Radio),
        r => Err(format!("Unbekannter Weg: {r}")),
    }
}

/// Prüft „Jetzt abgleichen“ (ohne Weg: irgendein Weg) gegen die Einstellungen.
pub fn sync_now_check(m: &MailSettings, route: Option<SyncRoute>) -> Result<(), String> {
    match route {
        Some(SyncRoute::Tcp) if !m.tcp_ready() => Err(MSG_TCP_OFF.into()),
        Some(SyncRoute::Radio) if !m.radio_ready() => Err(MSG_RADIO_OFF.into()),
        None if !m.tcp_ready() && !m.radio_ready() => Err(MSG_MAIL_OFF.into()),
        _ => Ok(()),
    }
}

/// „Jetzt abgleichen“: weckt den Läufer; `route` `"tcp"`/`"radio"` = nur
/// dieser Weg, ohne = automatische Wahl ohne Wartezeit. Das Ergebnis kommt
/// als Ereignis `mail` (auch der Grund, falls nicht abgeglichen wurde).
#[tauri::command]
pub async fn mail_sync_now(
    app: AppHandle,
    call: String,
    route: Option<String>,
) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        let route = route.as_deref().map(route_of).transpose()?;
        sync_now_check(&mail_settings_of(&settings, &call), route)?;
        match route {
            // Ein Weg von Hand läuft auch nach einem laufenden Abgleich.
            Some(r) => wake_and_note(app, &settings, &call, WakeKind::Route(r)),
            // Läuft schon ein Abgleich, ist der Knopf erledigt (kein zweiter
            // Durchgang hinterher); neue Postausgangs-Mails wecken weiterhin.
            None if !state.mail.call_busy(&call) => {
                wake_and_note(app, &settings, &call, WakeKind::Button)
            }
            None => {}
        }
        Ok(())
    })
    .await
}

/// Weckruf von Hand; ist gerade ein anderes Rufzeichen dran, zeigt `call`
/// sofort „wartet …“.
fn wake_and_note(app: &AppHandle, settings: &Settings, call: &str, kind: WakeKind) {
    let state = app.state::<AppState>();
    if state.mail.wake_noting(settings, call, kind) {
        emit_call_status_blocking(app, call);
    }
}

/// Weg ein-/ausschalten wie im Einstellungsfenster (speichert die
/// Einstellungen). Liefert die neuen Einstellungen für die Oberfläche.
pub fn route_enabled_in(
    settings: &Settings,
    call: &str,
    route: SyncRoute,
    on: bool,
) -> Result<Settings, String> {
    let call = mail_call_in(settings, call)?;
    let mut s = settings.clone();
    let m = s
        .mail_of_mut(&call)
        .ok_or_else(|| format!("Rufzeichen {call} ist nicht eingetragen"))?;
    match route {
        SyncRoute::Tcp => {
            if on && m.host.trim().is_empty() {
                return Err("TCP-Weg ist nicht eingerichtet (Host fehlt)".into());
            }
            m.tcp_enabled = on;
        }
        SyncRoute::Radio => {
            if on && !m.radio_configured() {
                return Err("Funkweg ist nicht eingerichtet (Box-Rufzeichen fehlt)".into());
            }
            m.radio.enabled = on;
        }
    }
    m.validate()?;
    Ok(s)
}

#[tauri::command]
pub async fn mail_route_set_enabled(
    app: AppHandle,
    call: String,
    route: String,
    on: bool,
) -> Result<Settings, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let r = route_of(&route)?;
        let s = route_enabled_in(&settings_of(&state), &call, r, on)?;
        // Löscht nie Mails.
        crate::commands::apply_settings_blocking(&state, s.clone())?;
        // Die Oberfläche übernimmt den neuen Stand, damit ihr nächstes
        // Speichern den Schalter nicht mit altem Stand überschreibt.
        let _ = app.emit(SETTINGS_EVENT, &s);
        emit_status_blocking(app);
        Ok(s)
    })
    .await
}

/// „Abbrechen“ des Funk-Abgleichs von `call` (an der Box `Q`, dann
/// trennen); während des TCP-Teils eines Durchgangs entfällt der Funk-Teil.
/// Ohne laufenden Abgleich dieses Rufzeichens ohne Wirkung; andere
/// Rufzeichen laufen weiter.
#[tauri::command]
pub fn mail_radio_abort(state: State<'_, AppState>, call: String) -> Result<(), String> {
    let call = mail_call_in(&settings_of(&state), &call)?;
    if state.mail.call_busy(&call) {
        state.mail.abort_radio(&call);
    }
    Ok(())
}

/// Inhalt einer Mail über Funk vormerken; `now` holt sofort über Funk (nur
/// Angefordertes, kein ganzer Abgleich).
#[tauri::command]
pub async fn mail_request_fetch(app: AppHandle, id: i64, now: bool) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        // Weg und Weckruf des Rufzeichens, dem die Mail gehört.
        let own = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            Ok(s.mail_get_visible(id)?.ok_or(MSG_NOT_FOUND)?.own_call)
        })?;
        if now {
            sync_now_check(
                &mail_settings_of(&settings_of(&state), &own),
                Some(SyncRoute::Radio),
            )?;
        }
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_set_fetch_pending(id, true)
        })?;
        if now {
            wake_and_note(app, &settings_of(&state), &own, WakeKind::Fetch);
        }
        Ok(())
    })
    .await
}

/// Vormerkung „über Funk holen“ einer Mail aufheben.
#[tauri::command]
pub async fn mail_cancel_fetch(app: AppHandle, id: i64) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_set_fetch_pending(id, false)
        })?;
        Ok(())
    })
    .await
}

/// Lücke einer Rubrik (ab `lo`) über Funk holen: nächster Block bzw. mit
/// `full` die ganze Lücke; `now` holt sofort über Funk (nur Angefordertes).
#[tauri::command]
pub async fn mail_request_gap(
    app: AppHandle,
    call: String,
    board: String,
    lo: i64,
    full: bool,
    now: bool,
) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        if now {
            sync_now_check(&mail_settings_of(&settings, &call), Some(SyncRoute::Radio))?;
        }
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_of(&call)
                .gap_want(&board, lo, if full { 2 } else { 1 })
        })?;
        if now {
            wake_and_note(app, &settings, &call, WakeKind::Fetch);
        }
        Ok(())
    })
    .await
}

/// Schätzung „Verzeichnis vollständig holen“ über Funk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FullEstimate {
    /// Titel unterhalb des ältesten lokalen (ohne lokale: Anzahl der Box).
    pub titles: i64,
    /// Geschätzte Funkzeit: ≈ 75 Byte je Titel bei 1200 Bd (≈ 80 Byte/s).
    pub seconds: i64,
}

/// Byte je Titel und effektive Rate bei 1200 Bd (Byte/s), Spec §7.4.
/// Festlegung: feste Schätzung statt Linkstatistik des Ports.
const TITLE_BYTES: i64 = 75;
const RATE_1200: i64 = 80;

/// Titel unter dem ältesten lokalen bzw. alle der Box und die Funkzeit dafür.
pub fn board_full_estimate(store: &Store, call: &str, board: &str) -> Result<FullEstimate, String> {
    let mail = store.mail_of(call);
    let titles = match mail.board_oldest_article(board)? {
        Some(oldest) => (oldest - 1).max(0),
        None => mail
            .groups()?
            .into_iter()
            .find(|g| g.name == board)
            .map_or(0, |g| g.article_count.max(0)),
    };
    Ok(FullEstimate {
        titles,
        seconds: titles * TITLE_BYTES / RATE_1200,
    })
}

/// Legt die Lücke `1..älteste-1` (ohne lokale Titel: `1..Anzahl`) zum
/// ganzen Holen an (`want` 2).
pub fn board_full_start_in(store: &Store, call: &str, board: &str) -> Result<FullEstimate, String> {
    let est = board_full_estimate(store, call, board)?;
    if est.titles <= 0 {
        return Err("Keine älteren Titel in der Box".into());
    }
    let mail = store.mail_of(call);
    mail.gap_add(board, 1, est.titles)?;
    mail.gap_want(board, 1, 2)?;
    Ok(est)
}

#[tauri::command]
pub async fn mail_board_full(
    state: State<'_, AppState>,
    call: String,
    board: String,
) -> Result<FullEstimate, String> {
    let call = mail_call_in(&settings_of(&state), &call)?;
    db_call(&state, move |s| board_full_estimate(s, &call, &board)).await
}

/// „Verzeichnis vollständig holen“ über Funk: Lücke anlegen, Funk-Abgleich starten.
#[tauri::command]
pub async fn mail_board_full_start(
    app: AppHandle,
    call: String,
    board: String,
) -> Result<FullEstimate, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        sync_now_check(&mail_settings_of(&settings, &call), Some(SyncRoute::Radio))?;
        let est = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            board_full_start_in(s, &call, &board)
        })?;
        state.mail.wake_route(&call, SyncRoute::Radio);
        Ok(est)
    })
    .await
}

/// Lücken einer Rubrik, aufsteigend.
#[tauri::command]
pub async fn mail_gaps(
    state: State<'_, AppState>,
    call: String,
    board: String,
) -> Result<Vec<MailGap>, String> {
    let call = mail_call_in(&settings_of(&state), &call)?;
    db_call(&state, move |s| s.mail_of(&call).gaps(&board)).await
}

/// Anmeldung an der Box aus Optionen → Mail → Funk (Anmeldung des Box-Kontakts
/// für das Mail-Rufzeichen; das Passwort setzt die Oberfläche mit
/// `set_station_secret`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RadioLogin {
    pub login_method: LoginMethod,
    pub login_user: String,
    /// Eigenes Rufzeichen, dem die Anmeldung gilt (Pflicht, kein Ausweichen auf ein Standard-Rufzeichen).
    pub own_call: String,
}

/// Name des Ereignisses mit Hinweisen beim Speichern des Funkwegs (`Vec<String>`).
pub const MAIL_HINTS_EVENT: &str = "mail_hints";

/// Nach dem Speichern der Einstellungen: bei geändertem Funkweg die Knoten
/// als Kontakt Typ Digi anlegen (Hinweise für Kontakte anderen Typs) und den
/// Box-Kontakt (Typ Mailbox), falls es keinen gibt; mit `login` dessen
/// Anmeldung für das Mail-Rufzeichen `own` setzen.
pub fn radio_contacts_in(
    store: &Store,
    old: &MailSettings,
    new: &MailSettings,
    login: Option<&RadioLogin>,
    own: &str,
) -> Result<Vec<String>, String> {
    if !new.radio_configured() {
        return Ok(Vec::new());
    }
    let norm = |s: &str| s.trim().to_ascii_uppercase();
    let changed = norm(&old.radio.via) != norm(&new.radio.via)
        || norm(&old.radio.box_call) != norm(&new.radio.box_call);
    if !changed && login.is_none() {
        return Ok(Vec::new());
    }
    let route = parse_route(&new.radio.via, &new.radio.box_call)?;
    let mut notes = ensure_route_contacts(store, &route)?;
    // Anmeldung des Box-Kontakts für das Mail-Rufzeichen setzen.
    let set_login = |call: &str| -> Result<(), String> {
        let Some(l) = login else {
            return Ok(());
        };
        if own.trim().is_empty() {
            return Err("kein Mail-Rufzeichen eingetragen".into());
        }
        let user = l.login_user.trim().to_string();
        let current = store.station_login(call, own)?;
        if current
            .as_ref()
            .is_some_and(|c| c.login_method == l.login_method && c.login_user == user)
        {
            return Ok(());
        }
        store.save_station_login(&StationLogin {
            call: call.to_string(),
            own_call: own.to_string(),
            login_user: user,
            login_method: l.login_method,
            login_auto: current.is_none_or(|c| c.login_auto),
        })
    };
    match store.station(route.target())? {
        None => {
            store.save_station(
                &Station {
                    call: route.target().to_string(),
                    kind: StationKind::Mailbox,
                    ..Default::default()
                },
                None,
            )?;
            set_login(route.target())?;
        }
        Some(st) => {
            set_login(&st.call)?;
            // Vorhandenen Kontakt nicht still ändern: Hinweis, wenn die
            // Anmelde-Automatik ihn so nicht bedient.
            let l = if own.trim().is_empty() {
                None
            } else {
                store.station_login(&st.call, own)?
            };
            if let Some(l) = l.filter(|l| l.login_method != LoginMethod::None) {
                if st.kind == StationKind::User {
                    notes.push(format!(
                        "{} ist als Kontakt vom Typ Benutzer eingetragen – für die automatische Anmeldung muss er Typ Mailbox sein",
                        st.call
                    ));
                } else if !l.login_auto {
                    notes.push(format!(
                        "Beim Kontakt {} ist die automatische Anmeldung ausgeschaltet – über Funk meldet sich hamterm dann nicht an der Box an",
                        st.call
                    ));
                }
            }
        }
    }
    Ok(notes)
}

#[tauri::command]
pub async fn mail_status(app: AppHandle, call: String) -> Result<MailStatus, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&settings_of(&state), &call)?;
        Ok(status_blocking(&state, &call))
    })
    .await
}

/// Bekannte Rubriken; mit `refresh` vorher die Liste der Box holen (`LIST`).
#[tauri::command]
pub async fn mail_groups(
    app: AppHandle,
    call: String,
    refresh: bool,
) -> Result<Vec<MailGroup>, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        if refresh {
            let acc = account_of(&settings, &call)?;
            net_allowed(state.restore_flag())?;
            with_net_store(&state, |s| sync::list_groups(&acc, s))
        } else {
            crate::commands::with_db(state.command_store(), state.store_error(), |s| {
                s.mail_of(&call).groups()
            })
        }
    })
    .await
}

/// Abonnieren (Höchstalter für den ersten Abruf, 1–3650 Tage) oder
/// abbestellen. Ein neues Abo stößt den Abgleich an.
#[tauri::command]
pub async fn mail_subscribe(
    app: AppHandle,
    call: String,
    name: String,
    subscribed: bool,
    max_age_days: u32,
) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("Rubrik fehlt".into());
        }
        let age = max_age_days.clamp(MAX_AGE_RANGE.0, MAX_AGE_RANGE.1);
        let call = mail_call_in(&settings_of(&state), &call)?;
        crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            s.mail_of(&call).subscribe(&name, subscribed, age, now_ms())
        })?;
        emit_status_blocking(app);
        if subscribed {
            state.mail.wake_soft(&call);
        }
        Ok(())
    })
    .await
}

/// „Ältere laden“: Köpfe der älteren Artikel einer Rubrik; liefert die Anzahl.
#[tauri::command]
pub async fn mail_load_older(app: AppHandle, call: String, group: String) -> Result<u32, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let acc = account_of(&settings, &mail_call_in(&settings, &call)?)?;
        net_allowed(state.restore_flag())?;
        let n = with_net_store(&state, |s| sync::load_older(&acc, s, &group))?;
        emit_status_blocking(app);
        Ok(n)
    })
    .await
}

/// „Verbindung prüfen“: POP3-Anmeldung und QUIT (ändert nichts); liefert die
/// Anzahl Mails in der Box. Darf (Knopfdruck) nach dem Entsperren fragen.
#[tauri::command]
pub async fn mail_check_login(app: AppHandle, call: String) -> Result<u32, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let acc = account_of(&settings, &mail_call_in(&settings, &call)?)?;
        let pass = lock_vault(&state.vault)?
            .get(&acc.user, SecretKind::Mail)?
            .filter(|p| !p.is_empty())
            .ok_or(MSG_NO_PASSWORD)?;
        let _guard = begin_sync(&state.mail.running, state.restore_flag())?;
        sync::check_login(&acc, &pass).map_err(|e| format!("POP3: {e}"))
    })
    .await
}

/// 7plus-Stand einer Mail: Kopf der ersten 7plus-Stelle und schon
/// abgelegte Teile; `None` = keine 7plus-Mail. Legt nichts ab.
#[tauri::command]
pub async fn sevenplus_check(app: AppHandle, id: i64) -> Result<Option<SevenPlusInfo>, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let parts = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            sevenplus_parts(s, &settings, id)
        })?;
        Ok(sevenplus_check_in(&settings, &parts))
    })
    .await
}

/// Alle 7plus-Teile einer Mail im Download-Ordner ablegen; sind alle Teile
/// des Satzes da, wird die Datei zusammengesetzt. Je Teil ein Stand.
#[tauri::command]
pub async fn sevenplus_collect(app: AppHandle, id: i64) -> Result<Vec<SevenPlusInfo>, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = settings_of(&state);
        let parts = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            sevenplus_parts(s, &settings, id)
        })?;
        Ok(sevenplus_collect_in(&settings, &parts))
    })
    .await
}

/// Plan für „Datei als 7plus senden“ (Name, Größe, Zeilen, Teile).
#[tauri::command]
pub async fn sevenplus_plan(path: String, lines: Option<u16>) -> Result<SevenPlusPlan, String> {
    tauri::async_runtime::spawn_blocking(move || sevenplus_plan_file(Path::new(&path), lines))
        .await
        .map_err(|e| format!("Dateizugriff abgebrochen: {e}"))?
}

/// Datei als 7plus in den Postausgang: je Teil eine Mail (Rohbytes, die
/// SMTP unverändert sendet); stößt den Abgleich an.
#[tauri::command]
pub async fn sevenplus_send(
    app: AppHandle,
    call: String,
    path: String,
    to: String,
    lines: Option<u16>,
) -> Result<SevenPlusQueued, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        // Datei lesen und kodieren ohne Sperre der Befehls-Verbindung.
        let settings = settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        let set = sevenplus_prepare(&settings, &call, Path::new(&path), &to, lines)?;
        let q = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            sevenplus_queue(s, &call, &to, &set)
        })?;
        emit_status_blocking(app);
        state.mail.wake_soft(&call);
        Ok(q)
    })
    .await
}

#[cfg(test)]
mod attach_tests {
    use super::*;
    use hamterm_app::settings::MailCharset;

    /// Anhänge: nur an Personen, Größengrenze, Bearbeiten im Postausgang
    /// behält die Anhänge.
    #[test]
    fn queue_with_attachments_personal_only_and_editable() {
        let dir = std::env::temp_dir().join(format!("ht-att-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("bild.png");
        std::fs::write(&f, [0x89, b'P', b'N', b'G', 1, 2, 3]).unwrap();
        let p = f.to_string_lossy().into_owned();
        let info = files_info(std::slice::from_ref(&p)).unwrap();
        assert_eq!((info[0].name.as_str(), info[0].size), ("bild.png", 7));
        assert!(files_info(&[dir.to_string_lossy().into_owned()]).is_err());

        let store = Store::open_memory().unwrap();
        let mut settings = Settings::default();
        settings.set_single_call("OE2WAO", 0);
        let files = read_attachments(std::slice::from_ref(&p)).unwrap();
        assert_eq!(
            queue_in(&settings, "OE2WAO", &store, "ALLE @ OE", "x", "y", &files).unwrap_err(),
            MSG_ATTACH_PERSONAL
        );
        let id = queue_in(
            &settings, "OE2WAO", &store, "OE1ABC", "Bild", "Hallo\n", &files,
        )
        .unwrap();
        let v = store.mail_view(id).unwrap().unwrap();
        assert_eq!(v.body.as_deref(), Some("Hallo\n"));
        assert_eq!(v.attachments[0].name, "bild.png");

        let shared = MailShared::default();
        update_outbox(
            &shared,
            &store,
            id,
            "OE1ABC @ OE1XAB",
            "Neu",
            "Geändert\n",
            MailCharset::Latin1,
        )
        .unwrap();
        let v = store.mail_view(id).unwrap().unwrap();
        assert_eq!(
            (v.subject.as_str(), v.body.as_deref()),
            ("Neu", Some("Geändert\n"))
        );
        assert_eq!(
            attachment_of(&store, id, 0).unwrap().1,
            [0x89, b'P', b'N', b'G', 1, 2, 3]
        );
        assert_eq!(
            update_outbox(
                &shared,
                &store,
                id,
                "ALLE @ OE",
                "Neu",
                "x",
                MailCharset::Latin1
            )
            .unwrap_err(),
            MSG_ATTACH_PERSONAL
        );

        // Weiterleiten: Anhang der Mail mitnehmen, auch zusammen mit Dateien.
        let fwd = ForwardFrom {
            id,
            indices: vec![0],
        };
        let mut mit = read_attachments(std::slice::from_ref(&p)).unwrap();
        add_forwarded(&store, Some(&fwd), &mut mit).unwrap();
        assert_eq!(mit.len(), 2);
        let w = queue_in(
            &settings, "OE2WAO", &store, "OE1XYZ", "Fwd: Neu", "x\n", &mit,
        )
        .unwrap();
        let v = store.mail_view(w).unwrap().unwrap();
        assert_eq!(v.attachments.len(), 2);
        assert_eq!(
            attachment_of(&store, w, 1).unwrap().1,
            [0x89, b'P', b'N', b'G', 1, 2, 3]
        );
        let mut leer = Vec::new();
        assert!(add_forwarded(
            &store,
            Some(&ForwardFrom {
                id,
                indices: vec![7]
            }),
            &mut leer
        )
        .is_err());
        add_forwarded(&store, None, &mut leer).unwrap();
        assert!(leer.is_empty());

        let big = dir.join("gross.bin");
        std::fs::write(&big, vec![0u8; (ATTACH_MAX + 1) as usize]).unwrap();
        let e = read_attachments(&[big.to_string_lossy().into_owned()]).unwrap_err();
        assert!(e.contains("zu groß"), "{e}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_app::mail::testbox::TestBox;
    use std::sync::Arc;

    /// Tresor-Attrappe: fester Wert oder Fehler.
    struct FakeCreds(Result<Option<&'static str>, &'static str>);

    impl Credentials for FakeCreds {
        fn secret(
            &self,
            call: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(kind, SecretKind::Mail);
            assert_eq!(call, "OE2WAO");
            match self.0 {
                Ok(v) => Ok(v.map(|s| Zeroizing::new(s.to_string()))),
                Err(e) => Err(e.to_string()),
            }
        }
    }

    fn settings_for(b: Option<&TestBox>) -> Settings {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO-1", 0);
        if let Some(b) = b {
            s.calls[0].mail.host = "127.0.0.1".into();
            s.calls[0].mail.tcp_enabled = true;
            s.calls[0].mail.pop3_port = b.pop3.port;
            s.calls[0].mail.smtp_port = b.smtp.port;
            s.calls[0].mail.nntp_port = b.nntp.port;
            s.calls[0].mail.home_bbs = "OE2XZR".into();
        }
        s
    }

    fn mail_raw(bid: &str) -> String {
        format!(
            "From: <oe1abc@oe1xab>\nTo: <oe2wao@oe2xzr>\nMessage-ID: <{bid}@OE1XAB>\n\
             Subject: Test {bid}\n\nText von {bid}\n"
        )
    }

    struct Run {
        result: Result<SyncReport, String>,
        events: Vec<MailStatus>,
    }

    fn run(
        shared: &MailShared,
        settings: &Settings,
        creds: &dyn Credentials,
        store: &Store,
        restoring: bool,
    ) -> Run {
        let events = Mutex::new(Vec::new());
        let emit = |s: MailStatus| events.lock().unwrap().push(s);
        let restore = AtomicBool::new(restoring);
        let call = settings.default_call().unwrap_or("").to_string();
        let m = settings.mail_of(&call).cloned().unwrap_or_default();
        let ctx = SyncCtx {
            shared,
            settings,
            call: &call,
            mail: &m,
            creds,
            store,
            restoring: &restore,
            emit: &emit,
        };
        let result = sync_once(&ctx, now_ms());
        Run {
            result,
            events: events.into_inner().unwrap(),
        }
    }

    #[test]
    fn next_due_and_wait() {
        // Fällig: letzter Versuch + Intervall; ohne Versuch Start + 10 s.
        assert_eq!(next_due_ms(Some(1_000), Some(0), 15), Some(1_000 + 900_000));
        assert_eq!(next_due_ms(None, Some(5_000), 15), Some(15_000));
        assert_eq!(next_due_ms(None, None, 15), None);
        assert_eq!(next_due_ms(Some(1_000), Some(0), 0), None, "Intervall aus");
        // Warten: bis zur Fälligkeit, höchstens 30 s, mindestens 1 s.
        assert_eq!(next_wait(0, Some(0), 15), TICK);
        assert_eq!(
            next_wait(900_000 - 12_000, Some(0), 15),
            Duration::from_secs(12)
        );
        assert_eq!(
            next_wait(900_000 - 200, Some(0), 15),
            Duration::from_secs(1)
        );
        assert_eq!(next_wait(900_000 + 5, Some(0), 15), TICK, "überfällig");
        assert_eq!(next_wait(0, None, 15), TICK);
    }

    #[test]
    fn is_due_table() {
        const M: i64 = 60_000;
        let now = 100 * M;
        // (last, started, interval) → erwartet
        type Case = (Option<i64>, Option<i64>, u32, bool);
        let cases: &[Case] = &[
            (None, None, 15, true),
            (None, Some(now), 15, false),
            (None, Some(now - 10_000), 15, true),
            (Some(now - 15 * M), None, 15, true),
            (Some(now - 15 * M + 1), None, 15, false),
            (Some(now - 60 * M), None, 15, true),
            (None, None, 0, false),
            (Some(now - 5 * M), None, 5, true),
            // Uhr zurückgestellt: nicht fällig, aber kein Überlauf
            (Some(now + 10 * M), None, 5, false),
            (Some(i64::MIN), None, 5, true),
        ];
        for &(last, started, interval, want) in cases {
            assert_eq!(
                is_due(now, last, started, interval),
                want,
                "{last:?} {started:?} {interval}"
            );
        }
    }

    #[test]
    fn gate_blocks_second_sync_and_restore() {
        let running = AtomicBool::new(false);
        let restoring = AtomicBool::new(false);
        let g = begin_sync(&running, &restoring).unwrap();
        assert_eq!(
            begin_sync(&running, &restoring).err().as_deref(),
            Some(MSG_SYNC_RUNNING)
        );
        drop(g);
        assert!(!running.load(Ordering::SeqCst));
        restoring.store(true, Ordering::SeqCst);
        assert_eq!(
            begin_sync(&running, &restoring).err().as_deref(),
            Some(MSG_RESTORING)
        );
        // abgewiesen: Sperre wieder frei
        assert!(!running.load(Ordering::SeqCst));
    }

    #[test]
    fn restore_refused_while_sync_runs() {
        let shared = MailShared::default();
        assert!(mail_idle(&shared).is_ok());
        let restoring = AtomicBool::new(false);
        let g = begin_sync(&shared.running, &restoring).unwrap();
        assert_eq!(
            mail_idle(&shared).err().as_deref(),
            Some(MSG_RESTORE_WHILE_SYNC)
        );
        drop(g);
        assert!(mail_idle(&shared).is_ok());
    }

    #[test]
    fn guard_released_after_panic() {
        let running = AtomicBool::new(false);
        let restoring = AtomicBool::new(false);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _g = begin_sync(&running, &restoring).unwrap();
            panic!("Test");
        }));
        assert!(r.is_err());
        assert!(!running.load(Ordering::SeqCst));
    }

    #[test]
    fn wait_wake_stop() {
        let shared = Arc::new(MailShared::default());
        assert_eq!(shared.wait(Duration::from_millis(10)), Wake::Timeout);
        shared.wake("OE2WAO");
        assert_eq!(
            shared.wait(Duration::from_secs(5)),
            Wake::Woken(vec![("OE2WAO".into(), WakeKind::Button)])
        );
        // Weckruf verbraucht
        assert_eq!(shared.wait(Duration::from_millis(10)), Wake::Timeout);
        let s2 = shared.clone();
        let t = std::thread::spawn(move || s2.wait(Duration::from_secs(10)));
        std::thread::sleep(Duration::from_millis(50));
        shared.stop();
        assert_eq!(t.join().unwrap(), Wake::Stop);
    }

    #[test]
    fn sync_refused_without_host_password_or_vault() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let b = TestBox::start("OE2WAO", "geheim");
        let on = settings_for(Some(&b));

        let r = run(
            &shared,
            &settings_for(None),
            &FakeCreds(Ok(Some("x"))),
            &store,
            false,
        );
        assert_eq!(r.result.err().as_deref(), Some(MSG_NO_HOST));
        assert!(r.events.is_empty());

        let r = run(&shared, &on, &FakeCreds(Ok(None)), &store, false);
        assert_eq!(r.result.err().as_deref(), Some(MSG_NO_PASSWORD));
        let r = run(&shared, &on, &FakeCreds(Ok(Some(""))), &store, false);
        assert_eq!(r.result.err().as_deref(), Some(MSG_NO_PASSWORD));

        let locked = FakeCreds(Err(hamterm_app::vault::MSG_TRANSIENT));
        let r = run(&shared, &on, &locked, &store, false);
        assert!(r.result.unwrap_err().contains("Schlüsselbund gesperrt"));
        let st = build_status(&shared, &on, "OE2WAO", &locked, Some(&store));
        assert!(!st.has_password);
        assert!(st.note.unwrap().contains("Schlüsselbund gesperrt"));

        let r = run(&shared, &on, &FakeCreds(Ok(Some("geheim"))), &store, true);
        assert_eq!(r.result.err().as_deref(), Some(MSG_RESTORING));
        assert!(r.events.is_empty());
        // nichts versucht: Box unberührt
        assert!(!b.pop_login_ok());
        assert!(shared.last_attempt_ms().is_none());
    }

    #[test]
    fn sync_once_against_testbox() {
        let b = TestBox::start("OE2WAO", "geheim");
        b.add_mail("M1", &mail_raw("M1"));
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let settings = settings_for(Some(&b));
        let creds = FakeCreds(Ok(Some("geheim")));
        store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Hallo", "Text\n")
            .unwrap();

        let r = run(&shared, &settings, &creds, &store, false);
        let rep = r.result.unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.new_personal, 1);
        assert_eq!(rep.sent, 1);
        assert_eq!(b.received().len(), 1);

        // Ereignisse: Beginn (läuft, Postausgang 1), Fortschritt POP3 0/1 und
        // 1/1 (Mail schon gespeichert), SMTP 0/1 (neuer Schritt), Ende.
        assert_eq!(r.events.len(), 5, "{:?}", r.events);
        assert!(r.events[0].running);
        assert_eq!(r.events[0].progress, None);
        assert_eq!(
            r.events[0].next_ms, None,
            "kein Countdown während des Abgleichs"
        );
        assert_eq!(r.events[0].counts.outbox, 1);
        assert!(r.events[0].has_password && r.events[0].enabled);
        let p = |phase, done, total| {
            Some(SyncProgress {
                phase,
                done,
                total,
                mail_id: None,
            })
        };
        assert_eq!(r.events[1].progress, p(SyncPhase::Pop3, 0, 1));
        assert_eq!(r.events[1].counts.inbox_unread, 0);
        assert_eq!(r.events[2].progress, p(SyncPhase::Pop3, 1, 1));
        assert!(r.events[2].running);
        assert_eq!(
            r.events[2].counts.inbox_unread, 1,
            "Liste füllt sich laufend"
        );
        assert_eq!(r.events[3].progress, p(SyncPhase::Smtp, 0, 1));
        let end = &r.events[4];
        assert!(!end.running);
        assert_eq!(end.progress, None);
        assert_eq!(
            end.next_ms,
            shared.last_attempt_ms().map(|t| t + 15 * 60_000),
            "Countdown ab dem letzten Versuch"
        );
        assert_eq!(end.counts.outbox, 0);
        assert_eq!(end.last_report.as_ref(), Some(&rep));
        assert_eq!(end.last_ok_ms, Some(rep.finished_ms));
        assert!(end.note.is_none());
        assert!(!shared.is_running());
        assert!(shared.last_attempt_ms().is_some());

        // Status ist als JSON für die Oberfläche lesbar (keine Passwörter)
        let json = serde_json::to_string(end).unwrap();
        assert!(json.contains("\"running\":false"));
        assert!(!json.contains("geheim"));
    }

    #[test]
    fn sync_errors_keep_last_ok_and_report_them() {
        let b = TestBox::start("OE2WAO", "geheim");
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let settings = settings_for(Some(&b));
        let ok = run(
            &shared,
            &settings,
            &FakeCreds(Ok(Some("geheim"))),
            &store,
            false,
        );
        let first_ok = ok.result.unwrap().finished_ms;
        b.set_locked(true);
        let r = run(
            &shared,
            &settings,
            &FakeCreds(Ok(Some("geheim"))),
            &store,
            false,
        );
        let rep = r.result.unwrap();
        assert!(
            rep.errors.iter().any(|e| e.starts_with("POP3:")),
            "{:?}",
            rep.errors
        );
        let end = r.events.last().unwrap();
        assert_eq!(end.last_ok_ms, Some(first_ok));
        assert_eq!(end.last_report.as_ref(), Some(&rep));
    }

    #[test]
    fn last_sync_survives_restart() {
        let b = TestBox::start("OE2WAO", "geheim");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        let settings = settings_for(Some(&b));
        let creds = FakeCreds(Ok(Some("geheim")));
        let first = run(&MailShared::default(), &settings, &creds, &store, false);
        let done = first.result.unwrap().finished_ms;
        drop(store);
        // Neuer Programmstart: frischer Zustand, gleiche Datenbank.
        let store = Store::open(&path).unwrap();
        let st = build_status(
            &MailShared::default(),
            &settings,
            "OE2WAO",
            &creds,
            Some(&store),
        );
        assert_eq!(st.last_ok_ms, Some(done));
        // Ohne Datenbank: unbekannt.
        let st = build_status(&MailShared::default(), &settings, "OE2WAO", &creds, None);
        assert_eq!(st.last_ok_ms, None);
    }

    #[test]
    fn outgoing_is_validated() {
        let mut s = settings_for(None);
        s.calls[0].mail.home_bbs = "OE2XZR".into();
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", "Hallo", "x").is_ok());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC @ OE1XAB", "Hallo", "x").is_ok());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1 ABC", "Hallo", "x")
            .unwrap_err()
            .contains("ungültig"));
        assert_eq!(
            validate_outgoing(&s, "OE2WAO", "OE1ABC", "  ", "x").unwrap_err(),
            "Betreff fehlt"
        );
        let long = "ä".repeat(81);
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", &long, "x").is_err());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", &"ä".repeat(80), "x").is_ok());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", "a\nb", "x").is_err());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", "a", &"x".repeat(BODY_MAX + 1)).is_err());
        // ohne Heimat-Box (kein Host): nur CALL @ BOX
        let none = settings_for(None);
        assert!(validate_outgoing(&none, "OE2WAO", "OE1ABC", "a", "x").is_err());
        assert!(validate_outgoing(&none, "OE2WAO", "OE1ABC@OE1XAB", "a", "x").is_ok());
    }

    #[test]
    fn board_article_fetched_on_demand() {
        let b = TestBox::start("OE2WAO", "geheim");
        let group = "ampr.bbs.vereine.oevsv";
        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S")
            .to_string();
        b.add_article(
            group,
            "ART1",
            "oe1abc@oe1xab",
            "Treffen",
            &date,
            "Artikeltext\n",
        );
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let settings = settings_for(Some(&b));
        let idle = AtomicBool::new(false);
        store
            .mail_of("OE2WAO")
            .subscribe(group, true, 30, now_ms())
            .unwrap();
        let rep = run(
            &shared,
            &settings,
            &FakeCreds(Ok(Some("geheim"))),
            &store,
            false,
        )
        .result
        .unwrap();
        assert_eq!(rep.new_board, 1);
        let row = &store
            .mail_of("OE2WAO")
            .list(MailFolder::Board, group, "", 10)
            .unwrap()[0];
        assert!(row.body.is_none());
        // ohne Host: Fehlertext statt Netz
        assert_eq!(
            get_with_fetch(&store, &settings_for(None), &idle, row.id).unwrap_err(),
            MSG_NO_HOST
        );
        // Einspielen läuft: kein Netzzugriff, Text bleibt leer.
        let restoring = AtomicBool::new(true);
        assert_eq!(
            get_with_fetch(&store, &settings, &restoring, row.id).unwrap_err(),
            MSG_RESTORING_NET
        );
        assert!(store.mail_get(row.id).unwrap().unwrap().body.is_none());
        assert_eq!(net_allowed(&restoring).unwrap_err(), MSG_RESTORING_NET);
        assert!(net_allowed(&idle).is_ok());
        let m = get_with_fetch(&store, &settings, &idle, row.id).unwrap();
        assert!(m.body.as_deref().unwrap().contains("Artikeltext"));
        // zweites Mal ohne Box (gespeichert)
        drop(b);
        let m2 = get_with_fetch(&store, &settings, &idle, row.id).unwrap();
        assert_eq!(m2.body, m.body);
        // unbekannte Kennung: Fehlertext, kein Netzzugriff
        assert_eq!(
            get_with_fetch(&store, &settings, &idle, 9999).unwrap_err(),
            "Mail nicht gefunden"
        );
    }

    #[test]
    fn deleted_rows_are_hidden_and_never_fetched() {
        // Lauscher ohne Annahme: jeder Verbindungsversuch bliebe in der Warteschlange.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut settings = settings_for(None);
        settings.calls[0].mail.host = "127.0.0.1".into();
        settings.calls[0].mail.tcp_enabled = true;
        settings.calls[0].mail.nntp_port = port;
        settings.calls[0].mail.pop3_port = port;
        settings.calls[0].mail.smtp_port = port;
        let store = Store::open_memory().unwrap();
        let group = "ampr.bbs.vereine.oevsv";
        let id = store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Board,
                board: group.into(),
                remote_id: "ART1".into(),
                article_no: Some(1),
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: String::new(),
                subject: "Treffen".into(),
                date_ms: Some(now_ms()),
                size: 10,
                lines: 1,
                body: None,
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        store.mail_delete_local(id).unwrap();
        assert_eq!(
            get_with_fetch(&store, &settings, &AtomicBool::new(false), id).unwrap_err(),
            MSG_NOT_FOUND
        );
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "keine NNTP-Verbindung für gelöschte Zeile"
        );
    }

    #[test]
    fn has_password_survives_busy_vault_and_counts_use_store() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Hallo", "x")
            .unwrap();
        let b = TestBox::start("OE2WAO", "geheim");
        let s = settings_for(Some(&b));
        let st = build_status(
            &shared,
            &s,
            "OE2WAO",
            &FakeCreds(Ok(Some("geheim"))),
            Some(&store),
        );
        assert!(st.has_password);
        assert_eq!(st.counts.outbox, 1);
        let busy = FakeCreds(Err(
            "Schlüsselbund gesperrt: Passwortspeicher gerade belegt",
        ));
        let st = build_status(&shared, &s, "OE2WAO", &busy, Some(&store));
        assert!(st.has_password, "belegter Tresor kippt den Stand nicht");
        assert!(st.note.unwrap().contains("Schlüsselbund gesperrt"));
        assert_eq!(st.counts.outbox, 1);
        // gelesen: kein Passwort mehr
        let st = build_status(&shared, &s, "OE2WAO", &FakeCreds(Ok(None)), Some(&store));
        assert!(!st.has_password);
        let st = build_status(&shared, &s, "OE2WAO", &busy, Some(&store));
        assert!(!st.has_password);
    }

    #[test]
    fn outbox_changes_refused_while_sync_runs() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let out = store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Hallo", "x")
            .unwrap();
        let restoring = AtomicBool::new(false);
        {
            let _g = begin_sync(&shared.running, &restoring).unwrap();
            assert_eq!(
                update_outbox(
                    &shared,
                    &store,
                    out,
                    "OE1ABC",
                    "Neu",
                    "y",
                    hamterm_app::settings::MailCharset::Latin1
                )
                .unwrap_err(),
                MSG_OUTBOX_BUSY
            );
            assert_eq!(
                delete_mail(&shared, &store, out).unwrap_err(),
                MSG_OUTBOX_BUSY
            );
        }
        assert_eq!(store.mail_get(out).unwrap().unwrap().subject, "Hallo");
        update_outbox(
            &shared,
            &store,
            out,
            " OE1ABC ",
            " Neu ",
            "y",
            hamterm_app::settings::MailCharset::Latin1,
        )
        .unwrap();
        let m = store.mail_get(out).unwrap().unwrap();
        assert_eq!((m.to_addr.as_str(), m.subject.as_str()), ("OE1ABC", "Neu"));
        assert!(!shared.is_running(), "Sperre wieder frei");
        // inzwischen gesendet: 0 Zeilen geändert → Fehler, nichts verändert
        store.mail_sent_ok(out, now_ms()).unwrap();
        assert_eq!(
            update_outbox(
                &shared,
                &store,
                out,
                "OE1ABC",
                "Später",
                "z",
                hamterm_app::settings::MailCharset::Latin1
            )
            .unwrap_err(),
            MSG_NOT_IN_OUTBOX
        );
        assert_eq!(store.mail_get(out).unwrap().unwrap().subject, "Neu");
        // Gesendet löschen geht auch während eines Abgleichs (nur lokal)
        let _g = begin_sync(&shared.running, &restoring).unwrap();
        delete_mail(&shared, &store, out).unwrap();
        assert_eq!(
            delete_mail(&shared, &store, out).unwrap_err(),
            MSG_NOT_FOUND
        );
    }

    const MULTI1: &[u8] = include_bytes!("../../crates/hamterm-app/tests/fixtures/7plus/multi.p01");
    const MULTI2: &[u8] = include_bytes!("../../crates/hamterm-app/tests/fixtures/7plus/multi.p02");

    fn insert_raw(store: &Store, rid: &str, raw: Option<&[u8]>, body: &str) -> i64 {
        store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: rid.into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2wao@oe2xzr".into(),
                subject: "MULTI.BIN 01/02 7+".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some(body.into()),
                raw_headers: String::new(),
                unread: true,
                raw: raw.map(<[u8]>::to_vec),
            })
            .unwrap()
            .unwrap()
    }

    fn settings_dl(dir: &Path) -> Settings {
        let mut s = settings_for(None);
        s.transfer.download_dir = dir.to_string_lossy().into_owned();
        s
    }

    fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push(p);
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn attachment_saved_to_download_dir_and_previewed() {
        let t = tempfile::tempdir().unwrap();
        let settings = settings_dl(&t.path().join("dl"));
        let store = Store::open_memory().unwrap();
        let id = store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "att".into(),
                article_no: None,
                radio_no: None,
                from_addr: "OE2XZR".into(),
                to_addr: "OE2WAO".into(),
                subject: "Bild".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some(
                    "--b\nContent-Type: image/jpeg\n  name=\"snow.jpg\"\n\
                     Content-Transfer-Encoding: base64\n\n/9j/4AAQ\n--b--\n"
                        .into(),
                ),
                raw_headers: "Content-Type: multipart/mixed; boundary=\"b\"".into(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        let (a, data) = attachment_of(&store, id, 0).unwrap();
        let p1 = save_attachment_in(&settings, &a.name, &data, None).unwrap();
        assert!(p1.ends_with("snow.jpg"));
        assert_eq!(std::fs::read(&p1).unwrap(), data);
        // Gleicher Name schon da (auch gleicher Inhalt): neue Datei, fortlaufend nummeriert.
        let p2 = save_attachment_in(&settings, &a.name, &data, None).unwrap();
        assert!(p2.ends_with("snow (2).jpg"), "{p2}");
        let p3 = save_attachment_in(&settings, &a.name, &data, None).unwrap();
        assert!(p3.ends_with("snow (3).jpg"), "{p3}");
        let dir = std::path::Path::new(&p1).parent().unwrap().to_path_buf();
        // Pfadanteile im Namen bleiben im Download-Ordner.
        let p4 = save_attachment_in(&settings, "..\\../boese.txt", b"x", None).unwrap();
        assert_eq!(std::path::Path::new(&p4).parent().unwrap(), dir);
        assert!(p4.ends_with("boese.txt"), "{p4}");
        // Speichern unter: genau dorthin.
        let own = t.path().join("woanders.jpg");
        let p5 = save_attachment_in(&settings, &a.name, &data, own.to_str()).unwrap();
        assert_eq!(std::path::PathBuf::from(p5), own);
        let url = preview_of(&a, &data).unwrap();
        assert!(url.starts_with("data:image/jpeg;base64,/9j/4AAQ"));
        assert_eq!(attachment_of(&store, id, 5).unwrap_err(), MSG_NO_ATTACHMENT);
        let mut kein = a.clone();
        kein.image = None;
        assert!(preview_of(&kein, &data).is_err());
    }

    #[test]
    fn sevenplus_check_peeks_without_writing() {
        let t = tempfile::tempdir().unwrap();
        let settings = settings_dl(t.path());
        let store = Store::open_memory().unwrap();
        // Teil 2 liegt schon (z. B. aus dem Terminal)
        hamterm_app::transfer::sevenplus_set::Collector::new(t.path())
            .add(MULTI2)
            .unwrap();
        let before = files_under(t.path());
        let id = insert_raw(&store, "m1", Some(MULTI1), "Binärtext");
        let i = sevenplus_check_in(&settings, &sevenplus_parts(&store, &settings, id).unwrap())
            .unwrap();
        assert_eq!(
            (i.name.as_str(), i.part, i.parts, i.have, i.complete),
            ("MULTI.BIN", 1, 2, 1, false)
        );
        assert_eq!(files_under(t.path()), before, "nichts abgelegt");
        // ohne 7plus: None
        let plain = insert_raw(&store, "p", None, "Hallo\n");
        assert_eq!(
            sevenplus_check_in(
                &settings,
                &sevenplus_parts(&store, &settings, plain).unwrap()
            ),
            None
        );
        assert_eq!(
            sevenplus_parts(&store, &settings, 9999).unwrap_err(),
            MSG_NOT_FOUND
        );
    }

    #[test]
    fn sevenplus_collect_two_mails_completes() {
        let t = tempfile::tempdir().unwrap();
        let settings = settings_dl(t.path());
        let store = Store::open_memory().unwrap();
        let a = insert_raw(&store, "m1", Some(MULTI1), "x");
        let b = insert_raw(&store, "m2", Some(MULTI2), "x");
        let r = sevenplus_collect_in(&settings, &sevenplus_parts(&store, &settings, a).unwrap());
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].have, r[0].complete), (1, false));
        let r = sevenplus_collect_in(&settings, &sevenplus_parts(&store, &settings, b).unwrap());
        assert!(r[0].complete, "{r:?}");
        let p = t.path().join("multi.bin");
        assert_eq!(r[0].path.as_deref(), Some(p.to_string_lossy().as_ref()));
        assert_eq!(std::fs::read(&p).unwrap(), (0..200).collect::<Vec<u8>>());
        // ohne 7plus: leere Liste
        let plain = insert_raw(&store, "p", None, "Hallo\n");
        assert!(sevenplus_collect_in(
            &settings,
            &sevenplus_parts(&store, &settings, plain).unwrap()
        )
        .is_empty());
    }

    // ------------------------------------------------------ 7plus senden

    const HALLO: &[u8] = include_bytes!("../../crates/hamterm-app/tests/fixtures/7plus/hallo.7pl");

    /// Datei mit Inhalt und Änderungszeit 2024-05-17 13:45:30 (Ortszeit),
    /// passend zur DOS-Zeit der Fixtures (`58B16DAF`).
    fn file_at(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
        use chrono::TimeZone;
        let p = dir.join(name);
        std::fs::write(&p, data).unwrap();
        let t = chrono::Local
            .with_ymd_and_hms(2024, 5, 17, 13, 45, 30)
            .single()
            .unwrap();
        std::fs::File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_modified(t.into())
            .unwrap();
        p
    }

    fn settings_home() -> Settings {
        let mut s = settings_for(None);
        s.calls[0].mail.home_bbs = "OE2XZR".into();
        s
    }

    #[test]
    fn sevenplus_send_hallo() {
        let t = tempfile::tempdir().unwrap();
        let p = file_at(t.path(), "hallo.txt", b"Hallo\n");
        let store = Store::open_memory().unwrap();
        let q = sevenplus_send_in(&settings_home(), &store, &p, " OE1ABC ", None).unwrap();
        assert_eq!((q.name.as_str(), q.parts), ("HALLO.TXT", 1));
        assert_eq!(q.mail_ids.len(), 1);
        let o = store.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(o.len(), 1);
        let m = &o[0];
        assert_eq!(m.id, q.mail_ids[0]);
        assert_eq!(m.subject, "HALLO.TXT 01/01 7+");
        assert_eq!(m.to_addr, "OE1ABC");
        assert!(m.has_raw);
        assert_eq!(
            m.body.as_deref(),
            Some("7plus-Teil 1/1 von HALLO.TXT (6 Bytes Daten, Binärtext)")
        );
        assert_eq!(store.mail_raw(m.id).unwrap().as_deref(), Some(HALLO));
        // Ändern abgelehnt
        assert_eq!(
            update_outbox(
                &MailShared::default(),
                &store,
                m.id,
                "OE1ABC",
                "x",
                "y",
                hamterm_app::settings::MailCharset::Latin1
            )
            .unwrap_err(),
            "7plus-Teile sind nicht bearbeitbar"
        );
    }

    #[test]
    fn sevenplus_send_multi() {
        let t = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..150_000u32).map(|i| (i % 251) as u8).collect();
        let p = file_at(t.path(), "daten.bin", &data);
        let store = Store::open_memory().unwrap();
        let q = sevenplus_send_in(&settings_home(), &store, &p, "OE1ABC @ OE1XAB", None).unwrap();
        // 150 000 / 8 556 ⇒ 18 Teile = 0x12
        assert_eq!((q.name.as_str(), q.parts), ("DATEN.BIN", 18));
        let o = store.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(o.iter().map(|m| m.id).collect::<Vec<_>>(), q.mail_ids);
        let subj: Vec<&str> = o.iter().map(|m| m.subject.as_str()).collect();
        assert_eq!(subj[0], "DATEN.BIN 01/12 7+");
        assert_eq!(subj[9], "DATEN.BIN 0A/12 7+");
        assert_eq!(subj[10], "DATEN.BIN 0B/12 7+");
        assert_eq!(subj[17], "DATEN.BIN 12/12 7+");
        let enc = hamterm_app::transfer::sevenplus::encode(
            &data,
            "daten.bin",
            0x58B1_6DAF,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(enc.len(), 18);
        for (m, e) in o.iter().zip(&enc) {
            assert_eq!(store.mail_raw(m.id).unwrap().as_ref(), Some(&e.bytes));
            assert_eq!(m.size, e.bytes.len() as i64);
        }
        assert_eq!(
            o[0].body.as_deref(),
            Some("7plus-Teil 1/18 von DATEN.BIN (8 556 Bytes Daten, Binärtext)")
        );
    }

    #[test]
    fn sevenplus_send_too_big_rejected() {
        let t = tempfile::tempdir().unwrap();
        let p = file_at(t.path(), "gross.bin", &vec![0x55; 9_000_000]);
        let store = Store::open_memory().unwrap();
        let e = sevenplus_send_in(&settings_home(), &store, &p, "OE1ABC", None).unwrap_err();
        assert!(e.contains("für 7plus zu groß"), "{e}");
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
        // leer und fehlend
        let p = file_at(t.path(), "leer.bin", b"");
        assert!(sevenplus_send_in(&settings_home(), &store, &p, "OE1ABC", None).is_err());
        let p = t.path().join("fehlt.bin");
        assert!(sevenplus_send_in(&settings_home(), &store, &p, "OE1ABC", None).is_err());
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
    }

    #[test]
    fn sevenplus_send_rolls_back_on_error() {
        let t = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..20_000u32).map(|i| i as u8).collect();
        let p = file_at(t.path(), "daten.bin", &data);
        let store = Store::open_memory().unwrap();
        let e = sevenplus_send_in(&settings_home(), &store, &p, "OE1 ABC", None).unwrap_err();
        assert!(e.contains("ungültig"), "{e}");
        assert!(
            store.mail_of("OE2WAO").outbox().unwrap().is_empty(),
            "keine Mail im Postausgang"
        );
        assert_eq!(store.mail_of("OE2WAO").counts().unwrap().outbox, 0);
    }

    #[test]
    fn sevenplus_plan_numbers() {
        let t = tempfile::tempdir().unwrap();
        let p = file_at(t.path(), "bild.jpeg", &vec![1; 100_000]);
        let plan = sevenplus_plan_file(&p, Some(138)).unwrap();
        assert_eq!(plan.name, "BILD.JPE");
        assert_eq!(plan.size, 100_000);
        assert_eq!((plan.lines, plan.parts, plan.too_big), (138, 12, false));
        assert_eq!(sevenplus_plan_file(&p, None).unwrap().parts, 12);
        assert_eq!(sevenplus_plan_file(&p, Some(512)).unwrap().parts, 4);
        // zu groß für 7plus: kein Fehler, aber markiert
        let big = file_at(t.path(), "gross.bin", &vec![0; 9_000_000]);
        let plan = sevenplus_plan_file(&big, None).unwrap();
        assert!(plan.too_big);
        assert_eq!((plan.size, plan.parts), (9_000_000, 0));
        // leer: Fehler
        let p = file_at(t.path(), "leer.bin", b"");
        assert!(sevenplus_plan_file(&p, None).is_err());
    }

    #[test]
    fn wake_during_sync_does_not_queue_second_run() {
        let b = TestBox::start("OE2WAO", "geheim");
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        shared.wake("OE2WAO");
        let r = run(
            &shared,
            &settings_for(Some(&b)),
            &FakeCreds(Ok(Some("geheim"))),
            &store,
            false,
        );
        assert!(r.result.is_ok());
        assert_eq!(shared.wait(Duration::from_millis(10)), Wake::Timeout);
    }

    struct XorProtector;
    impl hamterm_app::vault::KeyProtector for XorProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            Ok(key.iter().map(|b| b ^ 0x5A).collect())
        }
        fn unprotect(
            &self,
            blob: &[u8],
        ) -> Result<Zeroizing<Vec<u8>>, hamterm_app::vault::UnprotectError> {
            Ok(Zeroizing::new(blob.iter().map(|b| b ^ 0x5A).collect()))
        }
    }

    #[test]
    fn encrypted_mail_queue_target_and_decrypt() {
        use hamterm_app::store::mail::NewMail;
        let da = tempfile::tempdir().unwrap();
        let db = tempfile::tempdir().unwrap();
        let mut va = Vault::new(da.path().to_path_buf(), Box::new(XorProtector));
        let mut vb = Vault::new(db.path().to_path_buf(), Box::new(XorProtector));
        let pk_b = hamterm_app::keys::ensure_station_key(&mut vb, "OE1XYZ")
            .unwrap()
            .public();
        let mut sa = settings_for(None);
        sa.calls[0].mail.home_bbs = "OE2XZR".into();
        let store_a = Store::open_memory().unwrap();
        store_a.key_seen("OE1XYZ", &pk_b, 1, None).unwrap();
        // Notfallfunktionen aus: Schalter gesperrt, Backend lehnt ab.
        let t = encrypt_target_in(&sa, &store_a, "OE1XYZ @ OE1XAB");
        assert_eq!((t.target, t.blocked), (None, Some(Blocked::EmergencyOff)));
        let e = queue_encrypted_in(
            &sa,
            "OE2WAO",
            &store_a,
            &mut va,
            "OE1XYZ @ OE1XAB",
            "Lage",
            "Text",
            None,
        )
        .unwrap_err();
        assert_eq!(e, secure::MSG_EMERGENCY_OFF);
        assert!(store_a.mail_of("OE2WAO").outbox().unwrap().is_empty());
        sa.advanced.emergency.enabled = true;
        sa.advanced.emergency.legal_ack_at = Some(1);
        let t = encrypt_target_in(&sa, &store_a, "OE1XYZ @ OE1XAB");
        assert_eq!(t.target.unwrap().call, "OE1XYZ");
        // Prüfungen wie bei einer normalen Mail.
        assert!(
            queue_encrypted_in(&sa, "OE2WAO", &store_a, &mut va, "OE1XYZ", "", "Text", None)
                .is_err()
        );
        let id = queue_encrypted_in(
            &sa,
            "OE2WAO",
            &store_a,
            &mut va,
            "OE1XYZ @ OE1XAB",
            "Lage",
            "Strom aus",
            None,
        )
        .unwrap();
        let m = store_a.mail_get(id).unwrap().unwrap();
        assert!(m.encrypted && m.has_raw);
        assert_eq!(m.body.as_deref(), Some("Strom aus"));
        // Kopfzeile ohne „verschlüsselt“, die ganze Mail reines 7 Bit.
        let raw = store_a.mail_raw(id).unwrap().unwrap();
        assert!(raw.starts_with(b"Secure hamterm message from OE2WAO"));
        assert_eq!(raw.iter().filter(|&&c| c >= 0x80).count(), 0);
        // Empfänger öffnet die (in der Box als Latin-1 dekodierte) Mail.
        let text = hamterm_app::mail::parse::decode_text(&raw, sa.default_call_mail().charset);
        let store_b = Store::open_memory().unwrap();
        let rid = store_b
            .mail_of("OE1XYZ")
            .insert(&NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "x".into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe2wao@oe2xzr".into(),
                to_addr: "oe1xyz@oe1xab".into(),
                subject: "x".into(),
                date_ms: None,
                size: 1,
                lines: 1,
                body: Some(text),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        let mut sb = settings_for(None);
        sb.set_single_call("OE1XYZ", 0);
        let r = decrypt_in(&store_b, &mut vb, rid).unwrap();
        assert_eq!(r.error, None);
        let d = r.mail.unwrap();
        assert_eq!((d.subject.as_str(), d.text.as_str()), ("Lage", "Strom aus"));
        // Ein anderer Rechner (anderer Schlüssel): klarer Fehler.
        let dc = tempfile::tempdir().unwrap();
        let mut vc = Vault::new(dc.path().to_path_buf(), Box::new(XorProtector));
        hamterm_app::keys::ensure_station_key(&mut vc, "OE1XYZ").unwrap();
        let r = decrypt_in(&store_b, &mut vc, rid).unwrap();
        assert_eq!((r.mail, r.error), (None, Some(OpenError::NotForThisKey)));
    }

    // ------------------------------------------------ Wege (Phase 7a)

    const MIN: i64 = 60_000;

    /// Einstellungen mit TCP (Host, ohne Box) und/oder Funk.
    fn routes(tcp: bool, radio: bool) -> Settings {
        let mut s = settings_for(None);
        s.calls[0].mail.host = "box.ampr.at".into();
        s.calls[0].mail.tcp_enabled = tcp;
        s.calls[0].mail.interval_min = 15;
        s.calls[0].mail.radio.box_call = "OE0BOX-8".into();
        s.calls[0].mail.radio.port = 1;
        s.calls[0].mail.radio.enabled = radio;
        s.calls[0].mail.radio.interval_min = 30;
        s
    }

    #[test]
    fn plan_tcp_first_then_radio_when_unreachable() {
        let now = 1_000 * MIN;
        let s = routes(true, true);
        // Intervall fällig: zuerst TCP, Funk nur als Rückfall.
        assert_eq!(
            plan_run(
                now,
                None,
                s.default_call_mail(),
                Some(now - 15 * MIN),
                None,
                None
            ),
            Some(RunPlan::TcpThenRadio)
        );
        assert_eq!(
            plan_run(
                now,
                None,
                s.default_call_mail(),
                Some(now - 5 * MIN),
                None,
                None
            ),
            None,
            "TCP noch nicht fällig"
        );
        // Ohne Funk: nur TCP.
        let only_tcp = routes(true, false);
        assert_eq!(
            plan_run(now, None, only_tcp.default_call_mail(), None, None, None),
            Some(RunPlan::Tcp)
        );
        // Rückfall nur, wenn TCP nicht erreichbar war (nicht bei „nicht nutzbar“).
        assert!(radio_after_tcp(
            TcpResult::Unreachable,
            false,
            now,
            None,
            30
        ));
        assert!(!radio_after_tcp(TcpResult::Unusable, true, now, None, 30));
        assert!(!radio_after_tcp(TcpResult::Reached, true, now, None, 30));
        assert!(!radio_after_tcp(TcpResult::Skipped, true, now, None, 30));
        // Knopf „Abgleichen“: zuerst TCP, ohne Wartezeit.
        let t = Times {
            last_tcp_ms: Some(now - MIN),
            last_radio_ms: Some(now - MIN),
            started_ms: Some(0),
            radio_owed: false,
        };
        assert_eq!(
            choose_plan(now, Some(WakeKind::Button), s.default_call_mail(), &t),
            Some(RunPlan::TcpThenRadio)
        );
        // Neue Mail im Postausgang: TCP sofort.
        assert_eq!(
            choose_plan(now, Some(WakeKind::Soft), s.default_call_mail(), &t),
            Some(RunPlan::TcpThenRadio)
        );
    }

    #[test]
    fn plan_radio_only_when_tcp_off() {
        let now = 1_000 * MIN;
        let s = routes(false, true);
        assert_eq!(
            plan_run(
                now,
                None,
                s.default_call_mail(),
                None,
                Some(now - 30 * MIN),
                None
            ),
            Some(RunPlan::Radio)
        );
        assert_eq!(
            plan_run(
                now,
                None,
                s.default_call_mail(),
                None,
                Some(now - 29 * MIN),
                None
            ),
            None,
            "Funk im eigenen Intervall"
        );
        // Nach dem Start erst nach der Startverzögerung.
        assert_eq!(
            plan_run(now, None, s.default_call_mail(), None, None, Some(now)),
            None
        );
        assert_eq!(
            plan_run(
                now,
                None,
                s.default_call_mail(),
                None,
                None,
                Some(now - 10_000)
            ),
            Some(RunPlan::Radio)
        );
        // Funk-Intervall 0: nie automatisch, aber Knopf.
        let mut off = routes(false, true);
        off.calls[0].mail.radio.interval_min = 0;
        assert_eq!(
            plan_run(now, None, off.default_call_mail(), None, None, None),
            None
        );
        let t = Times::default();
        assert_eq!(
            choose_plan(now, Some(WakeKind::Button), off.default_call_mail(), &t),
            Some(RunPlan::Radio)
        );
        // Neue Mail ohne TCP: kein sofortiger Funk-Lauf (Intervall gilt).
        let t = Times {
            last_radio_ms: Some(now - 5 * MIN),
            ..Times::default()
        };
        assert_eq!(
            choose_plan(now, Some(WakeKind::Soft), s.default_call_mail(), &t),
            None
        );
        // Beide aus: nichts.
        let none = routes(false, false);
        assert_eq!(
            plan_run(now, None, none.default_call_mail(), None, None, None),
            None
        );
        assert_eq!(
            choose_plan(
                now,
                Some(WakeKind::Button),
                none.default_call_mail(),
                &Times::default()
            ),
            None
        );
    }

    #[test]
    fn no_fallback_when_tcp_password_missing() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let s = routes(true, true);
        let events = Mutex::new(Vec::new());
        let emit = |st: MailStatus| events.lock().unwrap().push(st);
        let restore = AtomicBool::new(false);
        let m = s.mail_of("OE2WAO").unwrap().clone();
        let ctx = SyncCtx {
            shared: &shared,
            settings: &s,
            call: "OE2WAO",
            mail: &m,
            creds: &FakeCreds(Ok(None)),
            store: &store,
            restoring: &restore,
            emit: &emit,
        };
        let now = now_ms();
        let tcp = run_tcp(&ctx, now, true);
        assert_eq!(tcp, TcpResult::Unusable);
        // Kein Rückfall, auch nicht über den Knopf.
        assert!(!radio_after_tcp(tcp, true, now, None, 30));
        assert!(!radio_after_tcp(tcp, false, now, None, 30));
        let st = events.lock().unwrap().last().cloned().unwrap();
        assert_eq!(st.tcp.state, RouteState::Failed);
        assert_eq!(st.tcp.detail.as_deref(), Some(MSG_NO_PASSWORD));
        assert_eq!(st.note.as_deref(), Some(MSG_NO_PASSWORD));
        assert_eq!(st.radio.state, RouteState::Idle);
        assert!(!shared.times("OE2WAO").radio_owed);
        assert!(shared.inner().of("OE2WAO").last_radio_ms.is_none());
        // Gesperrter Tresor: ebenso.
        let locked = FakeCreds(Err(hamterm_app::vault::MSG_TRANSIENT));
        let ctx = SyncCtx {
            creds: &locked,
            ..ctx
        };
        assert_eq!(run_tcp(&ctx, now, false), TcpResult::Unusable);
        // Ausstehender Funk-Lauf (TCP war vorher unerreichbar) entfällt.
        shared.inner().of("OE2WAO").radio_owed = true;
        assert_eq!(run_tcp(&ctx, now, false), TcpResult::Unusable);
        assert!(!shared.times("OE2WAO").radio_owed);
    }

    #[test]
    fn radio_interval_respected_after_fallback() {
        let now = 1_000 * MIN;
        let last_radio = Some(now - 5 * MIN);
        // Intervall: letzter Funk-Lauf vor 5 min, Intervall 30 → kein Funk.
        assert!(!radio_due(now, last_radio, 30));
        assert!(!radio_after_tcp(
            TcpResult::Unreachable,
            false,
            now,
            last_radio,
            30
        ));
        // Knopf „Abgleichen“ → Funk trotzdem.
        assert!(radio_after_tcp(
            TcpResult::Unreachable,
            true,
            now,
            last_radio,
            30
        ));
        assert!(radio_due(now, Some(now - 30 * MIN), 30));
        assert!(!radio_due(now, None, 0), "Intervall aus");
        // Funk bleibt fällig, bis sein Intervall abgelaufen ist (auch
        // wenn TCP dann noch nicht wieder dran ist).
        let s = routes(true, true);
        let t = Times {
            last_tcp_ms: Some(now - MIN),
            last_radio_ms: Some(now - 30 * MIN),
            started_ms: Some(0),
            radio_owed: true,
        };
        // Mit TCP: zuerst wieder TCP versuchen, Funk danach als Rückfall.
        assert_eq!(
            choose_plan(now, None, s.default_call_mail(), &t),
            Some(RunPlan::TcpThenRadio)
        );
        let tcp_off = routes(false, true);
        let t_off = Times {
            last_radio_ms: Some(now - 30 * MIN),
            ..t
        };
        assert_eq!(
            choose_plan(now, None, tcp_off.default_call_mail(), &t_off),
            Some(RunPlan::Radio)
        );
        let early = Times {
            last_radio_ms: Some(now - 29 * MIN),
            ..t
        };
        assert_eq!(choose_plan(now, None, s.default_call_mail(), &early), None);
        assert_eq!(
            runner_wait(now, s.default_call_mail(), &early),
            TICK,
            "nächste Prüfung spätestens nach TICK"
        );
        let soon = Times {
            last_radio_ms: Some(now - 30 * MIN + 5_000),
            ..t
        };
        assert_eq!(
            runner_wait(now, s.default_call_mail(), &soon),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn manual_route_runs_only_that_route() {
        let now = 1_000 * MIN;
        let s = routes(true, true);
        let recent = Some(now - MIN);
        assert_eq!(
            plan_run(
                now,
                Some(SyncRoute::Radio),
                s.default_call_mail(),
                recent,
                recent,
                None
            ),
            Some(RunPlan::Radio)
        );
        assert_eq!(
            plan_run(
                now,
                Some(SyncRoute::Tcp),
                s.default_call_mail(),
                recent,
                recent,
                None
            ),
            Some(RunPlan::Tcp)
        );
        // Weg aus oder nicht eingerichtet: nichts.
        let tcp_only = routes(true, false);
        assert_eq!(
            plan_run(
                now,
                Some(SyncRoute::Radio),
                tcp_only.default_call_mail(),
                None,
                None,
                None
            ),
            None
        );
        let mut no_host = routes(true, true);
        no_host.calls[0].mail.host.clear();
        assert_eq!(
            plan_run(
                now,
                Some(SyncRoute::Tcp),
                no_host.default_call_mail(),
                None,
                None,
                None
            ),
            None
        );
        let mut no_box = routes(true, true);
        no_box.calls[0].mail.radio.box_call.clear();
        assert_eq!(
            plan_run(
                now,
                Some(SyncRoute::Radio),
                no_box.default_call_mail(),
                None,
                None,
                None
            ),
            None
        );
        // Weckrufe: „Jetzt über Funk“ geht vor Knopf und neuer Mail.
        let shared = MailShared::default();
        shared.wake_soft("OE2WAO");
        shared.wake_route("OE2WAO", SyncRoute::Radio);
        shared.wake("OE2WAO");
        assert_eq!(
            shared.wait(Duration::from_millis(10)),
            Wake::Woken(vec![("OE2WAO".into(), WakeKind::Route(SyncRoute::Radio))])
        );
        let t = Times {
            radio_owed: true,
            last_radio_ms: None,
            ..Times::default()
        };
        assert_eq!(
            choose_plan(
                now,
                Some(WakeKind::Route(SyncRoute::Tcp)),
                tcp_only.default_call_mail(),
                &t
            ),
            Some(RunPlan::Tcp)
        );
    }

    #[test]
    fn route_status_active_and_failed() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let s = routes(true, true);
        let creds = FakeCreds(Ok(Some("geheim")));
        let st = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        assert!(st.tcp.configured && st.tcp.enabled);
        assert_eq!(st.tcp.state, RouteState::Idle);
        assert!(st.radio.configured && st.radio.enabled);
        assert_eq!(st.radio.state, RouteState::Idle);
        assert_eq!(st.radio_box, "OE0BOX-8");
        assert_eq!(st.radio_session, None);

        let tcp_fail = SyncReport {
            route: SyncRoute::Tcp,
            tcp_unreachable: true,
            errors: vec!["POP3: Verbindung abgelehnt".into(), "NNTP: x".into()],
            finished_ms: 5,
            ..SyncReport::default()
        };
        finish_run(&shared, &store, "OE2WAO", SyncRoute::Tcp, &tcp_fail);
        let radio_ok = SyncReport {
            route: SyncRoute::Radio,
            finished_ms: 7,
            ..SyncReport::default()
        };
        finish_run(&shared, &store, "OE2WAO", SyncRoute::Radio, &radio_ok);
        let st = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        assert_eq!(st.tcp.state, RouteState::Failed);
        assert_eq!(st.tcp.detail.as_deref(), Some("POP3: Verbindung abgelehnt"));
        assert_eq!(st.radio.state, RouteState::Active);
        assert_eq!(st.radio.detail, None);
        assert_eq!(st.last_ok_ms, Some(7));
        assert_eq!(st.last_report.as_ref(), Some(&radio_ok));

        // TCP wieder erreichbar: TCP aktiv, Funk nur noch „ein“.
        let tcp_ok = SyncReport {
            finished_ms: 9,
            ..SyncReport::default()
        };
        finish_run(&shared, &store, "OE2WAO", SyncRoute::Tcp, &tcp_ok);
        let st = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        assert_eq!(st.tcp.state, RouteState::Active);
        assert_eq!(st.radio.state, RouteState::Idle);

        // Funk scheitert: gescheitert mit Grund; während eines Laufs „läuft“.
        let radio_fail = SyncReport {
            route: SyncRoute::Radio,
            errors: vec!["Funk: Abgebrochen".into()],
            ..SyncReport::default()
        };
        finish_run(&shared, &store, "OE2WAO", SyncRoute::Radio, &radio_fail);
        shared.inner().of("OE2WAO").current = Some(SyncRoute::Radio);
        let st = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        assert_eq!(st.radio.state, RouteState::Running);
        shared.inner().of("OE2WAO").current = None;
        let st = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        assert_eq!(st.radio.state, RouteState::Failed);
        assert_eq!(st.radio.detail.as_deref(), Some("Funk: Abgebrochen"));
        assert_eq!(st.tcp.state, RouteState::Active);

        // Nicht eingerichtet / aus.
        let mut off = routes(false, false);
        off.calls[0].mail.radio.box_call.clear();
        let st = build_status(&shared, &off, "OE2WAO", &creds, Some(&store));
        assert!(st.tcp.configured && !st.tcp.enabled);
        assert!(!st.radio.configured && !st.radio.enabled);
        // JSON für die Oberfläche
        let json = serde_json::to_string(&st).unwrap();
        assert!(json.contains("\"state\":\"failed\""), "{json}");
    }

    #[test]
    fn outbox_edit_allowed_during_radio_run_except_sending_mail() {
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let a = store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Erste", "x")
            .unwrap();
        let b = store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Zweite", "y")
            .unwrap();
        let restoring = AtomicBool::new(false);
        let cs = hamterm_app::settings::MailCharset::Latin1;
        {
            let _g = begin_sync(&shared.running, &restoring).unwrap();
            let _r = RadioRun::begin(&shared, "OE2WAO");
            *shared.sending() = Some(a);
            assert_eq!(
                update_outbox(&shared, &store, a, "OE1ABC", "Neu", "z", cs).unwrap_err(),
                MSG_OUTBOX_BUSY
            );
            assert_eq!(
                delete_mail(&shared, &store, a).unwrap_err(),
                MSG_OUTBOX_BUSY
            );
            update_outbox(&shared, &store, b, "OE1ABC", "Zweite neu", "z", cs).unwrap();
            // Ändern hält keinen Abgleich fest: Sperre bleibt die des Laufs.
            assert!(shared.is_running());
            *shared.sending() = None;
            delete_mail(&shared, &store, b).unwrap();
        }
        assert!(!shared.is_running());
        assert!(!shared.radio_run.load(Ordering::SeqCst));
        assert_eq!(*shared.sending(), None);
        assert!(store.mail_get(b).unwrap().is_none());
        // TCP-Abgleich: ganzer Postausgang gesperrt (wie bisher).
        let _g = begin_sync(&shared.running, &restoring).unwrap();
        assert_eq!(
            update_outbox(&shared, &store, a, "OE1ABC", "Neu", "z", cs).unwrap_err(),
            MSG_OUTBOX_BUSY
        );
    }

    /// Funk-Lauf gegen die nachgebaute Box (statt Engine-Leitung).
    fn radio_run(
        shared: &MailShared,
        settings: &Settings,
        store: &Store,
        sim: Option<hamterm_app::mail::radio::bcmsim::BcmSim>,
    ) -> Run {
        radio_run_scoped(shared, settings, store, sim, RadioScope::Full)
    }

    fn radio_run_scoped(
        shared: &MailShared,
        settings: &Settings,
        store: &Store,
        sim: Option<hamterm_app::mail::radio::bcmsim::BcmSim>,
        scope: RadioScope,
    ) -> Run {
        let events = Mutex::new(Vec::new());
        let emit = |s: MailStatus| events.lock().unwrap().push(s);
        let restore = AtomicBool::new(false);
        let call = settings.default_call().unwrap_or("").to_string();
        let m = settings.mail_of(&call).cloned().unwrap_or_default();
        let ctx = SyncCtx {
            shared,
            settings,
            call: &call,
            mail: &m,
            creds: &FakeCreds(Ok(None)),
            store,
            restoring: &restore,
            emit: &emit,
        };
        let sim = Mutex::new(sim);
        let connect = |route: &RadioRoute, _abort: &AtomicBool, on: &dyn Fn(u64)| {
            assert_eq!(route.target(), "OE0BOX-8");
            match sim.lock().unwrap().take() {
                Some(s) => {
                    on(42);
                    Ok(Box::new(s.link()) as Box<dyn BoxLink>)
                }
                None => {
                    // Sitzung gibt es schon, der Weg über die Knoten scheitert.
                    on(7);
                    Err(RadioError::Route("Knoten X erreichte Y nicht".into()))
                }
            }
        };
        let result = radio_once(&ctx, now_ms(), scope, &connect);
        Run {
            result,
            events: events.into_inner().unwrap(),
        }
    }

    #[test]
    fn fetch_wake_plans_radio_fetch_only() {
        let now = 1_000 * MIN;
        let t = Times::default();
        // Auch mit TCP: „Jetzt holen“ geht nur über Funk.
        assert_eq!(
            choose_plan(
                now,
                Some(WakeKind::Fetch),
                routes(true, true).default_call_mail(),
                &t
            ),
            Some(RunPlan::RadioFetch)
        );
        assert_eq!(
            choose_plan(
                now,
                Some(WakeKind::Fetch),
                routes(true, false).default_call_mail(),
                &t
            ),
            None
        );
        // Knopf und „Jetzt über …“ gehen vor (sie holen Angefordertes mit).
        let shared = MailShared::default();
        shared.wake_fetch("OE2WAO");
        shared.wake_route("OE2WAO", SyncRoute::Radio);
        assert_eq!(
            shared.wait(Duration::from_millis(10)),
            Wake::Woken(vec![("OE2WAO".into(), WakeKind::Route(SyncRoute::Radio))])
        );
        shared.wake_soft("OE2WAO");
        shared.wake_fetch("OE2WAO");
        assert_eq!(
            shared.wait(Duration::from_millis(10)),
            Wake::Woken(vec![("OE2WAO".into(), WakeKind::Fetch)])
        );
    }

    #[test]
    fn radio_fetch_keeps_interval_and_owed_run() {
        use hamterm_app::mail::radio::bcmsim::BcmSim;
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let s = routes(false, true);
        store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Hallo", "Text")
            .unwrap();
        shared.inner().of("OE2WAO").radio_owed = true;
        let sim = BcmSim::new("OE2WAO", "OE0BOX");
        let r = radio_run_scoped(&shared, &s, &store, Some(sim), RadioScope::Fetch);
        let rep = r.result.unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.sent, 0, "nur holen, nicht senden");
        assert_eq!(shared.inner().of("OE2WAO").last_radio_ms, None);
        assert!(shared.times("OE2WAO").radio_owed);
    }

    #[test]
    fn radio_once_against_sim_sets_session_and_status() {
        use hamterm_app::mail::radio::bcmsim::BcmSim;
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let s = routes(false, true);
        store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "Hallo", "Text")
            .unwrap();
        let sim = BcmSim::new("OE2WAO", "OE0BOX").personal(
            3,
            ')',
            "OE5ZYX",
            "29.11.26",
            "16:38",
            "Testnachricht",
            "Dies ist ein Test.",
            "TB[OE0BOX01Z",
        );
        shared.wake_soft("OE2WAO");
        let r = radio_run(&shared, &s, &store, Some(sim));
        assert_eq!(
            shared.wait(Duration::from_millis(10)),
            Wake::Woken(vec![("OE2WAO".into(), WakeKind::Soft)]),
            "Weckruf von vor dem Funk-Teil bleibt stehen"
        );
        let rep = r.result.unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.route, SyncRoute::Radio);
        assert_eq!((rep.new_personal, rep.sent), (1, 1));
        let first = &r.events[0];
        assert!(first.running);
        assert_eq!(first.radio.state, RouteState::Running);
        assert!(
            r.events.iter().any(|e| e.radio_session == Some(42)),
            "Oberfläche erfährt die Sitzung"
        );
        let end = r.events.last().unwrap();
        assert!(!end.running);
        assert_eq!(end.radio_session, None);
        assert_eq!(end.radio.state, RouteState::Active);
        assert_eq!(end.counts.outbox, 0);
        assert!(shared.inner().of("OE2WAO").last_radio_ms.is_some());
        assert!(!shared.is_running() && !shared.radio_run.load(Ordering::SeqCst));
        assert_eq!(*shared.sending(), None);

        // Weg scheitert: Bericht mit Fehler, Weg „gescheitert“.
        let r = radio_run(&shared, &s, &store, None);
        let rep = r.result.unwrap();
        assert_eq!(rep.errors.len(), 1);
        assert!(
            rep.errors[0].starts_with("Funk: Weg zur Box"),
            "{:?}",
            rep.errors
        );
        assert!(
            r.events.iter().any(|e| e.radio_session == Some(7)),
            "Sitzung schon während des Wegaufbaus bekannt"
        );
        let end = r.events.last().unwrap();
        assert_eq!(end.radio.state, RouteState::Failed);
        assert_eq!(end.radio_session, None);
        assert!(!shared.is_running());

        // Abbruch bzw. Programmende verlangt: kein Funk-Lauf, Sperre frei.
        shared.abort_radio("OE2WAO");
        let r = radio_run(&shared, &s, &store, None);
        assert_eq!(r.result.unwrap_err(), MSG_RADIO_ABORTED);
        assert!(r.events.is_empty());
        assert!(!shared.is_running() && !shared.radio_run.load(Ordering::SeqCst));
        shared.begin_round("OE2WAO");
        assert!(
            !shared.abort_requested("OE2WAO"),
            "nächster Durchgang ohne alten Abbruch"
        );
        shared.stop();
        shared.begin_round("OE2WAO");
        assert!(shared.abort_requested("OE2WAO"), "Programmende bleibt");

        // Funk aus: nichts versucht.
        let r = radio_run(&shared, &routes(true, false), &store, None);
        assert_eq!(r.result.unwrap_err(), MSG_RADIO_OFF);
        assert!(r.events.is_empty());
    }

    #[test]
    fn board_full_estimate_and_start() {
        let store = Store::open_memory().unwrap();
        let group = "ampr.bbs.vereine.oevsv";
        store
            .mail_of("OE2WAO")
            .group_upsert_listed(group, 500)
            .unwrap();
        // Ohne lokale Titel: Anzahl der Box.
        assert_eq!(
            board_full_estimate(&store, "OE2WAO", group).unwrap(),
            FullEstimate {
                titles: 500,
                seconds: 500 * 75 / 80
            }
        );
        insert_board(&store, group, 401);
        assert_eq!(
            board_full_estimate(&store, "OE2WAO", group).unwrap(),
            FullEstimate {
                titles: 400,
                seconds: 375
            }
        );
        board_full_start_in(&store, "OE2WAO", group).unwrap();
        let gaps = store.mail_of("OE2WAO").gaps(group).unwrap();
        assert_eq!(gaps.len(), 1);
        assert_eq!((gaps[0].lo, gaps[0].hi, gaps[0].want), (1, 400, 2));
        // Nichts mehr darunter: Fehler statt leerer Lücke.
        let other = "ampr.bbs.test";
        insert_board(&store, other, 1);
        assert!(board_full_start_in(&store, "OE2WAO", other).is_err());
        assert!(store.mail_of("OE2WAO").gaps(other).unwrap().is_empty());
    }

    fn insert_board(store: &Store, group: &str, no: i64) -> i64 {
        store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Board,
                board: group.into(),
                remote_id: format!("{group}#{no}"),
                article_no: Some(no),
                radio_no: None,
                from_addr: "oe1abc".into(),
                to_addr: String::new(),
                subject: "x".into(),
                date_ms: Some(now_ms()),
                size: 1,
                lines: 1,
                body: None,
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap()
    }

    #[test]
    fn radio_contacts_created_on_save() {
        use hamterm_app::login::LoginMethod;
        use hamterm_app::store::stations::{Station, StationKind};
        let store = Store::open_memory().unwrap();
        let old = routes(true, false).default_call_mail().clone();
        let mut new = old.clone();
        new.radio.enabled = true;
        new.radio.via = "V OE2XGR, OE2XZR".into();
        store
            .save_station(
                &Station {
                    call: "OE2XZR".into(),
                    kind: StationKind::User,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let login = RadioLogin {
            login_method: LoginMethod::Numbers,
            login_user: "oe2wao".into(),
            own_call: "OE2WAO".into(),
        };
        let notes = radio_contacts_in(&store, &old, &new, Some(&login), "OE2WAO").unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("OE2XZR"));
        let b = store.station("OE0BOX-8").unwrap().unwrap();
        assert_eq!(b.kind, StationKind::Mailbox);
        // Anmeldung gehört dem Mail-Rufzeichen, nicht dem Kontakt allein.
        assert_eq!(b.login_method, LoginMethod::None);
        let l = store.station_login("OE0BOX-8", "OE2WAO").unwrap().unwrap();
        assert_eq!(l.login_method, LoginMethod::Numbers);
        assert_eq!(l.login_user, "oe2wao");
        assert!(l.login_auto);
        assert!(store.station_login("OE0BOX-8", "OE2XKL").unwrap().is_none());
        assert!(store.station("OE2XGR").unwrap().is_none(), "V-Digi bleibt");
        // Vorhandener Kontakt: Anmeldung aus dem Formular, Rest bleibt.
        let mut b2 = b.clone();
        b2.name = "Box".into();
        store.save_station(&b2, Some("OE0BOX-8")).unwrap();
        let login = RadioLogin {
            login_method: LoginMethod::Password,
            login_user: String::new(),
            own_call: "OE2WAO".into(),
        };
        radio_contacts_in(&store, &new, &new, Some(&login), "OE2WAO").unwrap();
        let b = store.station("OE0BOX-8").unwrap().unwrap();
        assert_eq!(b.name.as_str(), "Box");
        assert_eq!(
            store
                .station_login("OE0BOX-8", "OE2WAO")
                .unwrap()
                .unwrap()
                .login_method,
            LoginMethod::Password
        );
        // Unverändert und ohne Formular: nichts zu tun; ohne Funk ebenso.
        assert!(radio_contacts_in(&store, &new, &new, None, "OE2WAO")
            .unwrap()
            .is_empty());
        assert!(radio_contacts_in(&store, &new, &old, None, "OE2WAO")
            .unwrap()
            .is_empty());
        // Ohne Mail-Rufzeichen lässt sich keine Anmeldung speichern.
        assert!(radio_contacts_in(&store, &new, &new, Some(&login), "").is_err());
    }

    #[test]
    fn radio_contacts_hint_on_unusable_box_contact() {
        use hamterm_app::login::LoginMethod;
        use hamterm_app::store::stations::{Station, StationKind};
        let store = Store::open_memory().unwrap();
        let old = routes(true, false).default_call_mail().clone();
        let mut new = old.clone();
        new.radio.enabled = true;
        let login = RadioLogin {
            login_method: LoginMethod::Numbers,
            login_user: String::new(),
            own_call: "OE2WAO".into(),
        };
        // Box als Benutzer eingetragen: Hinweis, Typ bleibt.
        store
            .save_station(
                &Station {
                    call: "OE0BOX-8".into(),
                    kind: StationKind::User,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        let notes = radio_contacts_in(&store, &old, &new, Some(&login), "OE2WAO").unwrap();
        assert_eq!(
            notes,
            vec!["OE0BOX-8 ist als Kontakt vom Typ Benutzer eingetragen – für die automatische Anmeldung muss er Typ Mailbox sein".to_string()]
        );
        let b = store.station("OE0BOX-8").unwrap().unwrap();
        assert_eq!(b.kind, StationKind::User);
        // Mailbox, aber automatische Anmeldung aus: Hinweis, bleibt aus.
        let mut b = b;
        b.kind = StationKind::Mailbox;
        store.save_station(&b, Some("OE0BOX-8")).unwrap();
        let mut l = store.station_login("OE0BOX-8", "OE2WAO").unwrap().unwrap();
        l.login_auto = false;
        store.save_station_login(&l).unwrap();
        let notes = radio_contacts_in(&store, &old, &new, Some(&login), "OE2WAO").unwrap();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("automatische Anmeldung ausgeschaltet"));
        assert!(
            !store
                .station_login("OE0BOX-8", "OE2WAO")
                .unwrap()
                .unwrap()
                .login_auto
        );
        // Ohne Anmeldeverfahren: kein Hinweis.
        let none = RadioLogin {
            login_method: LoginMethod::None,
            login_user: String::new(),
            own_call: "OE2WAO".into(),
        };
        assert!(radio_contacts_in(&store, &old, &new, Some(&none), "OE2WAO")
            .unwrap()
            .is_empty());
        // Passt alles: kein Hinweis.
        store
            .save_station_login(&StationLogin {
                call: "OE0BOX-8".into(),
                own_call: "OE2WAO".into(),
                login_user: String::new(),
                login_method: LoginMethod::Numbers,
                login_auto: true,
            })
            .unwrap();
        assert!(
            radio_contacts_in(&store, &old, &new, Some(&login), "OE2WAO")
                .unwrap()
                .is_empty()
        );
    }

    // ------------------------------------------------ Mail je Rufzeichen (0.8.1)

    /// Standard-Rufzeichen OE2WAO (aus `base`), dazu OE2XKL mit `m`.
    fn with_xkl(mut base: Settings, m: MailSettings) -> Settings {
        base.calls.push(hamterm_app::own_calls::CallSettings {
            call: "OE2XKL".into(),
            mail: m,
            ..Default::default()
        });
        base
    }

    /// Tresor-Attrappe, die nur das Passwort des Benutzers `user` kennt.
    struct UserCreds(&'static str, &'static str);

    impl Credentials for UserCreds {
        fn secret(
            &self,
            call: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(kind, SecretKind::Mail);
            assert_eq!(call, self.0, "Passwort nur des Rufzeichens der Mail");
            Ok(Some(Zeroizing::new(self.1.to_string())))
        }
    }

    /// TCP-Einstellungen gegen die nachgebaute Box.
    fn tcp_mail(b: &TestBox) -> MailSettings {
        let mut m = MailSettings {
            host: "127.0.0.1".into(),
            tcp_enabled: true,
            home_bbs: "OE2XZR".into(),
            ..Default::default()
        };
        m.pop3_port = b.pop3.port;
        m.smtp_port = b.smtp.port;
        m.nntp_port = b.nntp.port;
        m
    }

    #[test]
    fn radio_login_call_must_exist() {
        let s = with_xkl(settings_for(None), MailSettings::default());
        let login = |own: &str| RadioLogin {
            login_method: LoginMethod::None,
            login_user: String::new(),
            own_call: own.into(),
        };
        assert_eq!(
            mail_call_in(&s, &login("oe2xkl").own_call).unwrap(),
            "OE2XKL"
        );
        assert_eq!(
            mail_call_in(&s, &login("OE9XXX").own_call).unwrap_err(),
            "Rufzeichen OE9XXX ist nicht eingetragen"
        );
        assert!(mail_call_in(&s, &login("").own_call).is_err());
    }

    #[test]
    fn unknown_call_rejected() {
        let s = with_xkl(settings_for(None), MailSettings::default());
        assert_eq!(
            mail_call_in(&s, "OE9XXX").unwrap_err(),
            "Rufzeichen OE9XXX ist nicht eingetragen"
        );
        assert_eq!(
            mail_call_in(&s, "oe9xxx").unwrap_err(),
            "Rufzeichen OE9XXX ist nicht eingetragen"
        );
        assert_eq!(mail_call_in(&s, "oe2xkl-5").unwrap(), "OE2XKL");
        assert_eq!(mail_call_in(&s, "OE2WAO").unwrap(), "OE2WAO");
        assert!(mail_call_in(&s, "").is_err());
    }

    #[test]
    fn queue_uses_scope_of_call() {
        let s = with_xkl(
            settings_for(None),
            MailSettings {
                home_bbs: "OE2XZR".into(),
                ..Default::default()
            },
        );
        let store = Store::open_memory().unwrap();
        // Heimat-Box von OE2XKL gilt; OE2WAO hat keine.
        assert!(validate_outgoing(&s, "OE2XKL", "OE1ABC", "Hallo", "x").is_ok());
        assert!(validate_outgoing(&s, "OE2WAO", "OE1ABC", "Hallo", "x").is_err());
        let id = queue_in(&s, "OE2XKL", &store, "OE1ABC", "Hallo", "x", &[]).unwrap();
        assert_eq!(store.mail_get(id).unwrap().unwrap().own_call, "OE2XKL");
        let out = store.mail_of("OE2XKL").outbox().unwrap();
        assert_eq!(out.iter().map(|m| m.id).collect::<Vec<_>>(), vec![id]);
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
        // 7plus ebenso in den Postausgang des Rufzeichens.
        let dir = tempfile::tempdir().unwrap();
        let f = file_at(dir.path(), "hallo.txt", b"Hallo 7plus\r\n");
        let set = sevenplus_prepare(&s, "OE2XKL", &f, "OE1ABC", None).unwrap();
        let q = sevenplus_queue(&store, "OE2XKL", "OE1ABC", &set).unwrap();
        assert!(q
            .mail_ids
            .iter()
            .all(|i| store.mail_get(*i).unwrap().unwrap().own_call == "OE2XKL"));
    }

    #[test]
    fn decrypt_uses_mail_own_call_key() {
        use hamterm_app::store::mail::NewMail;
        // Empfänger: Standard OE2WAO, dazu OE2XKL; beide Schlüssel im Tresor.
        let dr = tempfile::tempdir().unwrap();
        let mut vr = Vault::new(dr.path().to_path_buf(), Box::new(XorProtector));
        hamterm_app::keys::ensure_station_key(&mut vr, "OE2WAO").unwrap();
        let pk_xkl = hamterm_app::keys::ensure_station_key(&mut vr, "OE2XKL")
            .unwrap()
            .public();
        // Absender OE1XYZ verschlüsselt an OE2XKL.
        let ds = tempfile::tempdir().unwrap();
        let mut vs = Vault::new(ds.path().to_path_buf(), Box::new(XorProtector));
        let mut ss = settings_for(None);
        ss.set_single_call("OE1XYZ", 0);
        ss.calls[0].mail.home_bbs = "OE1XAB".into();
        ss.advanced.emergency.enabled = true;
        ss.advanced.emergency.legal_ack_at = Some(1);
        let store_s = Store::open_memory().unwrap();
        store_s.key_seen("OE2XKL", &pk_xkl, 1, None).unwrap();
        let id = queue_encrypted_in(
            &ss,
            "OE1XYZ",
            &store_s,
            &mut vs,
            "OE2XKL @ OE2XZR",
            "Lage",
            "Strom aus",
            None,
        )
        .unwrap();
        let raw = store_s.mail_raw(id).unwrap().unwrap();
        assert!(raw.starts_with(b"Secure hamterm message from OE1XYZ"));
        let text = hamterm_app::mail::parse::decode_text(&raw, ss.calls[0].mail.charset);
        let store_r = Store::open_memory().unwrap();
        let insert = |call: &str| {
            store_r
                .mail_of(call)
                .insert(&NewMail {
                    folder: MailFolder::Inbox,
                    board: String::new(),
                    remote_id: "x".into(),
                    article_no: None,
                    radio_no: None,
                    from_addr: "oe1xyz@oe1xab".into(),
                    to_addr: "oe2xkl@oe2xzr".into(),
                    subject: "x".into(),
                    date_ms: None,
                    size: 1,
                    lines: 1,
                    body: Some(text.clone()),
                    raw_headers: String::new(),
                    unread: true,
                    raw: None,
                })
                .unwrap()
                .unwrap()
        };
        // Mail an OE2XKL: Schlüssel von OE2XKL, obwohl OE2WAO Standard ist.
        let at_xkl = insert("OE2XKL");
        let r = decrypt_in(&store_r, &mut vr, at_xkl).unwrap();
        assert_eq!(r.error, None);
        let d = r.mail.unwrap();
        assert_eq!((d.subject.as_str(), d.text.as_str()), ("Lage", "Strom aus"));
        // Dieselbe Mail beim Spiegel von OE2WAO: dessen Schlüssel passt nicht.
        let at_wao = insert("OE2WAO");
        let r = decrypt_in(&store_r, &mut vr, at_wao).unwrap();
        assert_eq!((r.mail, r.error), (None, Some(OpenError::NotForThisKey)));
    }

    /// TCP-Abgleich für OE2XKL: dessen Benutzer und Passwort, dessen Spiegel;
    /// Rubrik-Artikel über die Kennung mit dem Konto von OE2XKL.
    #[test]
    fn sync_uses_call_user_and_login() {
        let b = TestBox::start("OE2XKL", "xkl-pw");
        b.add_mail("M1", &mail_raw("M1"));
        let group = "ampr.bbs.vereine.oevsv";
        let date = chrono::Utc::now()
            .format("%a, %d %b %Y %H:%M:%S")
            .to_string();
        b.add_article(
            group,
            "ART1",
            "oe1abc@oe1xab",
            "Treffen",
            &date,
            "Artikeltext\n",
        );
        // OE2WAO (Standard) ohne TCP, OE2XKL gegen die Box.
        let s = with_xkl(settings_for(None), tcp_mail(&b));
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        store
            .mail_of("OE2XKL")
            .subscribe(group, true, 30, now_ms())
            .unwrap();
        let m = s.mail_of("OE2XKL").unwrap().clone();
        let restore = AtomicBool::new(false);
        let emit = |_s: MailStatus| {};
        let creds = UserCreds("OE2XKL", "xkl-pw");
        let ctx = SyncCtx {
            shared: &shared,
            settings: &s,
            call: "OE2XKL",
            mail: &m,
            creds: &creds,
            store: &store,
            restoring: &restore,
            emit: &emit,
        };
        let rep = sync_once(&ctx, now_ms()).unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!((rep.new_personal, rep.new_board), (1, 1));
        assert!(b.pop_login_ok());
        let xkl = store.mail_of("OE2XKL");
        assert_eq!(xkl.list(MailFolder::Inbox, "", "", 10).unwrap().len(), 1);
        assert!(xkl.last_sync().unwrap().is_some());
        let wao = store.mail_of("OE2WAO");
        assert!(wao.list(MailFolder::Inbox, "", "", 10).unwrap().is_empty());
        assert_eq!(wao.last_sync().unwrap(), None);
        // Artikel über die Kennung: Konto von OE2XKL (OE2WAO hat keinen Host).
        let row = &xkl.list(MailFolder::Board, group, "", 10).unwrap()[0];
        assert!(row.body.is_none());
        let idle = AtomicBool::new(false);
        let got = get_with_fetch(&store, &s, &idle, row.id).unwrap();
        assert!(got.body.as_deref().unwrap().contains("Artikeltext"));
    }

    /// Funk-Abgleich für OE2XKL: eigenes Fach in der Box, eigener Spiegel.
    #[test]
    fn radio_uses_call_of_sync() {
        use hamterm_app::mail::radio::bcmsim::BcmSim;
        let mut m = MailSettings::default();
        m.radio.box_call = "OE0BOX-8".into();
        m.radio.port = 1;
        m.radio.enabled = true;
        let s = with_xkl(routes(false, false), m.clone());
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let sim = BcmSim::new("OE2XKL", "OE0BOX").personal(
            3,
            ')',
            "OE5ZYX",
            "29.11.26",
            "16:38",
            "Testnachricht",
            "Dies ist ein Test.",
            "TB[OE0BOX01Z",
        );
        let restore = AtomicBool::new(false);
        let emit = |_s: MailStatus| {};
        let ctx = SyncCtx {
            shared: &shared,
            settings: &s,
            call: "OE2XKL",
            mail: &m,
            creds: &UserCreds("OE2XKL", "x"),
            store: &store,
            restoring: &restore,
            emit: &emit,
        };
        let sim = Mutex::new(Some(sim));
        let connect = |_r: &RadioRoute, _a: &AtomicBool, on: &dyn Fn(u64)| {
            on(1);
            Ok(Box::new(sim.lock().unwrap().take().unwrap().link()) as Box<dyn BoxLink>)
        };
        let rep = radio_once(&ctx, now_ms(), RadioScope::Full, &connect).unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.new_personal, 1);
        assert_eq!(
            store
                .mail_of("OE2XKL")
                .list(MailFolder::Inbox, "", "", 10)
                .unwrap()
                .len(),
            1
        );
        assert!(store
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap()
            .is_empty());
    }

    /// Funk-Abgleich mit einer FBB-Box (Boxtyp automatisch): erster Besuch
    /// beantwortet mit Name und QTH des eigenen Rufzeichens, Heimat-Box =
    /// Box-Rufzeichen ohne SSID; Box-Angabe im Bericht.
    #[test]
    fn radio_once_with_fbb_uses_station_answers() {
        use hamterm_app::mail::radio::mbl::MblKind;
        use hamterm_app::mail::radio::mblsim::MblSim;
        use hamterm_app::settings::BoxType;
        let mut m = MailSettings::default();
        m.radio.box_call = "OE0BOX-8".into();
        m.radio.port = 1;
        m.radio.enabled = true;
        m.radio.box_type = BoxType::Auto;
        let mut s = with_xkl(routes(false, false), m.clone());
        let xkl = s.calls.iter_mut().find(|c| c.call == "OE2XKL").unwrap();
        xkl.name = "Karl".into();
        xkl.qth = "Hallein".into();
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let sim = MblSim::new(MblKind::Fbb, "OE2XKL", "OE0BOX")
            .new_user()
            .personal(5, "DL1ABC", "Neu", "Hallo Karl");
        let state = sim.state();
        let restore = AtomicBool::new(false);
        let emit = |_s: MailStatus| {};
        let ctx = SyncCtx {
            shared: &shared,
            settings: &s,
            call: "OE2XKL-3",
            mail: &m,
            creds: &UserCreds("OE2XKL", "x"),
            store: &store,
            restoring: &restore,
            emit: &emit,
        };
        let sim = Mutex::new(Some(sim));
        let connect = |_r: &RadioRoute, _a: &AtomicBool, on: &dyn Fn(u64)| {
            on(1);
            Ok(Box::new(sim.lock().unwrap().take().unwrap().link()) as Box<dyn BoxLink>)
        };
        let rep = radio_once(&ctx, now_ms(), RadioScope::Full, &connect).unwrap();
        assert_eq!(rep.errors, Vec::<String>::new());
        assert_eq!(rep.box_info.as_deref(), Some("FBB 7.05f"));
        assert_eq!(rep.new_personal, 1);
        let answers = state.lock().unwrap().answers.clone();
        assert_eq!(answers, ["Karl", "Hallein", "OE0BOX", "-"]);
    }

    /// Datenbank-Datei; `add_unassigned` legt Zeilen ohne Rufzeichen an
    /// (Stand bis 0.8.0).
    fn add_unassigned(path: &Path, store: &Store, n: usize) {
        for i in 0..n {
            store
                .mail_of("X0TMP")
                .queue("OE1ABC", &format!("M{i}"), "x")
                .unwrap();
        }
        let c = rusqlite::Connection::open(path).unwrap();
        c.execute(
            "UPDATE mail_messages SET own_call = '' WHERE own_call = 'X0TMP'",
            [],
        )
        .unwrap();
    }

    #[test]
    fn startup_migrates_mail_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        add_unassigned(&path, &store, 2);
        assert_eq!(store.mail_unassigned().unwrap(), 2);
        // Umstellungs-Ziel der Einstellungen geht dem Standard-Rufzeichen vor.
        let mut s = with_xkl(settings_for(None), MailSettings::default());
        s.pending_mail_owner = Some("OE2XKL".into());
        assert_eq!(assign_mail_rows(&store, &s), 2);
        assert_eq!(store.mail_of("OE2XKL").outbox().unwrap().len(), 2);
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
        assert_eq!(assign_mail_rows(&store, &s), 0);
    }

    #[test]
    fn migration_target_survives_start_without_database() {
        // Erster 0.8.1-Start: altes [mail] von OE2XKL, Datenbank nicht
        // verfügbar; die Einstellungen werden im neuen Format gespeichert.
        let cfg = tempfile::tempdir().unwrap();
        let toml = "[station]\ndefault_profile = 1\n\n[[calls]]\ncall = \"OE2WAO\"\n\n\
                    [[calls.profiles]]\nid = 1\nssids = [0]\n\n[[calls]]\ncall = \"OE2XKL\"\n\n\
                    [[calls.profiles]]\nid = 2\nssids = [0]\n\n[mail]\ncall = \"OE2XKL\"\nhost = \"x\"\n";
        std::fs::write(cfg.path().join("settings.toml"), toml).unwrap();
        let (first, migrated) = Settings::load_migrating(cfg.path());
        assert!(migrated);
        assert_eq!(first.mail_migration_target().as_deref(), Some("OE2XKL"));
        first.save(cfg.path()).unwrap();
        // Nächster Start mit Datenbank: das Ziel ist noch bekannt.
        let (mut next, _) = Settings::load_migrating(cfg.path());
        assert_eq!(next.mail_migration_target().as_deref(), Some("OE2XKL"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        add_unassigned(&path, &store, 2);
        // Vor dem Zuordnen bleibt das Ziel stehen.
        assert!(!settle_pending_mail_owner(&store, &mut next));
        assert_eq!(assign_mail_rows(&store, &next), 2);
        assert_eq!(store.mail_of("OE2XKL").outbox().unwrap().len(), 2);
        // Zugeordnet: Ziel gelöscht (einmal), danach gespeichert ohne Ziel.
        assert!(settle_pending_mail_owner(&store, &mut next));
        assert_eq!(next.mail_migration_target(), None);
        assert!(!settle_pending_mail_owner(&store, &mut next));
        next.save(cfg.path()).unwrap();
        assert_eq!(Settings::load(cfg.path()).mail_migration_target(), None);
    }

    #[test]
    fn mail_rows_owner_recorded_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        add_unassigned(&path, &store, 1);
        // Erster Start ohne Rufzeichen: nichts zugeordnet, nichts gemerkt.
        assert_eq!(assign_mail_rows(&store, &Settings::default()), 0);
        assert_eq!(store.mail_unassigned().unwrap(), 1);
        // Später das erste Rufzeichen OE2XKL: es bekommt die Zeilen.
        let mut first = Settings::default();
        first.set_single_call("OE2XKL", 0);
        assert_eq!(assign_mail_rows(&store, &first), 1);
        // Gemerkt: weitere unzugeordnete Zeilen gehen an OE2XKL, nicht an das
        // inzwischen gewählte Standard-Rufzeichen OE2WAO.
        add_unassigned(&path, &store, 1);
        let later = with_xkl(settings_for(None), MailSettings::default());
        assert_eq!(assign_mail_rows(&store, &later), 1);
        assert_eq!(store.mail_of("OE2XKL").outbox().unwrap().len(), 2);
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
        // Gemerktes Rufzeichen gelöscht: Zeilen bleiben unzugeordnet.
        add_unassigned(&path, &store, 1);
        assert_eq!(assign_mail_rows(&store, &settings_for(None)), 0);
        assert_eq!(store.mail_unassigned().unwrap(), 1);
        assert!(store.mail_of("OE2WAO").outbox().unwrap().is_empty());
    }

    /// Ein Abgleich ordnet vorher unzugeordnete Zeilen zu (kein Abgleich in
    /// einen leeren Spiegel, der danach mit alten Zeilen kollidierte).
    #[test]
    fn sync_assigns_mail_rows_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        add_unassigned(&path, &store, 1);
        let shared = MailShared::default();
        // Ohne Host: der Abgleich selbst wird abgelehnt, die Zuordnung läuft.
        let s = settings_for(None);
        let r = run(&shared, &s, &FakeCreds(Ok(Some("x"))), &store, false);
        assert_eq!(r.result.err().as_deref(), Some(MSG_NO_HOST));
        assert_eq!(store.mail_unassigned().unwrap(), 0);
        assert_eq!(store.mail_of("OE2WAO").outbox().unwrap().len(), 1);
    }

    // ------------------------------------------------ Läufer je Rufzeichen (0.8.1)

    /// Tresor-Attrappe: dasselbe Passwort für jeden Benutzer.
    struct AnyCreds(Option<&'static str>);

    impl Credentials for AnyCreds {
        fn secret(
            &self,
            _call: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(kind, SecretKind::Mail);
            Ok(self.0.map(|p| Zeroizing::new(p.to_string())))
        }
    }

    /// Funkweg über `port`, ohne TCP.
    fn radio_mail(port: u32) -> MailSettings {
        let mut m = MailSettings::default();
        m.radio.box_call = "OE0BOX-8".into();
        m.radio.port = port;
        m.radio.enabled = true;
        m.radio.interval_min = 30;
        m
    }

    /// TCP-Weg (ohne Box dahinter) mit Intervall `iv`.
    fn tcp_iv(iv: u32) -> MailSettings {
        MailSettings {
            host: "box.ampr.at".into(),
            tcp_enabled: true,
            interval_min: iv,
            ..Default::default()
        }
    }

    /// OE2WAO mit `a`, OE2XKL mit `b`.
    fn two_calls(a: MailSettings, b: MailSettings) -> Settings {
        let mut s = settings_for(None);
        s.calls[0].mail = a;
        with_xkl(s, b)
    }

    #[test]
    fn each_call_has_own_interval() {
        let now = 1_000 * MIN;
        let s = two_calls(tcp_iv(10), tcp_iv(30));
        let shared = MailShared::default();
        shared.set_started(0);
        for c in ["OE2WAO", "OE2XKL"] {
            shared.inner().of(c).last_attempt_ms = Some(now - 10 * MIN);
        }
        let (queue, refused) = plan_round(now, &s, &shared, &[], false);
        assert!(refused.is_empty());
        assert_eq!(
            queue,
            vec![Due {
                call: "OE2WAO".into(),
                wake: None,
                plan: RunPlan::Tcp
            }],
            "nach 10 min nur OE2WAO fällig"
        );
        // Nach 30 min beide, früher fällig zuerst.
        shared.inner().of("OE2WAO").last_attempt_ms = Some(now - 12 * MIN);
        shared.inner().of("OE2XKL").last_attempt_ms = Some(now - 35 * MIN);
        let (queue, _) = plan_round(now, &s, &shared, &[], false);
        let calls: Vec<&str> = queue.iter().map(|d| d.call.as_str()).collect();
        assert_eq!(calls, vec!["OE2XKL", "OE2WAO"]);
        // Wartezeit: die kürzeste der beiden Takte.
        shared.inner().of("OE2WAO").last_attempt_ms = Some(now - 10 * MIN + 4_000);
        shared.inner().of("OE2XKL").last_attempt_ms = Some(now - 30 * MIN + 9_000);
        assert_eq!(round_wait(now, &s, &shared), Duration::from_secs(4));
        // Status: `next_ms` je Rufzeichen aus dessen eigenem Takt.
        let creds = AnyCreds(Some("x"));
        let a = build_status(&shared, &s, "OE2WAO", &creds, None);
        let b = build_status(&shared, &s, "OE2XKL", &creds, None);
        assert_eq!((a.call.as_str(), b.call.as_str()), ("OE2WAO", "OE2XKL"));
        assert_eq!(a.next_ms, Some(now + 4_000));
        assert_eq!(b.next_ms, Some(now + 9_000));
    }

    #[test]
    fn radio_same_port_runs_sequentially_with_note() {
        let mut s = two_calls(radio_mail(1), radio_mail(1));
        // Ohne Namen zeigt die Notiz die Nummer des Ports.
        s.ports.retain(|p| p.id != PortId(1));
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let restore = AtomicBool::new(false);
        let events = Mutex::new(Vec::<MailStatus>::new());
        let emit = |st: MailStatus| events.lock().unwrap().push(st);
        let creds = AnyCreds(None);
        let order = Mutex::new(Vec::<String>::new());
        let active = std::sync::atomic::AtomicUsize::new(0);
        let max = std::sync::atomic::AtomicUsize::new(0);
        let notes_seen = Mutex::new(Vec::<(String, Option<String>)>::new());
        let connect = |call: &str,
                       _m: &MailSettings,
                       _r: &RadioRoute,
                       _a: &AtomicBool,
                       _on: &dyn Fn(u64)|
         -> Result<Box<dyn BoxLink>, RadioError> {
            let n = active.fetch_add(1, Ordering::SeqCst) + 1;
            max.fetch_max(n, Ordering::SeqCst);
            order.lock().unwrap().push(call.to_string());
            for other in ["OE2WAO", "OE2XKL"] {
                let st = build_status(&shared, &s, other, &creds, None);
                notes_seen
                    .lock()
                    .unwrap()
                    .push((format!("{call}→{other}"), st.note));
            }
            active.fetch_sub(1, Ordering::SeqCst);
            Err(RadioError::Route("Knoten X erreichte Y nicht".into()))
        };
        let (queue, _) = plan_round(now_ms(), &s, &shared, &[], false);
        assert_eq!(queue.len(), 2);
        let env = RoundEnv {
            shared: &shared,
            settings: &s,
            creds: &creds,
            store: &store,
            restoring: &restore,
            emit: &emit,
            connect: &connect,
        };
        run_round(&env, &queue);
        assert_eq!(*order.lock().unwrap(), vec!["OE2WAO", "OE2XKL"]);
        assert_eq!(max.load(Ordering::SeqCst), 1, "nie zwei zugleich");
        let seen = notes_seen.into_inner().unwrap();
        let note = |k: &str| seen.iter().find(|(x, _)| x == k).unwrap().1.clone();
        assert_eq!(
            note("OE2WAO→OE2XKL").as_deref(),
            Some("wartet auf Port 1 (OE2WAO gleicht ab)")
        );
        assert_eq!(note("OE2WAO→OE2WAO"), None);
        assert_eq!(note("OE2XKL→OE2XKL"), None, "Notiz weg, sobald dran");
        // Ereignis trägt die Notiz mit dem Rufzeichen.
        assert!(events.lock().unwrap().iter().any(|e| e.call == "OE2XKL"
            && e.note.as_deref() == Some("wartet auf Port 1 (OE2WAO gleicht ab)")));
        // Beide Läufe beendet, mit eigenem Fehler.
        for c in ["OE2WAO", "OE2XKL"] {
            let st = build_status(&shared, &s, c, &creds, None);
            assert!(!st.running);
            assert_eq!(st.radio.state, RouteState::Failed, "{c}");
        }
        // Mit Namen zeigt die Notiz den Namen des Ports.
        let mut named = s.clone();
        named.ports.push(hamterm_app::settings::PortSettings {
            id: PortId(1),
            name: "2m Direwolf".into(),
            enabled: true,
            kind: hamterm_app::settings::PortKind::Axudp {
                remote_host: "127.0.0.1".into(),
                remote_port: 10094,
                local_port: 10094,
                keepalive: true,
            },
            link: Default::default(),
            tx_charset: Default::default(),
        });
        assert_eq!(
            waiting_note(&named, PortId(1), "OE2XKL"),
            "wartet auf Port 2m Direwolf (OE2XKL gleicht ab)"
        );
    }

    #[test]
    fn button_syncs_only_that_call() {
        let now = 1_000 * MIN;
        let s = two_calls(tcp_iv(15), tcp_iv(15));
        let shared = MailShared::default();
        shared.set_started(0);
        for c in ["OE2WAO", "OE2XKL"] {
            shared.inner().of(c).last_attempt_ms = Some(now - MIN);
        }
        shared.wake("oe2xkl-3");
        let Wake::Woken(wakes) = shared.wait(Duration::from_millis(10)) else {
            panic!("Weckruf erwartet");
        };
        assert_eq!(wakes, vec![("OE2XKL".to_string(), WakeKind::Button)]);
        let (queue, _) = plan_round(now, &s, &shared, &wakes, false);
        assert_eq!(
            queue,
            vec![Due {
                call: "OE2XKL".into(),
                wake: Some(WakeKind::Button),
                plan: RunPlan::Tcp
            }]
        );
        // Knopf/Weg vor Intervall: OE2WAO fällig, OE2XKL „Jetzt über TCP“.
        shared.inner().of("OE2WAO").last_attempt_ms = Some(now - 20 * MIN);
        let route = [("OE2XKL".to_string(), WakeKind::Route(SyncRoute::Tcp))];
        let (queue, _) = plan_round(now, &s, &shared, &route, false);
        let calls: Vec<&str> = queue.iter().map(|d| d.call.as_str()).collect();
        assert_eq!(calls, vec!["OE2XKL", "OE2WAO"]);
        // Knopf ohne Weg: Grund nur beim gedrückten Rufzeichen.
        let s2 = two_calls(tcp_iv(15), MailSettings::default());
        let (queue, refused) = plan_round(now, &s2, &shared, &wakes, false);
        assert!(queue.iter().all(|d| d.call != "OE2XKL"));
        assert_eq!(refused, vec![("OE2XKL".to_string(), MSG_MAIL_OFF)]);
        // Abbruch nur für das Rufzeichen, das ihn verlangt.
        shared.abort_radio("OE2XKL");
        assert!(shared.abort_requested("OE2XKL"));
        assert!(!shared.abort_requested("OE2WAO"));
        // Abgleich läuft: nur bei diesem Rufzeichen.
        shared.begin_round("OE2XKL");
        assert!(shared.call_busy("OE2XKL") && !shared.call_busy("OE2WAO"));
        shared.end_round();
        assert!(!shared.call_busy("OE2XKL"));
    }

    #[test]
    fn error_of_one_call_does_not_block_other() {
        // OE2WAO: Box nicht erreichbar (Port geschlossen); OE2XKL: Test-Box.
        let closed = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let b = TestBox::start("OE2XKL", "geheim");
        b.add_mail("M1", &mail_raw("M1"));
        let mut dead = tcp_mail(&b);
        dead.pop3_port = closed;
        dead.smtp_port = closed;
        dead.nntp_port = closed;
        let s = two_calls(dead, tcp_mail(&b));
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let restore = AtomicBool::new(false);
        let emit = |_st: MailStatus| {};
        let creds = AnyCreds(Some("geheim"));
        let connect = |_c: &str,
                       _m: &MailSettings,
                       _r: &RadioRoute,
                       _a: &AtomicBool,
                       _on: &dyn Fn(u64)|
         -> Result<Box<dyn BoxLink>, RadioError> { panic!("kein Funk") };
        let (queue, _) = plan_round(now_ms(), &s, &shared, &[], false);
        let calls: Vec<&str> = queue.iter().map(|d| d.call.as_str()).collect();
        assert_eq!(calls, vec!["OE2WAO", "OE2XKL"]);
        let env = RoundEnv {
            shared: &shared,
            settings: &s,
            creds: &creds,
            store: &store,
            restoring: &restore,
            emit: &emit,
            connect: &connect,
        };
        run_round(&env, &queue);
        let a = build_status(&shared, &s, "OE2WAO", &creds, Some(&store));
        let x = build_status(&shared, &s, "OE2XKL", &creds, Some(&store));
        assert_eq!(a.tcp.state, RouteState::Failed);
        assert!(a.last_ok_ms.is_none());
        assert_eq!(x.tcp.state, RouteState::Active, "{:?}", x.last_report);
        assert!(x.last_ok_ms.is_some());
        assert_eq!(x.counts.inbox_unread, 1);
        assert_eq!(a.counts.inbox_unread, 0);
    }

    #[test]
    fn overview_lists_calls_default_first() {
        let mut s = two_calls(MailSettings::default(), tcp_iv(15));
        // OE2XKL vorn in der Liste, OE2WAO bleibt Standard-Rufzeichen.
        s.calls.reverse();
        assert_eq!(s.default_call(), Some("OE2WAO"));
        let store = Store::open_memory().unwrap();
        let shared = MailShared::default();
        let id = store
            .mail_of("OE2XKL")
            .queue("OE1ABC", "Hallo", "x")
            .unwrap();
        assert!(id > 0);
        store
            .mail_of("OE2XKL")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "R1".into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2xkl@oe2xzr".into(),
                subject: "Hallo".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some("x".into()),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap();
        shared.inner().of("OE2XKL").current = Some(SyncRoute::Tcp);
        let o = overview_in(&shared, &s, Some(&store));
        assert_eq!(
            o,
            vec![
                MailOverview {
                    call: "OE2WAO".into(),
                    configured: false,
                    unread: 0,
                    unread_prbox: 0,
                    unread_winlink: 0,
                    running: false,
                    winlink: false,
                    winlink_visible: false,
                },
                MailOverview {
                    call: "OE2XKL".into(),
                    configured: true,
                    unread: 1,
                    unread_prbox: 1,
                    unread_winlink: 0,
                    running: true,
                    winlink: false,
                    winlink_visible: false,
                },
            ]
        );
        let json = serde_json::to_string(&o[1]).unwrap();
        assert!(
            json.contains("\"call\":\"OE2XKL\"") && json.contains("\"unread\":1"),
            "{json}"
        );
        // Ohne Datenbank: Zähler 0.
        assert_eq!(overview_in(&shared, &s, None)[1].unread, 0);
    }

    #[test]
    fn removed_call_state_dropped() {
        let s = two_calls(tcp_iv(15), tcp_iv(15));
        let shared = MailShared::default();
        shared.inner().of("OE2XKL").last_attempt_ms = Some(5);
        shared.inner().of("OE2WAO").last_attempt_ms = Some(6);
        shared.retain_calls(&s);
        assert!(shared.has_state("OE2XKL") && shared.has_state("OE2WAO"));
        let only = settings_for(None);
        shared.retain_calls(&only);
        assert!(!shared.has_state("OE2XKL"), "Zustand verworfen");
        assert_eq!(shared.times("OE2WAO").last_tcp_ms, Some(6));
        // Wieder eingetragen: frischer Zustand.
        assert_eq!(shared.times("OE2XKL").last_tcp_ms, None);
        // Geänderte Mail-Einstellungen je Rufzeichen.
        let mut changed = s.clone();
        changed.calls[1].mail.interval_min = 20;
        assert_eq!(changed_mail_calls(&s, &changed), vec!["OE2XKL".to_string()]);
        assert!(changed_mail_calls(&s, &s).is_empty());
        let mut first = s.clone();
        first.calls.truncate(1);
        assert_eq!(
            changed_mail_calls(&first, &s),
            vec!["OE2XKL".to_string()],
            "neu eingetragen"
        );
    }

    #[test]
    fn leftover_rows_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let store = Store::open(&path).unwrap();
        add_unassigned(&path, &store, 1);
        let noted = Mutex::new(None);
        // Ziel OE2XKL gemerkt und zugeordnet.
        let xkl = with_xkl(settings_for(None), MailSettings::default());
        let mut only_xkl = xkl.clone();
        only_xkl.calls.remove(0);
        assert_eq!(assign_mail_rows_noted(&store, &only_xkl, &noted), 1);
        assert_eq!(*noted.lock().unwrap(), Some("0:OE2XKL:true".into()));
        // Ziel nicht mehr eingetragen: Stand gemerkt, danach nichts erneut.
        add_unassigned(&path, &store, 1);
        let wao = settings_for(None);
        assert_eq!(assign_mail_rows_noted(&store, &wao, &noted), 0);
        assert_eq!(*noted.lock().unwrap(), Some("1:OE2XKL:false".into()));
        assert_eq!(assign_mail_rows_noted(&store, &wao, &noted), 0);
        assert_eq!(*noted.lock().unwrap(), Some("1:OE2XKL:false".into()));
        // Stand geändert (Ziel wieder eingetragen): wird zugeordnet.
        assert_eq!(assign_mail_rows_noted(&store, &xkl, &noted), 1);
        assert_eq!(store.mail_unassigned().unwrap(), 0);
    }

    #[test]
    fn wake_while_other_call_runs_sets_waiting_note() {
        let s = two_calls(radio_mail(1), radio_mail(1));
        let shared = MailShared::default();
        let creds = AnyCreds(None);
        let note = |c: &str| build_status(&shared, &s, c, &creds, None).note;
        // Niemand dran: Weckruf ohne Notiz.
        assert!(!shared.wake_noting(&s, "OE2XKL", WakeKind::Button));
        assert_eq!(note("OE2XKL"), None);
        shared.wait(Duration::ZERO);
        // OE2WAO ist dran (noch ohne Funk): allgemeine Notiz.
        shared.begin_round("OE2WAO");
        assert!(shared.wake_noting(&s, "oe2xkl", WakeKind::Fetch));
        assert_eq!(
            note("OE2XKL").as_deref(),
            Some("wartet (OE2WAO gleicht ab)")
        );
        // OE2WAO funkt über denselben Port: Notiz mit Port.
        shared.inner().of("OE2WAO").current = Some(SyncRoute::Radio);
        assert!(shared.wake_noting(&s, "OE2XKL", WakeKind::Button));
        assert_eq!(
            note("OE2XKL").as_deref(),
            Some("wartet auf Port 1 (OE2WAO gleicht ab)")
        );
        // Anderer Port: allgemeine Notiz.
        let other = two_calls(radio_mail(1), radio_mail(2));
        assert!(shared.wake_noting(&other, "OE2XKL", WakeKind::Button));
        assert_eq!(
            note("OE2XKL").as_deref(),
            Some("wartet (OE2WAO gleicht ab)")
        );
        // Eigener Weckruf des laufenden Rufzeichens: keine Notiz.
        assert!(!shared.wake_noting(&s, "OE2WAO", WakeKind::Button));
        assert_eq!(note("OE2WAO"), None);
        // Die Warte-Notiz geht einer älteren Notiz vor, solange sie gesetzt ist.
        shared.set_note("OE2XKL", Some("alt".into()));
        assert_eq!(
            note("OE2XKL").as_deref(),
            Some("wartet (OE2WAO gleicht ab)")
        );
        shared.end_round();
        // Nicht eingeplant (z. B. abgelehnt): Notiz verschwindet, Ereignis nötig.
        assert_eq!(shared.clear_stale_waiting(&[]), vec!["OE2XKL".to_string()]);
        assert_eq!(note("OE2XKL").as_deref(), Some("alt"));
        assert!(shared.clear_stale_waiting(&[]).is_empty());
        // Eingeplant: Notiz bleibt bis zum eigenen Durchgang.
        shared.set_waiting("OE2XKL", Some("wartet".into()));
        let due = Due {
            call: "OE2XKL".into(),
            wake: Some(WakeKind::Button),
            plan: RunPlan::Radio,
        };
        assert!(shared.clear_stale_waiting(&[due]).is_empty());
    }

    /// Durchgang zweier Funk-Rufzeichen, in dem während des Laufs von
    /// OE2WAO der Weckruf `kind` für OE2XKL kommt; liefert die Reihenfolge der
    /// Läufe und die danach noch offenen Weckrufe.
    fn round_with_wake_during_turn(first: Option<WakeKind>, kind: WakeKind) -> (Vec<String>, Wake) {
        let s = two_calls(radio_mail(1), radio_mail(2));
        let shared = MailShared::default();
        let store = Store::open_memory().unwrap();
        let restore = AtomicBool::new(false);
        let emit = |_: MailStatus| {};
        let creds = AnyCreds(None);
        let order = Mutex::new(Vec::<String>::new());
        let connect = |call: &str,
                       _m: &MailSettings,
                       _r: &RadioRoute,
                       _a: &AtomicBool,
                       _on: &dyn Fn(u64)|
         -> Result<Box<dyn BoxLink>, RadioError> {
            order.lock().unwrap().push(call.to_string());
            if call == "OE2WAO" {
                shared.wake_noting(&s, "OE2XKL", kind);
            }
            Err(RadioError::Route("Knoten X erreichte Y nicht".into()))
        };
        let wakes: Vec<(String, WakeKind)> = first
            .map(|w| vec![("OE2XKL".to_string(), w)])
            .unwrap_or_default();
        let mut queue = plan_round(now_ms(), &s, &shared, &[], false).0;
        if let Some(w) = first {
            queue = plan_round(now_ms(), &s, &shared, &wakes, false).0;
            assert_eq!(queue[0].call, "OE2XKL", "Knopf zuerst: {w:?}");
            queue.reverse();
        }
        assert_eq!(queue.len(), 2);
        let env = RoundEnv {
            shared: &shared,
            settings: &s,
            creds: &creds,
            store: &store,
            restoring: &restore,
            emit: &emit,
            connect: &connect,
        };
        run_round(&env, &queue);
        let order = order.into_inner().unwrap();
        (order, shared.wait(Duration::ZERO))
    }

    #[test]
    fn wake_for_queued_call_is_consumed_at_its_turn() {
        // Weckruf für ein schon eingeplantes Rufzeichen: läuft einmal, kein
        // zweiter Durchgang in der nächsten Runde.
        let (order, rest) = round_with_wake_during_turn(None, WakeKind::Button);
        assert_eq!(order, vec!["OE2WAO", "OE2XKL"]);
        assert_eq!(rest, Wake::Timeout);
        let (order, rest) = round_with_wake_during_turn(Some(WakeKind::Button), WakeKind::Soft);
        assert_eq!(order, vec!["OE2WAO", "OE2XKL"]);
        assert_eq!(rest, Wake::Timeout);
    }

    fn winlink_inbox(store: &Store, call: &str, mid: &str) -> i64 {
        store
            .winlink_of(call)
            .insert_received(
                &hamterm_app::store::mail::NewMail {
                    folder: MailFolder::Inbox,
                    board: String::new(),
                    remote_id: mid.into(),
                    article_no: None,
                    radio_no: None,
                    from_addr: "OE1ABC".into(),
                    to_addr: call.into(),
                    subject: format!("Winlink {mid}"),
                    date_ms: Some(1_000),
                    size: 1,
                    lines: 1,
                    body: Some("x".into()),
                    raw_headers: String::new(),
                    unread: true,
                    raw: None,
                },
                mid,
            )
            .unwrap()
            .unwrap()
    }

    #[test]
    fn mail_list_account_filter() {
        let store = Store::open_memory().unwrap();
        let pr = store
            .mail_of("OE2WAO")
            .queue("OE1ABC", "PR-Box", "x")
            .unwrap();
        let wl = winlink_inbox(&store, "OE2WAO", "WLMID0000001");
        let ids = |account: Option<StoreAccount>, folder: MailFolder| -> Vec<i64> {
            list_in(&store, "OE2WAO", account, folder, "", "")
                .unwrap()
                .iter()
                .map(|m| m.id)
                .collect()
        };
        // Ohne Konto: PR-Box wie bisher.
        assert_eq!(ids(None, MailFolder::Outbox), vec![pr]);
        assert!(ids(None, MailFolder::Inbox).is_empty());
        assert_eq!(ids(Some(StoreAccount::PrBox), MailFolder::Outbox), vec![pr]);
        assert_eq!(
            ids(Some(StoreAccount::Winlink), MailFolder::Inbox),
            vec![wl]
        );
        assert!(ids(Some(StoreAccount::Winlink), MailFolder::Outbox).is_empty());
        // Rubriken gibt es bei Winlink nicht.
        assert!(ids(Some(StoreAccount::Winlink), MailFolder::Board).is_empty());
        // Alles gelesen: nur im gewählten Konto.
        let pr_in = store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "R1".into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2wao@oe2xzr".into(),
                subject: "PR".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some("x".into()),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            mark_all_read_in(
                &store,
                "OE2WAO",
                Some(StoreAccount::Winlink),
                MailFolder::Inbox,
                ""
            )
            .unwrap(),
            1
        );
        assert!(store.mail_get(pr_in).unwrap().unwrap().unread);
        assert!(!store.mail_get(wl).unwrap().unwrap().unread);
        // Übersicht: Ungelesene beider Konten, Winlink eingerichtet.
        winlink_inbox(&store, "OE2WAO", "WLMID0000002");
        let mut s = Settings::default();
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        s.set_single_call("OE2WAO", 0);
        let shared = MailShared::default();
        let o = overview_in(&shared, &s, Some(&store));
        assert_eq!((o[0].unread, o[0].winlink), (2, false));
        s.calls[0].winlink.enabled = true;
        assert!(overview_in(&shared, &s, Some(&store))[0].winlink);
    }

    #[test]
    fn overview_counts_per_account() {
        let store = Store::open_memory().unwrap();
        for id in ["R1", "R2"] {
            store
                .mail_of("OE2WAO")
                .insert(&hamterm_app::store::mail::NewMail {
                    folder: MailFolder::Inbox,
                    board: String::new(),
                    remote_id: id.into(),
                    article_no: None,
                    radio_no: None,
                    from_addr: "oe1abc@oe1xab".into(),
                    to_addr: "oe2wao@oe2xzr".into(),
                    subject: "PR".into(),
                    date_ms: None,
                    size: 0,
                    lines: 0,
                    body: Some("x".into()),
                    raw_headers: String::new(),
                    unread: true,
                    raw: None,
                })
                .unwrap()
                .unwrap();
        }
        winlink_inbox(&store, "OE2WAO", "WLMID0000001");
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
        s.calls[0].winlink.enabled = true;
        let shared = MailShared::default();
        let key = |s: &Settings| {
            let o = &overview_in(&shared, s, Some(&store))[0];
            (
                o.unread_prbox,
                o.unread_winlink,
                o.unread,
                o.winlink,
                o.winlink_visible,
            )
        };
        assert_eq!(key(&s), (2, 1, 3, true, true));
        // Notfall aus: Winlink unsichtbar, nicht gezählt.
        s.advanced.emergency.enabled = false;
        assert_eq!(key(&s), (2, 0, 2, false, false));
        // Notfall an, Winlink aus, aber Mail vorhanden: sichtbar.
        s.advanced.emergency.enabled = true;
        s.calls[0].winlink.enabled = false;
        assert_eq!(key(&s), (2, 1, 3, false, true));
    }

    #[test]
    fn mark_read_and_delete_report_winlink_call() {
        // Gelesen/Löschen einer Winlink-Mail: Rufzeichen für den
        // Winlink-Zähler; PR-Box-Mail: keines.
        let store = Store::open_memory().unwrap();
        let shared = MailShared::default();
        let wl = winlink_inbox(&store, "OE2WAO", "WLMID0000009");
        assert_eq!(
            mark_read_in(&store, wl, true).unwrap(),
            Some("OE2WAO".to_string())
        );
        assert!(!store.mail_get(wl).unwrap().unwrap().unread);
        let pr = store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "R9".into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2wao@oe2xzr".into(),
                subject: "PR".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some("x".into()),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        assert_eq!(mark_read_in(&store, pr, true).unwrap(), None);
        assert_eq!(
            delete_in(&shared, &store, wl).unwrap(),
            Some("OE2WAO".to_string())
        );
        assert!(store.mail_get_visible(wl).unwrap().is_none());
        assert_eq!(delete_in(&shared, &store, pr).unwrap(), None);
    }

    #[test]
    fn mail_delete_winlink_is_local() {
        let store = Store::open_memory().unwrap();
        let shared = MailShared::default();
        let wl = winlink_inbox(&store, "OE2WAO", "WLMID0000003");
        delete_mail(&shared, &store, wl).unwrap();
        let m = store.mail_get(wl).unwrap().unwrap();
        assert!(!m.delete_pending, "Winlink löscht nie in der Box");
        assert!(store.mail_get_visible(wl).unwrap().is_none());
        // Nicht erneut geholt.
        assert!(store
            .winlink_of("OE2WAO")
            .known_mids()
            .unwrap()
            .contains("WLMID0000003"));
        // PR-Box-Posteingang wie bisher: Löschen in der Box vorgemerkt.
        let pr = store
            .mail_of("OE2WAO")
            .insert(&hamterm_app::store::mail::NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "R2".into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2wao@oe2xzr".into(),
                subject: "PR".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body: Some("x".into()),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap()
            .unwrap();
        delete_mail(&shared, &store, pr).unwrap();
        assert!(store.mail_get(pr).unwrap().unwrap().delete_pending);
        // Winlink-Postausgang: gesperrt, solange der Winlink-Abgleich läuft,
        // nicht aber durch einen PR-Box-Abgleich.
        let out = store
            .winlink_of("OE2WAO")
            .queue_mime("OE1ABC", "x", b"To: OE1ABC\n\nx", "OUTMID000001")
            .unwrap();
        let restoring = AtomicBool::new(false);
        let _pr_guard = begin_sync(&shared.running, &restoring).unwrap();
        let g = shared.winlink.begin("OE2WAO", &restoring).unwrap();
        assert!(delete_mail(&shared, &store, out).is_err());
        drop(g);
        delete_mail(&shared, &store, out).unwrap();
        assert!(store.mail_get(out).unwrap().is_none());
        // Einspielen wartet auch auf den Winlink-Abgleich.
        drop(_pr_guard);
        let g = shared.winlink.begin("OE2WAO", &restoring).unwrap();
        assert!(mail_idle(&shared).is_err());
        drop(g);
        assert!(mail_idle(&shared).is_ok());
    }

    #[test]
    fn winlink_outbox_not_editable() {
        let store = Store::open_memory().unwrap();
        let shared = MailShared::default();
        let raw: &[u8] = b"To: OE1ABC\nSubject: Alt\n\nAlter Text\n";
        let id = store
            .winlink_of("OE2WAO")
            .queue_mime("OE1ABC", "Alt", raw, "EDITMID00001")
            .unwrap();
        let e = update_outbox(
            &shared,
            &store,
            id,
            "OE1ABC",
            "Neu",
            "Neuer Text",
            hamterm_app::settings::MailCharset::Utf8,
        )
        .unwrap_err();
        assert_eq!(e, MSG_WINLINK_NOT_EDITABLE);
        // Nichts verändert: Anzeige und gesendete Fassung bleiben gleich.
        let m = store.mail_get(id).unwrap().unwrap();
        assert_eq!(m.subject, "Alt");
        assert_eq!(store.mail_raw(id).unwrap().as_deref(), Some(raw));
        // PR-Box-Postausgang bleibt bearbeitbar.
        let pr = store.mail_of("OE2WAO").queue("OE1ABC", "Alt", "x").unwrap();
        update_outbox(
            &shared,
            &store,
            pr,
            "OE1ABC",
            "Neu",
            "y",
            hamterm_app::settings::MailCharset::Utf8,
        )
        .unwrap();
        assert_eq!(store.mail_get(pr).unwrap().unwrap().subject, "Neu");
    }

    /// Entwürfe über die Brücke: anlegen, ändern, beim Kontowechsel
    /// verschieben, öffnen (fehlende Anhänge gemeldet), löschen.
    #[test]
    fn draft_bridge_save_move_get_delete() {
        use hamterm_app::store::drafts::DraftData;
        let store = Store::open_memory().unwrap();
        let shared = MailShared::default();
        let dir = tempfile::tempdir().unwrap();
        let da = dir.path().join("da.txt");
        std::fs::write(&da, b"12345").unwrap();
        let weg = dir.path().join("weg.txt").to_string_lossy().into_owned();
        let d = DraftData {
            to: "OE1ABC".into(),
            subject: "Entwurf".into(),
            body: "Text".into(),
            files: vec![da.to_string_lossy().into_owned(), weg.clone()],
            encrypt: true,
            ..Default::default()
        };
        let id = draft_save_in(&store, "OE2WAO", StoreAccount::PrBox, None, &d).unwrap();
        assert_eq!(
            draft_save_in(&store, "OE2WAO", StoreAccount::PrBox, Some(id), &d).unwrap(),
            id
        );
        // „Senden über“ geändert: Speichern verschiebt ins andere Konto.
        assert_eq!(
            draft_save_in(&store, "OE2WAO", StoreAccount::Winlink, Some(id), &d).unwrap(),
            id
        );
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().account,
            StoreAccount::Winlink
        );
        assert_eq!(store.winlink_of("OE2WAO").counts().unwrap().drafts, 1);
        assert_eq!(store.mail_of("OE2WAO").counts().unwrap().drafts, 0);
        // Ein fremdes Rufzeichen verschiebt nichts.
        assert!(draft_save_in(&store, "OE2XKL", StoreAccount::PrBox, Some(id), &d).is_err());
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().account,
            StoreAccount::Winlink
        );
        // Öffnen: vorhandene Datei mit Größe, fehlende als Hinweis.
        let g = draft_get_in(&store, id).unwrap();
        assert_eq!(g.account, StoreAccount::Winlink);
        assert_eq!(g.call, "OE2WAO");
        assert_eq!(g.draft, d);
        assert_eq!(g.files.len(), 1);
        assert_eq!(g.files[0].size, 5);
        assert_eq!(g.missing, vec![weg]);
        // Nur Entwürfe.
        let q = store.mail_of("OE2WAO").queue("OE1ABC", "x", "y").unwrap();
        assert!(draft_get_in(&store, q).is_err());
        assert!(draft_delete_in(&shared, &store, q).is_err());
        assert!(store.mail_get(q).unwrap().is_some());
        draft_delete_in(&shared, &store, id).unwrap();
        assert!(store.mail_get(id).unwrap().is_none());
        assert!(draft_delete_in(&shared, &store, id).is_err());
    }
}
