//! Tauri-Brücke: Befehle der Oberfläche an die Engine und Weiterleitung
//! der Engine-Ereignisse an das Fenster (Ereignis `"engine"`).
//!
//! `EngineHandle::command` blockiert (bis ca. 10 s); alle Befehle rufen es
//! deshalb über `spawn_blocking` auf, nie direkt im Haupt-Thread.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::NaiveDateTime;
use hamterm_app::aprs_settings::own_aprs_call;
use hamterm_app::backup::{self, BackupInfo, InspectError, Part, SafetyEntry, Target};
use hamterm_app::diagnostics::{LogControl, TARGET_APP};
use hamterm_app::engine::{AprsMsgAction, BulletinAction, BulletinSpec, OwnBulletin};
use hamterm_app::engine::{ObjectPreview, ObjectSpec, OwnObject};
use hamterm_app::groupkey::{self, GroupKey};
use hamterm_app::hmode::sec::{check_code, fingerprint_text};
use hamterm_app::incoming::{station_values, Directory, Unavailable};
use hamterm_app::journal::JournalHandle;
use hamterm_app::keys;
use hamterm_app::own_calls::{profile_label, ProfileId};
use hamterm_app::settings::{validate_ports, Settings};
use hamterm_app::store::aprs::{AprsMsgRow, AprsRoute};
use hamterm_app::store::{
    ContactStats, GroupKeyInfo, LogEntry, LogFilter, Station, StationKind, StationLogin, Store,
    TrustStatus,
};
use hamterm_app::tabs::TabStore;
use hamterm_app::template::{self, date_style, format_last_conn, Rendered, Values};
use hamterm_app::tiles::{SystemClock, TileKey, TileResult, TileStatus, Tiles, UreqFetch};
use hamterm_app::update::{UpdateStatus, Updates};
use hamterm_app::vault::{SecretKind, Vault};
use hamterm_app::weburl::validate_url;
use hamterm_app::{
    locator, ssid, Command, CommandReply, Credentials, EngineHandle, Event, SessionId,
    TransferDirection, TransferProtocol, TxCompression,
};
use hamterm_ax25::{Callsign, LinkState};
use hamterm_transport::{PortId, SerialPortInfo};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::broadcast::error::RecvError;

use crate::mail::MailShared;
use zeroize::Zeroizing;

/// Name des Tauri-Ereignisses, über das `Event` als JSON ankommt.
pub const EVENT_NAME: &str = "engine";

/// Spiegel der laufenden Sitzungen (die Engine bietet keine Abfrage dafür),
/// aufgebaut aus dem Ereignisstrom; Grundlage für `preview_ssid`.
#[derive(Default)]
pub struct SessionMirror {
    live: HashMap<SessionId, (Callsign, Callsign, PortId)>,
}

impl SessionMirror {
    pub fn apply(&mut self, e: &Event) {
        match e {
            Event::SessionOpened {
                id,
                local,
                remote,
                port,
                ..
            } => {
                if let (Ok(l), Ok(r)) = (Callsign::parse(local), Callsign::parse(remote)) {
                    self.live.insert(*id, (l, r, *port));
                }
            }
            Event::SessionState {
                id,
                state: LinkState::Disconnected,
                ..
            } => {
                self.live.remove(id);
            }
            _ => {}
        }
    }

    fn active(&self) -> Vec<(Callsign, Callsign, PortId)> {
        self.live.values().cloned().collect()
    }
}

pub struct AppState {
    pub engine: Arc<EngineHandle>,
    pub settings: Mutex<Settings>,
    pub config_dir: PathBuf,
    /// Datenordner (`logs/`, `backups/`).
    pub data_dir: PathBuf,
    /// Passwort-Tresor; dieselbe Instanz nutzt auch die Anmelde-Automatik der Engine.
    pub vault: Arc<Mutex<Vault>>,
    pub mirror: Arc<Mutex<SessionMirror>>,
    forwarding: AtomicBool,
    /// Ein Einspielen läuft (nur eines gleichzeitig, siehe `with_exclusive_restore`).
    restore_running: AtomicBool,
    /// Zweite Verbindung zur Datenbank, nur für die Befehle (`None` = nicht nutzbar).
    store: Arc<Mutex<Option<Store>>>,
    /// Fehlertext beim Öffnen der Datenbank.
    store_error: Option<String>,
    /// Journal-Thread; beim Programmende nach `DisconnectAll` abschließen.
    pub journal: Mutex<Option<JournalHandle>>,
    /// Stufe der Protokolldatei (`None` = ohne Protokolldatei gestartet).
    pub log: Option<LogControl>,
    /// Hinweise für den Start (Schlüssel der Oberflächentexte), siehe
    /// [`startup_note_keys`].
    pub startup_notes: Vec<String>,
    /// Offene Terminal-Tabs für den nächsten Start.
    pub tabs: Arc<TabStore>,
    /// Zustand des Mail-Abgleichs (Läufer-Thread und Befehle).
    pub mail: Arc<MailShared>,
    /// Kartenkacheln (Ablage `<data_dir>/tiles`, Abruf von den Quellen).
    pub tiles: Arc<Tiles>,
    /// Geländehöhe aus SRTM-Dateien in `<data_dir>/srtm`.
    pub elevation: Arc<hamterm_app::srtm::Elevation>,
    /// Hinweis auf neue Versionen (`<data_dir>/update.json`).
    pub updates: Arc<Updates>,
}

impl AppState {
    /// `db`: Befehls-Verbindung oder Fehlertext beim Öffnen.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        engine: Arc<EngineHandle>,
        settings: Settings,
        config_dir: PathBuf,
        data_dir: PathBuf,
        vault: Arc<Mutex<Vault>>,
        db: Result<Store, String>,
        journal: Option<JournalHandle>,
        log: Option<LogControl>,
        startup_notes: Vec<String>,
        tabs: Arc<TabStore>,
    ) -> Self {
        let (store, store_error) = match db {
            Ok(s) => (Some(s), None),
            Err(e) => (None, Some(e)),
        };
        // Eigener Ordner: „Ablage leeren“ löscht alles darunter.
        let tiles = Tiles::new(
            data_dir.join(TILES_DIR),
            settings.map.clone(),
            env!("CARGO_PKG_VERSION"),
        );
        let elevation = Arc::new(hamterm_app::srtm::Elevation::new(
            data_dir.join(hamterm_app::srtm::SRTM_DIR),
        ));
        let updates = Arc::new(Updates::new(
            &data_dir,
            env!("CARGO_PKG_VERSION"),
            Box::new(UreqFetch::with_user_agent("hamterm")),
            Box::new(SystemClock),
        ));
        AppState {
            engine,
            updates,
            tiles,
            elevation,
            settings: Mutex::new(settings),
            config_dir,
            data_dir,
            vault,
            mirror: Arc::new(Mutex::new(SessionMirror::default())),
            forwarding: AtomicBool::new(false),
            restore_running: AtomicBool::new(false),
            store: Arc::new(Mutex::new(store)),
            store_error,
            journal: Mutex::new(journal),
            log,
            startup_notes,
            tabs,
            mail: Arc::new(MailShared::default()),
        }
    }

    /// Läuft gerade ein Einspielen? (Mail-Abgleich wird dann übersprungen.)
    pub fn restore_flag(&self) -> &AtomicBool {
        &self.restore_running
    }

    /// Fehlertext beim Öffnen der Datenbank (`None` = nutzbar).
    pub fn store_error(&self) -> Option<&str> {
        self.store_error.as_deref()
    }

    /// Die Befehls-Verbindung zur Datenbank (nur kurz sperren).
    pub fn command_store(&self) -> &Arc<Mutex<Option<Store>>> {
        &self.store
    }
}

/// Ordner der Kartenkacheln im Datenordner.
pub const TILES_DIR: &str = "tiles";

/// Dateiname der Datenbank im Ordner der Einstellungen.
pub const DB_FILE: &str = "hamterm.db";

/// Öffnet die Datenbank dreimal (Journal, Befehle, Engine). Eine
/// schreibgeschützte Datei gilt als nicht nutzbar: das Protokoll könnte nicht
/// geschrieben werden.
pub fn open_databases(config_dir: &Path) -> Result<(Store, Store, Store), String> {
    // Beim ersten Start gibt es den Ordner eventuell noch nicht.
    std::fs::create_dir_all(config_dir)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", config_dir.display()))?;
    let path = config_dir.join(DB_FILE);
    if std::fs::metadata(&path).is_ok_and(|m| m.permissions().readonly()) {
        return Err(format!("{} ist schreibgeschützt", path.display()));
    }
    let journal = Store::open(&path)?;
    // Nur lesend geöffnet (Rechte, die das Attribut oben nicht zeigt).
    if journal.read_only() {
        return Err(format!("{} ist schreibgeschützt", path.display()));
    }
    let commands = Store::open(&path)?;
    let engine = Store::open(&path)?;
    Ok((journal, commands, engine))
}

/// Verzeichnis für die Engine. Die App übergibt IMMER eines: ohne Datenbank
/// den Ersatz `Unavailable`, damit `accept = known/none` abweist statt
/// stillschweigend alle anzunehmen (`None` hieße "alles annehmen").
pub fn engine_directory(db: Option<Store>) -> Box<dyn Directory> {
    match db {
        Some(store) => Box::new(store),
        None => Box::new(Unavailable),
    }
}

pub fn db_unavailable(error: Option<&str>) -> String {
    format!(
        "Datenbank nicht verfügbar: {}",
        error.unwrap_or("unbekannter Fehler")
    )
}

/// Führt `f` mit der Befehls-Verbindung aus; ohne Datenbank ein Fehlertext.
pub fn with_db<T>(
    store: &Mutex<Option<Store>>,
    error: Option<&str>,
    f: impl FnOnce(&Store) -> Result<T, String>,
) -> Result<T, String> {
    let guard = store.lock().map_err(|e| e.to_string())?;
    match guard.as_ref() {
        Some(s) => f(s),
        None => Err(db_unavailable(error)),
    }
}

/// Datenbankzugriff außerhalb des Haupt-Threads (wie `run_command`).
pub(crate) async fn db_call<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Store) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let store = state.store.clone();
    let error = state.store_error.clone();
    tauri::async_runtime::spawn_blocking(move || with_db(&store, error.as_deref(), f))
        .await
        .map_err(|e| format!("Datenbankzugriff abgebrochen: {e}"))?
}

/// Daten für die Info-Spalte: Eintrag nach der Zuordnungsregel, Zählung aus
/// dem Protokoll, Entfernung/Richtung vom eigenen Locator.
#[derive(Serialize, Debug, PartialEq)]
pub struct StationInfo {
    pub station: Option<Station>,
    pub stats: ContactStats,
    pub distance_km: Option<f64>,
    pub bearing_deg: Option<f64>,
    pub compass: Option<String>,
}

/// Fehlt oder ist ein Locator ungültig, entfallen Entfernung und Richtung.
pub fn compute_station_info(
    store: &Store,
    own_locator: &str,
    call: &str,
) -> Result<StationInfo, String> {
    let station = store.find_station(call)?;
    let mut stats = store.contact_stats(call)?;
    // Anzahl je Rufzeichen, Datum je Verzeichniseintrag (eigene SSID-Einträge getrennt).
    stats.last_ms = store.entry_last_ms(call)?;
    let db = station
        .as_ref()
        .and_then(|s| locator::distance_bearing(own_locator.trim(), &s.locator));
    Ok(StationInfo {
        station,
        stats,
        distance_km: db.map(|(d, _)| d),
        bearing_deg: db.map(|(_, b)| b),
        compass: db.map(|(_, b)| locator::compass(b).to_string()),
    })
}

#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct SsidPreview {
    pub call: String,
    pub auto: bool,
}

/// Ersatz-Ereignis für übersprungene Ereignisse (Empfänger hinkt nach).
pub fn lagged_event(n: u64) -> Event {
    Event::Error {
        message: format!("Anzeige hinkt nach: {n} Ereignisse übersprungen"),
    }
}

/// Dateiname des Mitschnitts: `hamterm-YYYY-MM-DD-HHMMSS.pcap`.
pub fn capture_file_name(now: NaiveDateTime) -> String {
    now.format("hamterm-%Y-%m-%d-%H%M%S.pcap").to_string()
}

/// Pfad für einen neuen Mitschnitt; ein vorhandener wird nie überschrieben
/// (`exists` entscheidet; bei Kollision `-2`, `-3`, ...).
pub fn capture_path(dir: &Path, now: NaiveDateTime, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let first = dir.join(capture_file_name(now));
    if !exists(&first) {
        return first;
    }
    let stem = now.format("hamterm-%Y-%m-%d-%H%M%S").to_string();
    (2u32..)
        .map(|n| dir.join(format!("{stem}-{n}.pcap")))
        .find(|p| !exists(p))
        .unwrap_or(first)
}

/// Berechnet die SSID-Vorschau aus Station, laufenden Sitzungen und Port.
pub fn compute_preview(
    settings: &Settings,
    active: &[(Callsign, Callsign, PortId)],
    remote: &str,
    profile: ProfileId,
) -> Result<SsidPreview, String> {
    let Some((entry, prof)) = settings
        .profile(profile)
        .filter(|(e, _)| !e.call.trim().is_empty())
    else {
        return Err("Eigenes Rufzeichen fehlt in den Einstellungen".into());
    };
    let own = Callsign::parse(entry.call.trim())
        .map_err(|_| format!("Eigenes Rufzeichen ungültig: {}", entry.call))?;
    let remote = Callsign::parse(remote.trim())
        .map_err(|_| format!("Rufzeichen ungültig: {}", remote.trim()))?;
    // Dieselbe Pool-Wahl wie beim Verbinden.
    let (call, auto) = ssid::choose_in_pool(
        &own,
        &prof.ssids,
        &remote,
        active,
        settings.station.auto_ssid,
    )
    .map_err(|_| format!("Keine freie SSID in {}", profile_label(entry, prof)))?;
    let text = if call.ssid == 0 {
        call.call.clone()
    } else {
        format!("{}-{}", call.call, call.ssid)
    };
    Ok(SsidPreview { call: text, auto })
}

async fn run_command(engine: &Arc<EngineHandle>, c: Command) -> Result<CommandReply, String> {
    let engine = engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.command(c))
        .await
        .map_err(|e| format!("Befehl abgebrochen: {e}"))?
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.settings.lock().map_err(|e| e.to_string())?.clone())
}

/// Speichert die Einstellungen, übernimmt sie in `AppState` und wendet sie
/// in der Engine an. Blockiert (Datei, Engine-Antwort): nur außerhalb des
/// Haupt-Threads aufrufen.
/// Prüft die Einstellungen vor dem Speichern. Port-Kennungen in
/// Unterkonfigurationen, die es nicht (mehr) gibt, entfallen still (z. B. ein
/// eben gelöschter Port).
fn prepare_for_save(mut settings: Settings) -> Result<Settings, String> {
    // Notfallfunktionen nie ohne bestätigten Rechtshinweis speichern.
    settings.advanced.emergency.validate()?;
    settings.drop_unknown_profile_ports();
    // Aufgehobenes altes Mail beim ersten Rufzeichen übernehmen, nicht erst beim nächsten Start.
    let _ = settings.adopt_pending_mail();
    hamterm_app::settings::validate_calls(&settings.calls)?;
    Ok(settings)
}

/// Grundrufzeichen, die in `old` eingetragen sind und in `new` fehlen.
fn removed_calls(old: &Settings, new: &Settings) -> Vec<String> {
    old.calls
        .iter()
        .filter(|c| new.call_entry(&c.call).is_none())
        .filter_map(|c| call_base(&c.call))
        .collect()
}

/// Löscht die Mails der Rufzeichen `calls`; ein Fehler wird nur protokolliert
/// (die Einstellungen sind dann schon gespeichert). Zahl der gelöschten Zeilen.
fn delete_mail_of_calls(store: &Store, calls: &[String]) -> usize {
    let mut total = 0;
    for call in calls {
        match store.mail_delete_call(call) {
            Ok(n) => {
                total += n;
                tracing::info!(target: TARGET_APP, "Rufzeichen {call} entfernt: {n} Mail-Einträge gelöscht");
            }
            Err(e) => {
                tracing::warn!(target: TARGET_APP, "Mails von {call} nicht gelöscht: {e}");
            }
        }
    }
    total
}

/// Speichert und wendet an; gibt die entfernten Rufzeichen zurück (löscht
/// selbst nie Mails, siehe [`purge_removed_mail`]).
pub(crate) fn apply_settings_blocking(
    state: &AppState,
    settings: Settings,
) -> Result<Vec<String>, String> {
    let mut settings = prepare_for_save(settings)?;
    // Das Umstellungs-Ziel alter Mail-Zeilen kennt die Oberfläche nicht: es
    // bleibt, bis der Start es nach dem Zuordnen löscht.
    if settings.pending_mail_owner.is_none() {
        settings.pending_mail_owner = state
            .settings
            .lock()
            .ok()
            .and_then(|s| s.pending_mail_owner.clone());
    }
    settings
        .save(&state.config_dir)
        .map_err(|e| format!("Einstellungen konnten nicht gespeichert werden: {e}"))?;
    if let Some(log) = &state.log {
        log.set_level(settings.diagnostics.log_level);
    }
    state.tabs.set_enabled(settings.terminal.restore_tabs);
    state.tiles.set_settings(settings.map.clone());
    let old = std::mem::replace(
        &mut *state.settings.lock().map_err(|e| e.to_string())?,
        settings.clone(),
    );
    // Neues Rufzeichen: eigener Schlüssel dafür; alte bleiben im Tresor.
    let new_calls: Vec<String> = settings
        .calls
        .iter()
        .filter(|c| old.call_entry(&c.call).is_none() && call_base(&c.call).is_some())
        .map(|c| c.call.clone())
        .collect();
    spawn_station_key_ensure(&state.vault, new_calls);
    let removed = removed_calls(&old, &settings);
    state
        .engine
        .command(Command::ApplySettings(settings))
        .map(|_| removed)
}

/// Entfernte Rufzeichen nehmen ihre Mails mit. NUR auf dem Speicherweg des
/// Nutzers (`save_settings`) aufrufen: ein Einspielen (Backup) oder ein
/// Schalter darf nie Mails löschen (sie liegen außerhalb des Backups).
fn purge_removed_mail(state: &AppState, removed: &[String]) {
    if removed.is_empty() {
        return;
    }
    if state.restore_flag().load(Ordering::SeqCst) {
        // Während eines Einspielens nie Mails löschen (die Datenbank wird
        // gerade ersetzt); die Zeilen bleiben unsichtbar liegen.
        tracing::warn!(
            target: TARGET_APP,
            "Mails entfernter Rufzeichen nicht gelöscht: Einspielen läuft ({})",
            removed.join(", ")
        );
        return;
    }
    for call in removed {
        // Läuft gerade ein Abgleich, wird er abgebrochen; der Läufer vergisst
        // den Zustand des Rufzeichens. Restrisiko: ein Lauf, der zwischen
        // Abbruch und Löschen noch Zeilen schreibt, hinterlässt unsichtbare
        // Reste (kein Rufzeichen mehr, das sie anzeigt).
        if state.mail.call_busy(call) {
            state.mail.abort_radio(call);
        }
    }
    match state.command_store().lock() {
        Ok(g) => match g.as_ref() {
            Some(s) => {
                delete_mail_of_calls(s, removed);
            }
            None => tracing::warn!(
                target: TARGET_APP,
                "Mails entfernter Rufzeichen nicht gelöscht: {}",
                db_unavailable(state.store_error())
            ),
        },
        Err(e) => tracing::warn!(target: TARGET_APP, "Mails nicht gelöscht: {e}"),
    }
    state.mail.nudge();
}

/// Speichert die Einstellungen. Bei geändertem Funkweg (oder mit
/// `radio_login` aus Optionen → Mail → Funk) legt es die Knoten als Kontakt
/// Typ Digi und den Box-Kontakt an; Hinweise dazu kommen zurück und als
/// Ereignis `mail_hints`. Scheitert nur das Anlegen, sind die Einstellungen
/// trotzdem gespeichert (der Fehler steht in den Hinweisen).
#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    settings: Settings,
    radio_login: Option<crate::mail::RadioLogin>,
) -> Result<Vec<String>, String> {
    // Doppelte Geräte/Adressen/UDP-Ports und ungültige KISS-Kanäle nicht
    // speichern. Nur hier: ein Backup spielt seine Einstellungen unverändert
    // ein (die Engine bereinigt beim Übernehmen, `Settings::sanitize`).
    validate_ports(&settings.ports)?;
    for c in &settings.calls {
        c.mail.validate()?;
        c.winlink.packet.validate()?;
        c.winlink.modem.validate()?;
    }
    settings.aprs.validate()?;
    settings.map.validate()?;
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let old_settings = state.settings.lock().map_err(|e| e.to_string())?.clone();
        // Neu eingetragene Modemprogramme startet hamterm nur nach einer
        // Rückfrage außerhalb der Oberfläche (Sprache aus dem gespeicherten
        // Stand, nicht aus dem neuen).
        let programs = old_settings.new_modem_programs(&settings);
        if !programs.is_empty()
            && !crate::modem_confirm::confirm(&app, &old_settings.ui.lang, &programs)?
        {
            return Err(crate::modem_confirm::MSG_NOT_CONFIRMED.to_string());
        }
        // Rufzeichen, deren Mail-Einstellungen sich geändert haben.
        let changed = crate::mail::changed_mail_calls(&old_settings, &settings);
        // Box-Anmeldung aus Optionen → Mail gilt dem dort gewählten Rufzeichen; unbekannt ist ein Fehler.
        let login_call = match &radio_login {
            Some(l) => Some(crate::mail::mail_call_in(&settings, &l.own_call)?),
            None => None,
        };
        let empty = hamterm_app::settings::MailSettings::default();
        let contacts: Vec<_> = settings
            .calls
            .iter()
            .map(|c| {
                let old = old_settings.mail_of(&c.call).unwrap_or(&empty).clone();
                let login = radio_login.as_ref().filter(|_| {
                    login_call
                        .as_deref()
                        .is_some_and(|l| c.call.eq_ignore_ascii_case(l))
                });
                (c.call.clone(), old, c.mail.clone(), login.cloned())
            })
            .collect();
        let removed = apply_settings_blocking(&state, settings)?;
        purge_removed_mail(&state, &removed);
        let hints = with_db(&state.store, state.store_error.as_deref(), |s| {
            let mut hints = Vec::new();
            for (call, old, new, login) in &contacts {
                hints.extend(crate::mail::radio_contacts_in(
                    s,
                    old,
                    new,
                    login.as_ref(),
                    call,
                )?);
            }
            Ok(hints)
        })
        .unwrap_or_else(|e| vec![format!("Kontakte für den Funkweg nicht angelegt: {e}")]);
        if !hints.is_empty() {
            let _ = app.emit(crate::mail::MAIL_HINTS_EVENT, &hints);
        }
        if !changed.is_empty() {
            // Weg-Knöpfe (eingerichtet/ein) der geänderten Rufzeichen neu
            // zeichnen; der Läufer plant mit dem neuen Takt.
            for call in &changed {
                crate::mail::emit_call_status_blocking(&app, call);
            }
            state.mail.nudge();
        }
        Ok(hints)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Gespeicherte Tabs vom letzten Programmlauf (`None`: keine, ausgeschaltet
/// oder unbrauchbar). Inhalt bestimmt die Oberfläche.
#[tauri::command]
pub fn load_tabs(state: State<'_, AppState>) -> Option<String> {
    state.tabs.load()
}

/// Neuester Schnappschuss der offenen Tabs; geschrieben wird gedrosselt
/// (Hintergrund-Thread) und beim Programmende.
/// Läuft nicht auf dem Haupt-Thread (Prüfen großer Schnappschüsse).
#[tauri::command(async)]
pub fn put_tabs(state: State<'_, AppState>, json: String) -> Result<(), String> {
    state.tabs.put(json)
}

#[tauri::command]
pub fn preview_ssid(
    state: State<'_, AppState>,
    remote: String,
    profile: u32,
) -> Result<SsidPreview, String> {
    let settings = state.settings.lock().map_err(|e| e.to_string())?;
    let active = state.mirror.lock().map_err(|e| e.to_string())?.active();
    compute_preview(&settings, &active, &remote, profile)
}

/// Eigenes Rufzeichen mit SSID (SSID 0 ohne Zusatz), wie in der SSID-Vorschau.
fn own_call_text(settings: &Settings) -> String {
    let Some((entry, profile)) = settings.default_profile() else {
        return String::new();
    };
    match profile.lowest().unwrap_or(0) {
        0 => entry.call.trim().to_string(),
        ssid => format!("{}-{ssid}", entry.call.trim()),
    }
}

/// Werte für die Textvorschau: eigene Daten aus den Einstellungen, dazu eine
/// Beispiel-Gegenstelle (bekannt oder unbekannt). `last_conn_ms` ist der
/// Zeitpunkt der angenommenen früheren Verbindung (nur für "bekannt").
///
/// Mit `call` (z. B. Absender einer Mail) kommen die eigenen Daten von diesem
/// Rufzeichen und `%mycall%` ist sein Grundrufzeichen, ohne Ausweichen auf ein
/// anderes Rufzeichen; ohne `call` (Vorschau unter Texte) das
/// Standard-Rufzeichen.
pub fn preview_values(
    settings: &Settings,
    call: Option<&str>,
    known: bool,
    now: NaiveDateTime,
    last_conn_ms: i64,
) -> Values {
    let mut v = match call {
        Some(call) => {
            let entry = settings.call_entry(call);
            let mycall = entry.map_or_else(
                || {
                    call.trim()
                        .split('-')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_uppercase()
                },
                |e| e.call.trim().to_ascii_uppercase(),
            );
            station_values(settings, entry, &mycall, now)
        }
        None => {
            let own = settings.default_call().and_then(|c| settings.call_entry(c));
            station_values(settings, own, &own_call_text(settings), now)
        }
    };
    if known {
        v.call = "OE5DXL".into();
        v.name = "Hans".into();
        v.qth = "Linz".into();
        v.last_conn = format_last_conn(
            Some(last_conn_ms),
            date_style(settings.ui.date_format, &settings.ui.lang),
            &settings.ui.lang,
        );
    } else {
        v.call = "OE9ABC-1".into();
    }
    v
}

/// Textvorschau; `call` wählt das eigene Rufzeichen (Mail-Signatur), ohne
/// `call` gilt das Standard-Rufzeichen.
#[tauri::command]
pub fn render_text_preview(
    state: State<'_, AppState>,
    template: String,
    known: bool,
    call: Option<String>,
) -> Result<Rendered, String> {
    let settings = state.settings.lock().map_err(|e| e.to_string())?;
    let now = chrono::Local::now();
    let two_days_ago = now.timestamp_millis() - 2 * 24 * 3600 * 1000;
    let v = preview_values(
        &settings,
        call.as_deref(),
        known,
        now.naive_local(),
        two_days_ago,
    );
    Ok(template::render(&template, &v))
}

/// Verbindung aufbauen; `path` = Pfad (Digipeater `V …` und Knoten, siehe
/// `hamterm_app::route`), leer = direkt.
#[tauri::command]
pub async fn connect(
    state: State<'_, AppState>,
    port: u32,
    profile: u32,
    remote: String,
    path: String,
) -> Result<u64, String> {
    let route = hamterm_app::route::parse_path(&path, &remote)?;
    let c = Command::ConnectPath {
        port: PortId(port),
        profile,
        route,
    };
    match run_command(&state.engine, c).await? {
        CommandReply::Session(id) => Ok(id.0),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Verschlüsselung anfragen (Stationsschlüssel oder Gruppe, Kennung hex).
#[tauri::command]
pub async fn encryption_request(
    state: State<'_, AppState>,
    session: u64,
    group: Option<String>,
) -> Result<(), String> {
    let group = group.as_deref().map(group_id_from_hex).transpose()?;
    let c = Command::EncryptionRequest {
        session: SessionId(session),
        group,
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// Antwort auf die Anfrage der Gegenstelle („Annehmen“ / „Ablehnen“).
#[tauri::command]
pub async fn encryption_answer(
    state: State<'_, AppState>,
    session: u64,
    accept: bool,
) -> Result<(), String> {
    let c = Command::EncryptionAnswer {
        session: SessionId(session),
        accept,
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// Verschlüsselung beenden bzw. eigene Anfrage zurückziehen.
#[tauri::command]
pub async fn encryption_off(state: State<'_, AppState>, session: u64) -> Result<(), String> {
    let c = Command::EncryptionOff {
        session: SessionId(session),
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// „Klartext senden“: Sperre nach dem Ende der Verschlüsselung aufheben.
#[tauri::command]
pub async fn confirm_plaintext(state: State<'_, AppState>, session: u64) -> Result<(), String> {
    let c = Command::ConfirmPlaintext {
        session: SessionId(session),
    };
    run_command(&state.engine, c).await.map(|_| ())
}

#[tauri::command]
pub async fn send(state: State<'_, AppState>, session: u64, text: String) -> Result<u64, String> {
    let c = Command::Send {
        session: SessionId(session),
        text,
    };
    match run_command(&state.engine, c).await? {
        CommandReply::Sent(n) => Ok(n),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

#[tauri::command]
pub async fn disconnect(state: State<'_, AppState>, session: u64) -> Result<(), String> {
    let c = Command::Disconnect {
        session: SessionId(session),
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// Fordert die Stationsdaten einer hamterm-Gegenstelle an (Ergebnis als Ereignis).
#[tauri::command]
pub async fn fetch_peer_info(state: State<'_, AppState>, session: u64) -> Result<(), String> {
    let c = Command::FetchPeerInfo {
        session: SessionId(session),
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// Befehl zum Senden einer Datei; ohne Verfahren gilt AutoBIN.
pub fn send_file_command(
    session: u64,
    path: String,
    compression: TxCompression,
    protocol: Option<TransferProtocol>,
) -> Command {
    Command::SendFile {
        session: SessionId(session),
        path: PathBuf::from(path),
        compression,
        protocol: protocol.unwrap_or_default(),
    }
}

/// Sendet eine Datei per AutoBIN, DIDADIT oder YAPP (Verlauf als Ereignis `Transfer`).
#[tauri::command]
pub async fn send_file(
    state: State<'_, AppState>,
    session: u64,
    path: String,
    compression: TxCompression,
    protocol: Option<TransferProtocol>,
) -> Result<(), String> {
    let c = send_file_command(session, path, compression, protocol);
    run_command(&state.engine, c).await.map(|_| ())
}

/// Löscht die Teildatei (`.part`, `.part.json`) zu `path`; nur direkt im
/// Download-Ordner der Einstellungen.
pub fn discard_partial_in(settings: &Settings, path: &str) -> Result<(), String> {
    let dir = settings.transfer.effective_download_dir();
    hamterm_app::transfer::files::discard_partial(&dir, Path::new(path))
}

/// Verwirft die Teildatei einer abgebrochenen DIDADIT-/YAPP-Übertragung.
#[tauri::command]
pub async fn discard_partial(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let settings = state.settings.lock().map_err(|e| e.to_string())?.clone();
    tauri::async_runtime::spawn_blocking(move || discard_partial_in(&settings, &path))
        .await
        .map_err(|e| format!("Teildatei verwerfen abgebrochen: {e}"))?
}

/// Vorschau des empfangenen JPEG zu `path` als `data:`-URL; nur direkt im
/// Download-Ordner der Einstellungen.
pub fn partial_image_in(settings: &Settings, path: &str) -> Result<String, String> {
    let dir = settings.transfer.effective_download_dir();
    hamterm_app::transfer::image::partial_image(&dir, Path::new(path))
}

/// Bildkarte beim Empfang: bisher empfangener Teil bzw. fertiges Bild.
#[tauri::command]
pub async fn partial_image(state: State<'_, AppState>, path: String) -> Result<String, String> {
    let settings = state.settings.lock().map_err(|e| e.to_string())?.clone();
    tauri::async_runtime::spawn_blocking(move || partial_image_in(&settings, &path))
        .await
        .map_err(|e| format!("Bildvorschau abgebrochen: {e}"))?
}

/// Bricht die laufende Übertragung der Sitzung ab (ohne: wirkungslos).
/// `direction`: im hamterm-Modus nur diese Richtung (ohne: beide).
#[tauri::command]
pub async fn abort_transfer(
    state: State<'_, AppState>,
    session: u64,
    direction: Option<TransferDirection>,
) -> Result<(), String> {
    let c = Command::AbortTransfer {
        session: SessionId(session),
        direction,
    };
    run_command(&state.engine, c).await.map(|_| ())
}

/// Name und Größe einer zum Senden gewählten Datei, dazu der
/// Kompressionsvorschlag (`files::suggest_zip`: ZIP, außer schon gepackt).
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct FileInfo {
    pub name: String,
    pub size: u64,
    pub suggest_zip: bool,
}

/// Liest Name und Größe; Ordner und fehlende Dateien sind ein Fehler.
pub fn read_file_info(path: &Path) -> Result<FileInfo, String> {
    let meta = std::fs::metadata(path)
        .map_err(|e| format!("Datei {} nicht gefunden: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} ist keine Datei", path.display()));
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(FileInfo {
        suggest_zip: hamterm_app::transfer::files::suggest_zip(&name),
        name,
        size: meta.len(),
    })
}

#[tauri::command]
pub async fn file_info(path: String) -> Result<FileInfo, String> {
    tauri::async_runtime::spawn_blocking(move || read_file_info(Path::new(&path)))
        .await
        .map_err(|e| format!("Dateizugriff abgebrochen: {e}"))?
}

/// Zwischenordner der Bildaufbereitung (je Nutzer, im Cache-Ordner).
fn image_temp_dir() -> Result<std::path::PathBuf, String> {
    hamterm_app::transfer::image::temp_dir()
        .ok_or_else(|| "Kein Cache-Ordner verfügbar".to_string())
}

/// Räumt Bilder älter als einen Tag aus dem Zwischenordner (beim Start);
/// ohne Cache-Ordner entfällt das.
pub fn sweep_image_temp() {
    if let Ok(dir) = image_temp_dir() {
        hamterm_app::transfer::image::sweep_temp(&dir, std::time::Duration::from_secs(86_400));
    }
}

/// Bereitet ein Bild zum Senden auf (verkleinern, progressives JPEG).
#[tauri::command]
pub async fn prepare_image(
    path: String,
    max_px: Option<u32>,
    quality: u8,
) -> Result<hamterm_app::transfer::image::PreparedImage, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = image_temp_dir()?;
        hamterm_app::transfer::image::prepare(Path::new(&path), max_px, quality, &dir)
    })
    .await
    .map_err(|e| format!("Bildaufbereitung abgebrochen: {e}"))?
}

/// Legt ein Bild aus der Zwischenablage (Rohdaten im Aufruf, PNG/JPEG) im
/// Zwischenordner ab und gibt den Pfad für den Dialog „Datei übertragen“ zurück.
#[tauri::command]
pub async fn save_pasted_image(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Keine Bilddaten in der Zwischenablage".into());
    };
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let dir = image_temp_dir()?;
        hamterm_app::transfer::image::save_pasted(&bytes, &dir)
            .map(|p| p.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("Einfügen abgebrochen: {e}"))?
}

/// Liest ein Bild direkt aus der Zwischenablage des Systems (Linux: WebKitGTK
/// liefert es beim Einfügen nicht als Datei), legt es als PNG im Zwischenordner
/// ab und gibt den Pfad zurück; `None`, wenn dort kein Bild liegt.
#[tauri::command]
pub async fn paste_clipboard_image() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut cb =
            arboard::Clipboard::new().map_err(|e| format!("Zwischenablage nicht lesbar: {e}"))?;
        let img = match cb.get_image() {
            Ok(img) => img,
            Err(arboard::Error::ContentNotAvailable) => return Ok(None),
            Err(e) => return Err(format!("Zwischenablage nicht lesbar: {e}")),
        };
        let (w, h) = (
            u32::try_from(img.width).map_err(|_| "Bild zu groß".to_string())?,
            u32::try_from(img.height).map_err(|_| "Bild zu groß".to_string())?,
        );
        let png = hamterm_app::transfer::image::rgba_to_png(w, h, img.bytes.into_owned())?;
        let dir = image_temp_dir()?;
        hamterm_app::transfer::image::save_pasted(&png, &dir)
            .map(|p| Some(p.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| format!("Einfügen abgebrochen: {e}"))?
}

/// Standard-Ordner für empfangene Dateien (`<Downloads>/hamterm`).
#[tauri::command]
pub fn default_download_dir() -> String {
    hamterm_app::transfer::files::default_download_dir()
        .to_string_lossy()
        .into_owned()
}

/// Zeigt eine empfangene Datei im Dateimanager (nur Anzeigen, nie Ausführen);
/// geht das nicht, wird ihr Ordner geöffnet.
#[tauri::command]
pub async fn reveal_file(app: AppHandle, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let p = PathBuf::from(&path);
        if !p.is_file() {
            return Err(format!("Datei {} nicht gefunden", p.display()));
        }
        if app.opener().reveal_item_in_dir(&p).is_ok() {
            return Ok(());
        }
        let dir = p
            .parent()
            .filter(|d| d.is_dir())
            .ok_or_else(|| format!("Ordner von {} nicht gefunden", p.display()))?;
        app.opener()
            .open_path(dir.to_string_lossy(), None::<&str>)
            .map_err(|e| format!("Ordner konnte nicht geöffnet werden: {e}"))
    })
    .await
    .map_err(|e| format!("Ordner öffnen abgebrochen: {e}"))?
}

/// Liste der seriellen Ports (Name, ggf. Beschreibung wie „TH-D75“), nach
/// Namen sortiert; bei Fehlern leer.
#[tauri::command]
pub async fn serial_ports() -> Result<Vec<SerialPortInfo>, String> {
    tauri::async_runtime::spawn_blocking(hamterm_transport::list_serial_ports)
        .await
        .map_err(|e| e.to_string())
}

/// CM108-kompatible HID-Geräte für die PTT einer Soundkarte; bei Fehlern leer.
#[tauri::command]
pub async fn cm108_devices() -> Result<Vec<hamterm_transport::HidPttDevice>, String> {
    tauri::async_runtime::spawn_blocking(hamterm_transport::list_cm108_devices)
        .await
        .map_err(|e| e.to_string())
}

/// Tongeräte (Ein- und Ausgänge) für die Port-Art Soundkarte; bei Fehlern leer.
#[tauri::command]
pub async fn audio_devices() -> Result<hamterm_transport::AudioDevices, String> {
    tauri::async_runtime::spawn_blocking(hamterm_transport::list_audio_devices)
        .await
        .map_err(|e| e.to_string())
}

/// Kennung aller angeschlossenen Geräte (Ton, seriell, CM108); ändert sich beim
/// An- und Abstecken.
#[tauri::command]
pub async fn device_fingerprint() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(hamterm_transport::device_fingerprint)
        .await
        .map_err(|e| e.to_string())
}

/// Startet einen ausgefallenen Port (belegt, Name nicht auflösbar) neu.
#[tauri::command]
pub async fn retry_port(state: State<'_, AppState>, port: u32) -> Result<(), String> {
    run_command(&state.engine, Command::RetryPort(PortId(port)))
        .await
        .map(|_| ())
}

/// Bake senden; mit `every_min` danach im Abstand wiederholen.
#[tauri::command]
pub async fn beacon_send(
    state: State<'_, AppState>,
    spec: hamterm_app::engine::BeaconSpec,
    every_min: Option<u32>,
) -> Result<(), String> {
    run_command(&state.engine, Command::Beacon { spec, every_min })
        .await
        .map(|_| ())
}

/// Wiederholte Bake beenden.
#[tauri::command]
pub async fn beacon_stop(state: State<'_, AppState>) -> Result<(), String> {
    run_command(&state.engine, Command::BeaconStop)
        .await
        .map(|_| ())
}

/// Startet eine Spur (TRACE) für das Paar a/b auf einem Port; liefert die Kennung.
#[tauri::command]
pub async fn trace_start(
    state: State<'_, AppState>,
    port: u32,
    a: String,
    b: String,
) -> Result<u32, String> {
    match run_command(
        &state.engine,
        Command::TraceStart {
            port: PortId(port),
            a,
            b,
        },
    )
    .await?
    {
        CommandReply::Trace(id) => Ok(id),
        other => Err(format!("unerwartete Antwort: {other:?}")),
    }
}

/// Beendet eine Spur.
#[tauri::command]
pub async fn trace_stop(state: State<'_, AppState>, id: u32) -> Result<(), String> {
    run_command(&state.engine, Command::TraceStop { id })
        .await
        .map(|_| ())
}

/// Ordner für Mitschnitte: Dokumente, sonst der Benutzerordner (unter Linux
/// ohne XDG-Ordner „Dokumente“ üblich).
fn capture_dir() -> Result<PathBuf, String> {
    let dirs = directories::UserDirs::new();
    pick_capture_dir(
        dirs.as_ref()
            .and_then(|d| d.document_dir().map(Path::to_path_buf))
            .filter(|p| p.is_dir()),
        dirs.as_ref().map(|d| d.home_dir().to_path_buf()),
    )
}

fn pick_capture_dir(documents: Option<PathBuf>, home: Option<PathBuf>) -> Result<PathBuf, String> {
    documents
        .or(home)
        .ok_or_else(|| "Dokumente-Ordner nicht gefunden".to_string())
}

#[tauri::command]
pub async fn start_capture(state: State<'_, AppState>) -> Result<String, String> {
    let dir = capture_dir()?;
    let path = capture_path(&dir, chrono::Local::now().naive_local(), |p| p.exists());
    run_command(&state.engine, Command::StartCapture(path.clone())).await?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn stop_capture(state: State<'_, AppState>) -> Result<(), String> {
    run_command(&state.engine, Command::StopCapture)
        .await
        .map(|_| ())
}

#[tauri::command]
pub fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    validate_url(&url)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("Adresse konnte nicht geöffnet werden: {e}"))
}

/// Fenstertitel mit Zähler der Verbindungen, die neue Daten haben.
pub fn window_title(unread: u32) -> String {
    if unread == 0 {
        "hamterm".into()
    } else {
        format!("({unread}) hamterm")
    }
}

/// Kürzt Text für eine Benachrichtigung auf höchstens `max` Zeichen.
pub fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.to_string(),
    }
}

/// Lässt das Taskleisten-Symbol blinken, bis das Fenster aktiv wird.
#[tauri::command]
pub fn request_attention(window: tauri::Window) -> Result<(), String> {
    window
        .request_user_attention(Some(tauri::UserAttentionType::Informational))
        .map_err(|e| e.to_string())
}

/// Zähler im Fenstertitel (`0` = ohne Zähler).
#[tauri::command]
pub fn set_unread_title(window: tauri::Window, unread: u32) -> Result<(), String> {
    window
        .set_title(&window_title(unread))
        .map_err(|e| e.to_string())
}

/// Benachrichtigung des Betriebssystems (Titel und eine Textzeile).
#[tauri::command]
pub fn show_notification(app: AppHandle, title: String, body: String) -> Result<(), String> {
    use tauri_plugin_notification::NotificationExt;
    app.notification()
        .builder()
        .title(clip(&title, 64))
        .body(clip(&body, 200))
        .show()
        .map_err(|e| format!("Benachrichtigung nicht möglich: {e}"))
}

/// Fehlertext beim Öffnen der Datenbank, sonst `None`.
#[tauri::command]
pub fn store_status(state: State<'_, AppState>) -> Option<String> {
    state.store_error.clone()
}

#[tauri::command]
pub async fn list_stations(
    state: State<'_, AppState>,
    query: String,
    kind: Option<StationKind>,
) -> Result<Vec<Station>, String> {
    db_call(&state, move |s| s.list_stations(&query, kind)).await
}

/// Genauer Treffer (ohne Zuordnungsregel).
#[tauri::command]
pub async fn get_station(
    state: State<'_, AppState>,
    call: String,
) -> Result<Option<Station>, String> {
    db_call(&state, move |s| s.station(&call)).await
}

/// Anzeige "gespeichert ja/nein" je Passwortart; nie der Klartext.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct VaultStatus {
    pub login: bool,
    pub sysop: bool,
    pub mail: bool,
}

pub(crate) fn lock_vault(vault: &Mutex<Vault>) -> Result<std::sync::MutexGuard<'_, Vault>, String> {
    vault
        .lock()
        .map_err(|_| "Passwortspeicher nicht verfügbar".to_string())
}

/// Lädt den Tresor-Schlüssel vorab (nur wenn `vault.key` existiert).
pub fn preload_vault(vault: &Mutex<Vault>) -> Result<(), String> {
    lock_vault(vault)?.preload()
}

/// Meldung, wenn der Tresor gerade von einer Entsperr-Abfrage belegt ist
/// (gilt als vorübergehend, siehe `vault::is_transient_error` und die UI).
const MSG_VAULT_BUSY: &str =
    "Schlüsselbund gesperrt: Passwortspeicher gerade belegt (vorübergehend). Bitte erneut versuchen.";

/// Läuft gerade ein Hintergrund-Vorladen des Tresor-Schlüssels?
static PRELOAD_RUNNING: AtomicBool = AtomicBool::new(false);

/// Startet das Vorladen im Hintergrund (nur eines gleichzeitig), damit eine
/// Entsperr-Abfrage nie die Engine blockiert.
pub fn spawn_background_preload(vault: &Arc<Mutex<Vault>>) {
    if PRELOAD_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let vault = vault.clone();
    std::thread::spawn(move || {
        if let Err(e) = preload_vault(&vault) {
            tracing::warn!(target: TARGET_APP, "Tresor-Schlüssel nicht vorgeladen: {e}");
        }
        PRELOAD_RUNNING.store(false, Ordering::SeqCst);
    });
}

/// Weitere Versuche, wenn der Tresor gerade belegt ist (je 15 ms Pause,
/// zusammen unter 50 ms): ein kurz belegter Tresor soll den hamterm-Modus
/// nicht auf Version 2 fallen lassen (sonst sieht die Gegenstelle fälschlich
/// „Gegenstelle ohne Signatur“).
const VAULT_BUSY_RETRIES: u32 = 3;
const VAULT_BUSY_PAUSE: Duration = Duration::from_millis(15);

/// Sperrt den Mutex ohne langes Warten: sofort, sonst nach höchstens
/// [`VAULT_BUSY_RETRIES`] kurzen Pausen; danach [`MSG_VAULT_BUSY`].
fn try_lock_brief<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    try_lock_retry(m, VAULT_BUSY_RETRIES, VAULT_BUSY_PAUSE)
}

/// Wie [`try_lock_brief`], mit wählbarer Zahl und Länge der Pausen (Tests).
fn try_lock_retry<T>(
    m: &Mutex<T>,
    retries: u32,
    pause: Duration,
) -> Result<std::sync::MutexGuard<'_, T>, String> {
    let mut versuch = 0;
    loop {
        match m.try_lock() {
            Ok(g) => return Ok(g),
            Err(std::sync::TryLockError::WouldBlock) if versuch < retries => {
                versuch += 1;
                std::thread::sleep(pause);
            }
            Err(std::sync::TryLockError::WouldBlock) => return Err(MSG_VAULT_BUSY.to_string()),
            Err(std::sync::TryLockError::Poisoned(_)) => {
                return Err("Passwortspeicher nicht verfügbar".to_string())
            }
        }
    }
}

/// Passwortspeicher für die Anmelde-Automatik der Engine; derselbe Tresor
/// wie in `AppState`. Wartet nie lange: der Engine-Thread darf weder auf den
/// Tresor-Mutex (höchstens [`try_lock_brief`]) noch auf eine Entsperr-Abfrage
/// des Schlüsselbunds warten.
pub struct VaultCredentials(pub Arc<Mutex<Vault>>);

impl Credentials for VaultCredentials {
    fn secret(&self, call: &str, kind: SecretKind) -> Result<Option<Zeroizing<String>>, String> {
        let mut guard = try_lock_brief(&self.0)?;
        let result = guard.get_without_unlock(call, kind);
        drop(guard);
        if matches!(&result, Err(e) if e == hamterm_app::vault::MSG_TRANSIENT) {
            // Schlüssel noch nicht geladen: im Hintergrund nachladen, der
            // nächste Versuch findet ihn bereit.
            spawn_background_preload(&self.0);
        }
        result
    }

    fn login_secret(
        &self,
        call: &str,
        own: &str,
        kind: SecretKind,
    ) -> Result<Option<Zeroizing<String>>, String> {
        // Wie `secret`: nie lange warten (Anmelde-Automatik der Engine).
        let mut guard = try_lock_brief(&self.0)?;
        let result = guard.get_login_without_unlock(call, own, kind);
        drop(guard);
        if matches!(&result, Err(e) if e == hamterm_app::vault::MSG_TRANSIENT) {
            spawn_background_preload(&self.0);
        }
        result
    }

    fn open_sealed(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
        // Wie `secret`: nie lange warten (Gruppenschlüssel für die Verschlüsselung).
        let mut guard = try_lock_brief(&self.0)?;
        let result = guard.open_local_without_unlock(sealed);
        drop(guard);
        if matches!(&result, Err(e) if e == hamterm_app::vault::MSG_TRANSIENT) {
            spawn_background_preload(&self.0);
        }
        result
    }
}

/// Passwörter eines umbenannten Eintrags mitnehmen.
pub fn rename_secrets(vault: &Mutex<Vault>, old: &str, new: &str) -> Result<(), String> {
    lock_vault(vault)?.rename(old, new)
}

/// Passwörter eines gelöschten Eintrags entfernen.
pub fn remove_secrets(vault: &Mutex<Vault>, call: &str) -> Result<(), String> {
    lock_vault(vault)?.remove(call)
}

/// Gespeichert ja/nein. Mit `own` gelten Login und SysOp für dieses eigene
/// Rufzeichen; ohne `own` (oder leer) sind Login und SysOp immer `false`
/// (alte Einträge ohne Rufzeichen zählen nicht). Mail gilt unabhängig davon.
pub fn secret_status(
    vault: &Mutex<Vault>,
    call: &str,
    own: Option<&str>,
) -> Result<VaultStatus, String> {
    let mut v = lock_vault(vault)?;
    // Login/SysOp nur je eigenem Rufzeichen: alte Einträge ohne Rufzeichen
    // (vor der Übernahme) zählen nie.
    let (_, _, mail) = v.status(call)?;
    let (login, sysop) = match own.filter(|o| !o.trim().is_empty()) {
        Some(own) => v.login_status(call, own)?,
        None => (false, false),
    };
    Ok(VaultStatus { login, sysop, mail })
}

/// Fehlermeldung, wenn Login/SysOp ohne eigenes Rufzeichen gesetzt oder gelesen werden.
pub const MSG_OWN_CALL_MISSING: &str = "Eigenes Rufzeichen fehlt";

/// Eigenes Rufzeichen für Login/SysOp (Pflicht); andere Arten brauchen keins.
fn login_own(kind: SecretKind, own_call: Option<&str>) -> Result<Option<&str>, String> {
    match kind {
        SecretKind::Login | SecretKind::Sysop => own_call
            .filter(|o| !o.trim().is_empty())
            .map(Some)
            .ok_or_else(|| MSG_OWN_CALL_MISSING.to_string()),
        _ => Ok(None),
    }
}

/// Setzt ein Passwort; Login/SysOp je eigenem Rufzeichen.
pub fn set_secret(
    vault: &Mutex<Vault>,
    call: &str,
    kind: SecretKind,
    value: Option<&str>,
    own_call: Option<&str>,
) -> Result<(), String> {
    match login_own(kind, own_call)? {
        Some(own) => lock_vault(vault)?.set_login(call, own, kind, value),
        None => lock_vault(vault)?.set(call, kind, value),
    }
}

/// Liest ein Passwort; Login/SysOp je eigenem Rufzeichen.
pub fn reveal_secret(
    vault: &Mutex<Vault>,
    call: &str,
    kind: SecretKind,
    own_call: Option<&str>,
) -> Result<Option<String>, String> {
    let got = match login_own(kind, own_call)? {
        Some(own) => lock_vault(vault)?.get_login(call, own, kind)?,
        None => lock_vault(vault)?.get(call, kind)?,
    };
    Ok(got.map(|p| p.to_string()))
}

/// Übernahme der Anmeldedaten (Datenbank und Tresor) an das eigene
/// Rufzeichen der ersten Übernahme (beim ersten Mal `own`, das
/// Mail-Rufzeichen; gemerkt in der Datenbank, siehe
/// `Store::login_migration_owner`). Ohne Datenbank unterbleibt die Übernahme,
/// damit die Passwörter nie an ein anderes Rufzeichen gehen als die Zeilen.
/// Fehler werden protokolliert und brechen nichts ab; wiederholbar.
pub fn migrate_logins(store: Option<&Store>, vault: &Mutex<Vault>, own: &str) {
    let Some(owner) = migrate_db_logins(store, own) else {
        return;
    };
    migrate_vault_logins(vault, &owner);
}

/// Datenbank-Teil der Übernahme; liefert das Zielrufzeichen für den Tresor.
pub fn migrate_db_logins(store: Option<&Store>, own: &str) -> Option<String> {
    let s = store?;
    let owner = match s.login_migration_owner(own) {
        Ok(o) => o?,
        Err(e) => {
            tracing::warn!(target: TARGET_APP, "Anmeldedaten nicht übernommen: {e}");
            return None;
        }
    };
    match s.migrate_logins_to(&owner) {
        Ok(0) => {}
        Ok(n) => {
            tracing::info!(target: TARGET_APP, "Anmeldedaten von {n} Kontakten an {owner} übernommen")
        }
        Err(e) => tracing::warn!(target: TARGET_APP, "Anmeldedaten nicht übernommen: {e}"),
    }
    Some(owner)
}

/// Tresor-Teil der Übernahme an `owner` (aus [`migrate_db_logins`]).
fn migrate_vault_logins(vault: &Mutex<Vault>, owner: &str) {
    match lock_vault(vault).and_then(|mut v| v.migrate_logins_to(owner)) {
        Ok(0) => {}
        Ok(n) => {
            tracing::info!(target: TARGET_APP, "Anmelde-Passwörter von {n} Einträgen an {owner} übernommen")
        }
        Err(e) => tracing::warn!(target: TARGET_APP, "Anmelde-Passwörter nicht übernommen: {e}"),
    }
}

/// Tresor-Teil der Übernahme im Hintergrund (eine Entsperr-Abfrage des
/// Schlüsselbunds darf den Start nicht aufhalten). `owner` stammt aus
/// [`migrate_db_logins`].
pub fn spawn_vault_login_migration(vault: &Arc<Mutex<Vault>>, owner: String) {
    let vault = vault.clone();
    std::thread::spawn(move || migrate_vault_logins(&vault, &owner));
}

/// Tresor außerhalb des Haupt-Threads (Dateizugriff, Schlüsselschutz).
async fn vault_call<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Mutex<Vault>) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let vault = state.vault.clone();
    tauri::async_runtime::spawn_blocking(move || f(&vault))
        .await
        .map_err(|e| format!("Zugriff auf den Passwortspeicher abgebrochen: {e}"))?
}

#[tauri::command]
pub async fn save_station(
    state: State<'_, AppState>,
    station: Station,
    old_call: Option<String>,
) -> Result<Station, String> {
    let old = old_call.clone();
    let saved = db_call(&state, move |s| s.save_station(&station, old.as_deref())).await?;
    let new = saved.call.clone();
    // Der Eintrag ist gespeichert; scheitert nur der Tresor, bleibt das so.
    vault_call(&state, move |v| {
        secrets_after_save(v, old_call.as_deref(), &new)
    })
    .await
    .map_err(|e| format!("{SAVED_BUT_SECRETS}{e}"))?;
    Ok(saved)
}

/// Knoten des Pfads eines Kontakts (`path` zum Ziel `call`) als Kontakte
/// Typ Digi anlegen, falls es sie nicht gibt; liefert Knoten, die als
/// Kontakt anderen Typs eingetragen sind (bleiben unverändert).
#[tauri::command]
pub async fn ensure_path_contacts(
    state: State<'_, AppState>,
    call: String,
    path: String,
) -> Result<Vec<hamterm_app::route::contacts::NodeKindNote>, String> {
    let route = hamterm_app::route::parse_path(&path, &call)?;
    db_call(&state, move |s| {
        hamterm_app::route::contacts::ensure_node_contacts(s, &route)
    })
    .await
}

/// Anfang der Fehlermeldung, wenn der Eintrag gespeichert ist und nur der
/// Tresor scheiterte (die Oberfläche erkennt daran den gespeicherten Stand).
pub const SAVED_BUT_SECRETS: &str = "Eintrag gespeichert, aber Passwörter: ";

/// Tresor nach dem Speichern eines Eintrags: bei Umbenennung die Passwörter
/// mitnehmen (meldet Tresorfehler). Ein neuer Eintrag übernimmt, was unter
/// seinem Rufzeichen schon gespeichert ist – z. B. das Anmeldepasswort aus
/// den Mail-Einstellungen (Funkweg), das vor dem Kontakt angelegt wurde.
/// Reste eines früher gescheiterten Löschens meldet schon das Löschen.
pub fn secrets_after_save(
    vault: &Mutex<Vault>,
    old_call: Option<&str>,
    new: &str,
) -> Result<(), String> {
    match old_call {
        Some(old) => rename_secrets(vault, old, new),
        None => Ok(()),
    }
}

#[tauri::command]
pub async fn delete_station(state: State<'_, AppState>, call: String) -> Result<(), String> {
    let c = call.clone();
    db_call(&state, move |s| s.delete_station(&c)).await?;
    vault_call(&state, move |v| remove_secrets(v, &call))
        .await
        .map_err(|e| format!("Eintrag gelöscht, aber Passwörter: {e}"))
}

/// Mit `own_call` gelten Login und SysOp für dieses eigene Rufzeichen.
#[tauri::command]
pub async fn vault_status(
    state: State<'_, AppState>,
    call: String,
    own_call: Option<String>,
) -> Result<VaultStatus, String> {
    vault_call(&state, move |v| {
        secret_status(v, &call, own_call.as_deref())
    })
    .await
}

/// `None` oder ein leerer Text entfernt das Passwort. Login und SysOp gelten
/// je eigenem Rufzeichen (`own_call` Pflicht).
#[tauri::command]
pub async fn set_station_secret(
    state: State<'_, AppState>,
    call: String,
    kind: SecretKind,
    value: Option<String>,
    own_call: Option<String>,
) -> Result<(), String> {
    let value = value.map(zeroize::Zeroizing::new);
    vault_call(&state, move |v| {
        set_secret(
            v,
            &call,
            kind,
            value.as_ref().map(|p| p.as_str()),
            own_call.as_deref(),
        )
    })
    .await
}

/// Klartext für die Anzeige im Formular (nur auf ausdrücklichen Klick).
/// Login und SysOp gelten je eigenem Rufzeichen (`own_call` Pflicht).
#[tauri::command]
pub async fn reveal_station_secret(
    state: State<'_, AppState>,
    call: String,
    kind: SecretKind,
    own_call: Option<String>,
) -> Result<Option<String>, String> {
    vault_call(&state, move |v| {
        reveal_secret(v, &call, kind, own_call.as_deref())
    })
    .await
}

/// Anmeldungen an der Gegenstelle `call` je eigenem Rufzeichen.
#[tauri::command]
pub async fn station_logins(
    state: State<'_, AppState>,
    call: String,
) -> Result<Vec<StationLogin>, String> {
    db_call(&state, move |s| s.station_logins(&call)).await
}

/// Speichert eine Anmeldung; Verfahren `none` mit leerem Benutzer löscht sie.
#[tauri::command]
pub async fn save_station_login(
    state: State<'_, AppState>,
    login: StationLogin,
) -> Result<(), String> {
    db_call(&state, move |s| s.save_station_login(&login)).await
}

#[tauri::command]
pub async fn reset_vault(state: State<'_, AppState>) -> Result<(), String> {
    vault_call(&state, |v| lock_vault(v)?.reset()).await
}

// ---------------------------------------------------------------------------
// Eigener Stationsschlüssel (Phase 5c)

/// Anzeige des eigenen Stationsschlüssels; nie geheimes Material.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct StationKeyInfo {
    pub fingerprint: String,
    pub created_ms: i64,
}

impl From<keys::KeyInfo> for StationKeyInfo {
    fn from(i: keys::KeyInfo) -> Self {
        StationKeyInfo {
            fingerprint: i.fingerprint,
            created_ms: i.created_ms,
        }
    }
}

/// Rufzeichen ohne SSID (wie die Schlüssel); ungültig → `None`.
fn call_base(call: &str) -> Option<String> {
    hamterm_app::hmode::sec::normalize_call(call).ok()
}

/// Rufzeichen (ohne SSID) aus den Einstellungen; unbekannt → Fehler.
fn known_call(settings: &Settings, call: &str) -> Result<String, String> {
    settings
        .call_entry(call)
        .map(|e| e.call.trim().to_string())
        .ok_or_else(|| format!("Rufzeichen {} ist nicht eingetragen", call.trim()))
}

pub(crate) fn checked_call(state: &AppState, call: &str) -> Result<String, String> {
    let g = state.settings.lock().map_err(|e| e.to_string())?;
    known_call(&g, call)
}

/// Fingerabdruck des eigenen Schlüssels; erzeugt ihn, falls er fehlt.
pub fn station_key_info_for(vault: &Mutex<Vault>, call: &str) -> Result<StationKeyInfo, String> {
    let mut v = lock_vault(vault)?;
    keys::ensure_station_key(&mut v, call)?;
    keys::key_info(&mut v, call)?
        .map(Into::into)
        .ok_or_else(|| "Stationsschlüssel nicht lesbar".to_string())
}

/// Stellt die Stationsschlüssel für `calls` im Hintergrund bereit (Start:
/// alle Rufzeichen, Speichern: neu eingetragene). Ein einziger Thread
/// nacheinander, damit der Schlüsselbund höchstens einmal fragt. Fehler
/// werden nur protokolliert: ohne Schlüssel läuft der hamterm-Modus für
/// dieses Rufzeichen höchstens mit Version 2.
pub fn spawn_station_key_ensure(vault: &Arc<Mutex<Vault>>, calls: Vec<String>) {
    let calls: Vec<String> = calls.into_iter().filter(|c| !c.trim().is_empty()).collect();
    if calls.is_empty() {
        return;
    }
    let vault = vault.clone();
    std::thread::spawn(move || {
        for call in calls {
            let r = lock_vault(&vault).and_then(|mut v| keys::ensure_station_key(&mut v, &call));
            if let Err(e) = r {
                tracing::warn!(target: TARGET_APP, "Stationsschlüssel für {call} nicht verfügbar: {e}");
            }
        }
    });
}

/// Liest eine `.hamterm-key`-Datei (höchstens `keys::MAX_KEY_FILE` + 1 Byte).
fn read_key_file(path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    let mut data = Vec::new();
    f.take(keys::MAX_KEY_FILE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    Ok(data)
}

/// Schreibt eine Datei mit geheimem Inhalt (Schlüssel) nur für den Besitzer
/// lesbar: unter Unix Modus 0600 (auch wenn die Datei schon lockerer
/// existierte), dann schreiben und auf den Datenträger sichern.
pub(crate) fn write_private(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let err = |e: std::io::Error| format!("Datei nicht schreibbar: {e}");
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path).map_err(err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(err)?;
    }
    f.write_all(data).map_err(err)?;
    f.sync_all().map_err(err)
}

/// Exportiert den Schlüssel nach `path`, mit Passwort geschützt oder (ohne
/// `password`) als Datei ohne Passwort; Argon2 läuft ohne gehaltenen Tresor.
pub fn export_station_key_to(
    vault: &Mutex<Vault>,
    call: &str,
    path: &Path,
    password: Option<&str>,
) -> Result<(), String> {
    if let Some(pw) = password {
        keys::check_password(pw)?;
    }
    let key = keys::ensure_station_key(&mut *lock_vault(vault)?, call)?;
    let data = match password {
        Some(pw) => Zeroizing::new(keys::export(&key, call, pw)?),
        None => keys::export_plain(&key, call)?,
    };
    write_private(path, &data)
}

/// Ist die Schlüsseldatei unter `path` mit Passwort geschützt?
pub fn station_key_file_protected_at(path: &Path) -> Result<bool, String> {
    keys::is_protected(&read_key_file(path)?)
}

/// Importiert den Schlüssel aus `path` als eigenen; der bisherige bleibt
/// unter den alten. Argon2 läuft ohne gehaltenen Tresor.
pub fn import_station_key_from(
    vault: &Mutex<Vault>,
    call: &str,
    path: &Path,
    password: Option<&str>,
) -> Result<StationKeyInfo, String> {
    let data = read_key_file(path)?;
    let (_, key) = keys::import(&data, password, call)?;
    let mut v = lock_vault(vault)?;
    keys::install(&mut v, call, &key)?;
    keys::key_info(&mut v, call)?
        .map(Into::into)
        .ok_or_else(|| "Stationsschlüssel nicht lesbar".to_string())
}

#[tauri::command]
pub async fn station_key_info(
    state: State<'_, AppState>,
    call: String,
) -> Result<StationKeyInfo, String> {
    let call = checked_call(&state, &call)?;
    vault_call(&state, move |v| station_key_info_for(v, &call)).await
}

#[tauri::command]
pub async fn export_station_key(
    state: State<'_, AppState>,
    call: String,
    path: String,
    password: Option<String>,
) -> Result<(), String> {
    let password = password.filter(|p| !p.is_empty()).map(Zeroizing::new);
    let call = checked_call(&state, &call)?;
    vault_call(&state, move |v| {
        export_station_key_to(
            v,
            &call,
            Path::new(&path),
            password.as_deref().map(|p| p.as_str()),
        )
    })
    .await
}

/// Ob eine Schlüsseldatei ein Passwort braucht (vor dem Import).
#[tauri::command]
pub async fn station_key_file_protected(path: String) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || station_key_file_protected_at(Path::new(&path)))
        .await
        .map_err(|e| format!("Schlüsseldatei nicht lesbar: {e}"))?
}

#[tauri::command]
pub async fn import_station_key(
    state: State<'_, AppState>,
    call: String,
    path: String,
    password: Option<String>,
) -> Result<StationKeyInfo, String> {
    let password = password.map(Zeroizing::new);
    let call = checked_call(&state, &call)?;
    vault_call(&state, move |v| {
        import_station_key_from(
            v,
            &call,
            Path::new(&path),
            password.as_deref().map(|p| p.as_str()),
        )
    })
    .await
}

/// Neuer Schlüssel; der alte unterschreibt ihn (KEYCHANGE, 30 Tage gesendet).
#[tauri::command]
pub async fn rotate_station_key(
    state: State<'_, AppState>,
    call: String,
) -> Result<StationKeyInfo, String> {
    let call = checked_call(&state, &call)?;
    vault_call(&state, move |v| {
        let mut g = lock_vault(v)?;
        keys::rotate(&mut g, &call)?;
        keys::key_info(&mut g, &call)?
            .map(Into::into)
            .ok_or_else(|| "Stationsschlüssel nicht lesbar".to_string())
    })
    .await
}

// --- Gruppenschlüssel (Phase 5c) ---

/// Ein Gruppenschlüssel für die Oberfläche; nie der Schlüssel selbst.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct GroupKeyEntry {
    /// Kennung, hex (4 Byte).
    pub id: String,
    pub name: String,
    pub created_ms: i64,
    /// Vorgeschlagener Dateiname der Austauschdatei.
    pub file_name: String,
    /// Ob dieser Rechner den Schlüssel öffnen kann (`null` = unbekannt, z. B.
    /// Passwortspeicher gesperrt). `false` bei Zeilen aus einem fremden Backup.
    pub readable: Option<bool>,
}

impl From<GroupKeyInfo> for GroupKeyEntry {
    fn from(i: GroupKeyInfo) -> Self {
        GroupKeyEntry {
            id: hex_encode(&i.id),
            file_name: groupkey::file_name_for(&i.name),
            name: i.name,
            created_ms: i.created_ms,
            readable: i.readable,
        }
    }
}

pub(crate) fn group_id_from_hex(s: &str) -> Result<[u8; 4], String> {
    let s = s.trim();
    if s.len() != 8 || !s.is_ascii() {
        return Err("Ungültige Kennung".into());
    }
    let mut out = [0u8; 4];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)
            .map_err(|_| "Ungültige Kennung".to_string())?;
    }
    Ok(out)
}

fn group_entry(store: &Store, vault: &mut Vault, id: &[u8; 4]) -> Result<GroupKeyEntry, String> {
    store
        .group_key_list_checked(vault)?
        .into_iter()
        .find(|g| &g.id == id)
        .map(Into::into)
        .ok_or_else(|| "Gruppenschlüssel nicht gefunden".to_string())
}

fn group_key_open(store: &Store, vault: &mut Vault, id: &str) -> Result<GroupKey, String> {
    store
        .group_key_get(vault, &group_id_from_hex(id)?)?
        .ok_or_else(|| "Gruppenschlüssel nicht gefunden".to_string())
}

pub fn create_group_key_in(
    store: &Store,
    vault: &mut Vault,
    name: &str,
) -> Result<GroupKeyEntry, String> {
    let g = GroupKey::generate(name)?;
    let id = store.group_key_add(vault, &g, chrono::Utc::now().timestamp_millis())?;
    group_entry(store, vault, &id)
}

pub fn import_group_key_text_in(
    store: &Store,
    vault: &mut Vault,
    text: &str,
) -> Result<GroupKeyEntry, String> {
    let g = GroupKey::parse(text)?;
    let id = store.group_key_add(vault, &g, chrono::Utc::now().timestamp_millis())?;
    group_entry(store, vault, &id)
}

/// Liest eine `.hamterm-group`-Datei (höchstens `groupkey::MAX_FILE` + 1 Byte).
fn read_group_file(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let f = std::fs::File::open(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    let mut data = Vec::new();
    f.take(groupkey::MAX_FILE as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    if data.len() > groupkey::MAX_FILE {
        return Err(groupkey::MSG_BAD_TEXT.into());
    }
    String::from_utf8(data).map_err(|_| groupkey::MSG_BAD_TEXT.to_string())
}

pub fn export_group_key_in(
    store: &Store,
    vault: &mut Vault,
    id: &str,
    path: &Path,
) -> Result<(), String> {
    let g = group_key_open(store, vault, id)?;
    write_private(path, g.to_file().as_bytes())
}

/// Tresorzugriff (kann den Schlüsselbund ansprechen) und Datenbank im
/// Blockier-Thread.
async fn group_call<T: Send + 'static>(
    state: &AppState,
    f: impl FnOnce(&Store, &mut Vault) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let vault = state.vault.clone();
    db_call(state, move |s| {
        let mut v = lock_vault(&vault)?;
        f(s, &mut v)
    })
    .await
}

/// Namen lassen sich auch bei gesperrtem Tresor zeigen (dann `readable` =
/// `null`); mit nutzbarem Tresor wird markiert, was nicht lesbar ist.
#[tauri::command]
pub async fn group_keys(state: State<'_, AppState>) -> Result<Vec<GroupKeyEntry>, String> {
    group_call(&state, |s, v| {
        Ok(s.group_key_list_checked(v)?
            .into_iter()
            .map(Into::into)
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn create_group_key(
    state: State<'_, AppState>,
    name: String,
) -> Result<GroupKeyEntry, String> {
    group_call(&state, move |s, v| create_group_key_in(s, v, &name)).await
}

#[tauri::command]
pub async fn import_group_key_text(
    state: State<'_, AppState>,
    text: String,
) -> Result<GroupKeyEntry, String> {
    let text = Zeroizing::new(text);
    group_call(&state, move |s, v| import_group_key_text_in(s, v, &text)).await
}

#[tauri::command]
pub async fn import_group_key_file(
    state: State<'_, AppState>,
    path: String,
) -> Result<GroupKeyEntry, String> {
    group_call(&state, move |s, v| {
        let text = Zeroizing::new(read_group_file(Path::new(&path))?);
        import_group_key_text_in(s, v, &text)
    })
    .await
}

/// Austauschtext zum Kopieren.
#[tauri::command]
pub async fn group_key_text(state: State<'_, AppState>, id: String) -> Result<String, String> {
    group_call(&state, move |s, v| {
        Ok(group_key_open(s, v, &id)?.to_text().to_string())
    })
    .await
}

/// QR-Code mit dem Austauschtext als SVG (vom Programm erzeugt).
#[tauri::command]
pub async fn group_key_qr(state: State<'_, AppState>, id: String) -> Result<String, String> {
    group_call(&state, move |s, v| group_key_open(s, v, &id)?.qr_svg()).await
}

#[tauri::command]
pub async fn export_group_key(
    state: State<'_, AppState>,
    id: String,
    path: String,
) -> Result<(), String> {
    group_call(&state, move |s, v| {
        export_group_key_in(s, v, &id, Path::new(&path))
    })
    .await
}

#[tauri::command]
pub async fn delete_group_key(state: State<'_, AppState>, id: String) -> Result<(), String> {
    db_call(&state, move |s| {
        s.group_key_remove(&group_id_from_hex(&id)?)
    })
    .await
}

// --- Vertrauensspeicher (Phase 5c) ---

/// Ein gespeicherter Schlüssel einer Gegenstelle für die Oberfläche.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct PeerKeyInfo {
    /// Öffentlicher Schlüssel, hex (Kennung für die Aktionen).
    pub pubkey: String,
    pub fingerprint: String,
    pub status: TrustStatus,
    pub first_seen_ms: i64,
    pub last_seen_ms: i64,
    /// Prüfcode zusammen mit dem eigenen Schlüssel (Standard-Rufzeichen
    /// zuerst); `None`, wenn kein eigener Schlüssel verfügbar ist (Tresor gesperrt).
    pub check_code: Option<String>,
    /// Prüfcode je eigenem Rufzeichen mit Stationsschlüssel (Standard zuerst).
    pub check_codes: Vec<OwnCheckCode>,
}

/// Prüfcode mit dem Schlüssel eines eigenen Rufzeichens.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct OwnCheckCode {
    pub own_call: String,
    pub code: String,
}

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn pubkey_from_hex(s: &str) -> Result<[u8; 32], String> {
    let s = s.trim();
    if s.len() != 64 || !s.is_ascii() {
        return Err("Ungültiger Schlüssel".into());
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16)
            .map_err(|_| "Ungültiger Schlüssel".to_string())?;
    }
    Ok(out)
}

/// Schlüsselliste eines Rufzeichens samt Prüfcodes (`own` = eigene
/// Rufzeichen mit öffentlichem Schlüssel, Standard-Rufzeichen zuerst).
pub fn peer_keys_for(
    store: &Store,
    own: &[(String, [u8; 32])],
    call: &str,
) -> Result<Vec<PeerKeyInfo>, String> {
    // Ungültige Rufzeichen (z. B. mit Sonderzeichen) haben keine Schlüssel.
    if call_base(call).is_none() {
        return Ok(Vec::new());
    }
    Ok(store
        .key_lookup(call)?
        .into_iter()
        .map(|k| {
            let check_codes: Vec<OwnCheckCode> = own
                .iter()
                .map(|(c, o)| OwnCheckCode {
                    own_call: c.clone(),
                    code: check_code(o, &k.pubkey),
                })
                .collect();
            PeerKeyInfo {
                pubkey: hex_encode(&k.pubkey),
                fingerprint: fingerprint_text(&k.pubkey),
                status: k.status,
                first_seen_ms: k.first_seen_ms,
                last_seen_ms: k.last_seen_ms,
                check_code: check_codes.first().map(|c| c.code.clone()),
                check_codes,
            }
        })
        .collect())
}

/// Eigener öffentlicher Schlüssel, falls der Tresor ihn liefert (nur lesen,
/// nie erzeugen; gesperrt/fehlend → `None`, dann gibt es keinen Prüfcode).
fn own_public_key_in(vault: &Mutex<Vault>, call: &str) -> Option<[u8; 32]> {
    if call.is_empty() {
        return None;
    }
    let mut v = lock_vault(vault).ok()?;
    keys::station_key(&mut v, call)
        .ok()
        .flatten()
        .map(|k| k.public())
}

#[tauri::command]
pub async fn peer_keys(
    state: State<'_, AppState>,
    call: String,
) -> Result<Vec<PeerKeyInfo>, String> {
    let own_calls = {
        let s = state.settings.lock().map_err(|e| e.to_string())?;
        own_calls_default_first(&s)
    };
    // Tresorzugriff (kann den Schlüsselbund ansprechen) im Blockier-Thread.
    let own = vault_call(&state, move |v| {
        Ok(own_calls
            .into_iter()
            .filter_map(|c| own_public_key_in(v, &c).map(|k| (c, k)))
            .collect::<Vec<_>>())
    })
    .await?;
    // Prüfcode kostet je Schlüssel 2^17 SHA-256: ebenfalls nicht im Hauptthread.
    db_call(&state, move |s| peer_keys_for(s, &own, &call)).await
}

/// Eigene Grundrufzeichen, das Standard-Rufzeichen zuerst.
fn own_calls_default_first(settings: &Settings) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let first = settings.default_call().map(|c| c.trim().to_uppercase());
    for c in first
        .into_iter()
        .chain(settings.calls.iter().map(|c| c.call.trim().to_uppercase()))
    {
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Entscheidung des Nutzers zu einem Schlüssel.
#[derive(serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PeerKeyAction {
    /// Als bestätigt markieren (nach Prüfcode-Vergleich).
    Confirm,
    /// „Zusätzlich annehmen“ (strittig → unbestätigt).
    AddAlso,
    /// „Ersetzen“: alle anderen Schlüssel des Rufzeichens werden ersetzt.
    Replace,
}

pub fn set_peer_key_status_in(
    store: &Store,
    call: &str,
    pubkey: &str,
    action: PeerKeyAction,
) -> Result<(), String> {
    let pk = pubkey_from_hex(pubkey)?;
    match action {
        PeerKeyAction::Confirm => store.key_set_status(call, &pk, TrustStatus::Confirmed),
        PeerKeyAction::AddAlso => store.key_add_also(call, &pk),
        PeerKeyAction::Replace => store.key_replace(call, &pk),
    }
}

#[tauri::command]
pub async fn set_peer_key_status(
    state: State<'_, AppState>,
    call: String,
    pubkey: String,
    action: PeerKeyAction,
) -> Result<(), String> {
    let c = call.clone();
    db_call(&state, move |s| {
        set_peer_key_status_in(s, &call, &pubkey, action)
    })
    .await?;
    peer_trust_changed(&state, &c).await
}

/// Meldet der Engine eine geänderte Bewertung (erst nach erfolgreichem
/// Schreiben): laufende Sitzungen lesen ihren Status neu und melden ihn.
async fn peer_trust_changed(state: &AppState, call: &str) -> Result<(), String> {
    let base = call.split('-').next().unwrap_or(call).trim().to_string();
    run_command(&state.engine, Command::PeerTrustChanged { call: base })
        .await
        .map(|_| ())
}

#[tauri::command]
pub async fn remove_peer_key(
    state: State<'_, AppState>,
    call: String,
    pubkey: String,
) -> Result<(), String> {
    let c = call.clone();
    db_call(&state, move |s| {
        s.key_remove(&call, &pubkey_from_hex(&pubkey)?)
    })
    .await?;
    peer_trust_changed(&state, &c).await
}

#[tauri::command]
pub async fn station_info(state: State<'_, AppState>, call: String) -> Result<StationInfo, String> {
    let own = {
        let s = state.settings.lock().map_err(|e| e.to_string())?;
        s.default_profile()
            .map(|(e, _)| e.locator.clone())
            .unwrap_or_default()
    };
    db_call(&state, move |s| compute_station_info(s, &own, &call)).await
}

#[tauri::command]
pub async fn query_log(
    state: State<'_, AppState>,
    filter: LogFilter,
) -> Result<Vec<LogEntry>, String> {
    // Eben geöffnete oder beendete Verbindungen stehen ggf. noch in der
    // Warteschlange des Journals: kurz abwarten, damit sie gleich erscheinen.
    let journal = state
        .journal
        .lock()
        .ok()
        .and_then(|j| j.as_ref().map(|j| j.sender()));
    db_call(&state, move |s| {
        if let Some(tx) = journal {
            let _ = hamterm_app::journal::flush_via(&tx, LOG_QUERY_WAIT);
        }
        s.query_log(&filter)
    })
    .await
}

/// Höchstwartezeit auf das Journal vor einer Logbuch-Abfrage.
const LOG_QUERY_WAIT: Duration = Duration::from_millis(500);

// --- Backup ---

/// Fehlertext von `inspect_backup`, wenn die Sicherung ein Passwort braucht
/// (die Oberfläche fragt es dann ab).
pub const PASSWORD_REQUIRED: &str = "PASSWORD_REQUIRED";

/// Einspielen bei laufenden Sitzungen.
pub const MSG_DISCONNECT_FIRST: &str = "Bitte zuerst alle Verbindungen trennen";

/// Höchstwartezeit auf das Verbindungsprotokoll (Leeren, Zurücksetzen).
const JOURNAL_WAIT: Duration = Duration::from_secs(5);

/// Unterordner des Datenordners, die `open_data_folder` öffnen darf.
const DATA_SUBFOLDERS: &[&str] = &["logs", "backups"];

/// Ordner der Sicherungen vor dem Einspielen.
pub fn safety_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("backups")
}

/// Pfad eines erlaubten Unterordners des Datenordners: nur genau `logs`
/// und `backups` (keine Pfade aus der Oberfläche).
pub fn data_subfolder(data_dir: &Path, sub: &str) -> Result<PathBuf, String> {
    if DATA_SUBFOLDERS.contains(&sub) {
        Ok(data_dir.join(sub))
    } else {
        Err(format!("Unbekannter Ordner: {sub}"))
    }
}

/// Fehlertext für die Oberfläche: `PASSWORD_REQUIRED` oder die Meldung.
pub fn inspect_error_text(e: InspectError) -> String {
    match e {
        InspectError::NeedsPassword => PASSWORD_REQUIRED.into(),
        other => other.to_string(),
    }
}

/// Engine-Sperre fürs Einspielen; in Tests eine Attrappe.
pub trait RestoreLock {
    /// Setzt oder löst die Sperre; liefert die Zahl laufender Sitzungen.
    fn set_restoring(&self, on: bool) -> Result<u32, String>;
}

impl RestoreLock for EngineHandle {
    fn set_restoring(&self, on: bool) -> Result<u32, String> {
        match self.command(Command::SetRestoring(on))? {
            CommandReply::Sessions(n) => Ok(n),
            other => Err(format!("Unerwartete Antwort: {other:?}")),
        }
    }
}

/// Setzt die Sperre, bricht bei laufenden Sitzungen ab und führt sonst
/// `run` aus. Die Sperre wird immer wieder gelöst (auch bei Fehler, Panik
/// oder wenn schon das Setzen scheiterte).
pub fn with_restore_lock<T>(
    lock: &dyn RestoreLock,
    run: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    struct Release<'a>(&'a dyn RestoreLock);
    impl Drop for Release<'_> {
        fn drop(&mut self) {
            // Einmal wiederholen: bleibt die Sperre stehen, sind neue
            // Verbindungen bis zum Neustart gesperrt.
            if let Err(e) = self
                .0
                .set_restoring(false)
                .or_else(|_| self.0.set_restoring(false))
            {
                eprintln!("Sperre fürs Einspielen nicht gelöst: {e}");
                // Die Release-Version hat keine Konsole: auch ins Protokoll.
                tracing::error!(
                    target: TARGET_APP,
                    "Sperre fürs Einspielen nicht gelöst: {e}"
                );
            }
        }
    }
    let _release = Release(lock);
    if lock.set_restoring(true)? > 0 {
        return Err(MSG_DISCONNECT_FIRST.into());
    }
    run()
}

/// Meldung, wenn schon ein Einspielen läuft (z. B. Doppelklick).
pub const MSG_RESTORE_RUNNING: &str = "Einspielen läuft bereits";

/// Führt `run` nur aus, wenn kein anderes Einspielen läuft; `running` ist
/// während `run` gesetzt und wird danach immer gelöst (auch bei Panik).
/// Ohne das würde ein zweites, überlappendes Einspielen die Engine-Sperre
/// lösen, während das erste noch Tabellen ersetzt.
pub fn with_exclusive_restore<T>(
    running: &AtomicBool,
    run: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    struct Done<'a>(&'a AtomicBool);
    impl Drop for Done<'_> {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    if running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(MSG_RESTORE_RUNNING.into());
    }
    let _done = Done(running);
    run()
}

/// Backup erstellen ist während des Einspielens nicht erlaubt.
pub fn create_allowed(restore_running: &AtomicBool) -> Result<(), String> {
    if restore_running.load(Ordering::SeqCst) {
        Err("Einspielen läuft".into())
    } else {
        Ok(())
    }
}

/// Meldung für ein Backup-Ziel in einem privaten Ordner.
pub const MSG_OTHER_DEST: &str = "Bitte einen anderen Speicherort wählen";

/// Lehnt Backup-Ziele im Einstellungs- oder Datenordner ab (dort räumt
/// hamterm selbst auf bzw. liegen Tresor und Datenbank). Verglichen werden
/// die aufgelösten Ordner; gibt es einen davon (noch) nicht, gilt er nicht.
pub fn check_backup_dest(dest: &Path, private: &[&Path]) -> Result<(), String> {
    let parent = match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    // Ordner nicht auflösbar: das Schreiben scheitert dann mit eigener Meldung.
    let Ok(parent) = parent.canonicalize() else {
        return Ok(());
    };
    let inside = private
        .iter()
        .filter_map(|d| d.canonicalize().ok())
        .any(|d| parent.starts_with(&d));
    if inside {
        Err(MSG_OTHER_DEST.into())
    } else {
        Ok(())
    }
}

/// Führt `f` mit dem Verbindungsprotokoll aus; ohne Journal (keine
/// Datenbank) gibt es nichts abzuwarten.
fn with_journal(
    state: &AppState,
    f: impl FnOnce(&JournalHandle) -> Result<(), String>,
) -> Result<(), String> {
    let j = state
        .journal
        .lock()
        .map_err(|_| "Verbindungsprotokoll nicht verfügbar".to_string())?;
    match j.as_ref() {
        Some(j) => f(j),
        None => Ok(()),
    }
}

/// Backup-Ziel aus dem Programmzustand.
///
/// Sperrfolge: Die Befehls-Verbindung wird für den ganzen Ablauf gehalten
/// (die Engine nutzt eine eigene Verbindung). Den Tresor sperrt erst der
/// erste Zugriff; die Anmelde-Automatik der Engine sperrt ihn ebenfalls
/// (`VaultCredentials`). Deshalb hält dieses Ziel den Tresor nur kurz:
/// `backup` gibt ihn über `release_vault` gleich nach dem Auslesen,
/// Versiegeln bzw. Ersetzen der Passwörter frei, also vor Journal,
/// Momentaufnahme, ZIP und Argon2. Auf eine Engine-Antwort wird nie
/// gewartet, solange der Tresor gehalten wird: `apply_settings` gibt ihn
/// vorher frei, und die Sperre fürs Einspielen wird gesetzt, bevor das Ziel
/// entsteht, und erst gelöst, nachdem es freigegeben ist.
pub(crate) struct AppTarget<'a> {
    state: &'a AppState,
    store: MutexGuard<'a, Option<Store>>,
    vault: Option<MutexGuard<'a, Vault>>,
}

impl<'a> AppTarget<'a> {
    pub(crate) fn new(state: &'a AppState) -> Result<AppTarget<'a>, String> {
        let store = state
            .store
            .lock()
            .map_err(|_| db_unavailable(Some("gesperrt")))?;
        Ok(AppTarget {
            state,
            store,
            vault: None,
        })
    }
}

impl Target for AppTarget<'_> {
    fn settings_dir(&self) -> &Path {
        &self.state.config_dir
    }

    fn store(&self) -> Result<&Store, String> {
        self.store
            .as_ref()
            .ok_or_else(|| db_unavailable(self.state.store_error.as_deref()))
    }

    fn vault(&mut self) -> Option<&mut Vault> {
        if self.vault.is_none() {
            self.vault = self.state.vault.lock().ok();
        }
        self.vault.as_deref_mut()
    }

    fn release_vault(&mut self) {
        self.vault = None;
    }

    fn flush_journal(&self) -> Result<(), String> {
        with_journal(self.state, |j| j.flush(JOURNAL_WAIT))
    }

    fn reset_journal(&self) -> Result<(), String> {
        with_journal(self.state, |j| j.reset(JOURNAL_WAIT))
    }

    fn apply_settings(&mut self, s: Settings) -> Result<(), String> {
        // TRAGEND für die Sperrfolge: Tresor freigeben, bevor auf die Engine
        // gewartet wird (deren Anmelde-Automatik sperrt ihn auch). Nicht
        // entfernen, siehe Kommentar an `AppTarget`.
        self.release_vault();
        apply_settings_blocking(self.state, s).map(|_| ())
    }

    fn app_version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn now(&self) -> chrono::DateTime<chrono::FixedOffset> {
        chrono::Local::now().fixed_offset()
    }
}

/// Backup-Arbeit außerhalb des Haupt-Threads, mit Zugriff auf `AppState`.
pub(crate) async fn backup_call<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppState) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<AppState>()))
        .await
        .map_err(|e| format!("Backup abgebrochen: {e}"))?
}

/// Ergebnis des Einspielens für die Oberfläche.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct RestoreResult {
    /// Pfad der Sicherung vorher.
    pub safety: String,
    /// Hinweise, z. B. verworfene unlesbare Ports.
    pub notes: Vec<String>,
}

/// Einspielen: Sperre, Journal leeren, `backup::restore`. Liefert den Pfad
/// der Sicherung vorher und Hinweise.
fn restore_blocking(
    state: &AppState,
    path: &Path,
    password: Option<&str>,
    parts: &[Part],
) -> Result<RestoreResult, String> {
    let mut res = restore_guarded(state, path, password, parts)?;
    // Nach dem Lösen der Sperre: die Engine liest Stationen und offene
    // Nachrichten aus der ersetzten Ablage neu.
    reload_aprs_after_restore(parts, &mut res.notes, || {
        state.engine.command(Command::AprsReload)
    });
    Ok(res)
}

/// Kam der APRS-Teil mit, lädt `reload` die APRS-Daten der Engine neu
/// (auch bei gleichem Rufzeichen); ein Fehler wird zum Hinweis.
fn reload_aprs_after_restore(
    parts: &[Part],
    notes: &mut Vec<String>,
    reload: impl FnOnce() -> Result<CommandReply, String>,
) {
    if !parts.contains(&Part::Aprs) {
        return;
    }
    if let Err(e) = reload() {
        notes.push(format!("APRS konnte nicht neu geladen werden: {e}"));
    }
}

fn restore_guarded(
    state: &AppState,
    path: &Path,
    password: Option<&str>,
    parts: &[Part],
) -> Result<RestoreResult, String> {
    with_restore_guards(state, |state| {
        let mut t = AppTarget::new(state)?;
        let report = backup::restore(&mut t, path, password, parts, &safety_dir(&state.data_dir))?;
        drop(t);
        // Eine ältere Sicherung bringt Anmeldedaten im alten Format mit:
        // dem Standard-Rufzeichen zuordnen (wie beim Start; damals gab es
        // nur ein Rufzeichen).
        let own = state
            .settings
            .lock()
            .map(|s| s.default_call().unwrap_or("").to_string())
            .unwrap_or_default();
        let store = state.store.lock().ok();
        migrate_logins(store.as_ref().and_then(|g| g.as_ref()), &state.vault, &own);
        Ok(RestoreResult {
            safety: report.safety.to_string_lossy().into_owned(),
            notes: report.notes,
        })
    })
}

/// Gemeinsame Sperrfolge für Einspielen und Rufzeichen-Import: nur ein
/// Einspielen gleichzeitig, kein Mail-Abgleich, Sitzungssperre der Engine,
/// Verbindungsprotokoll leeren, Marke für unterbrochenes Einspielen. Erst
/// dann läuft `work`. Die Reihenfolge darf nicht auseinanderlaufen.
pub(crate) fn with_restore_guards<T>(
    state: &AppState,
    work: impl FnOnce(&AppState) -> Result<T, String>,
) -> Result<T, String> {
    run_guarded(
        &state.restore_running,
        &state.mail,
        state.engine.as_ref(),
        &state.data_dir,
        || with_journal(state, |j| j.flush(JOURNAL_WAIT)),
        || work(state),
    )
}

/// Kern von [`with_restore_guards`] ohne `AppState` (testbar).
pub(crate) fn run_guarded<T>(
    running: &AtomicBool,
    mail: &MailShared,
    lock: &dyn RestoreLock,
    data_dir: &Path,
    flush_journal: impl FnOnce() -> Result<(), String>,
    work: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    // Vor allem anderen: nur ein Einspielen gleichzeitig.
    with_exclusive_restore(running, || {
        // Kein Einspielen während eines Mail-Abgleichs (Gegenstück zu
        // `mail::begin_sync`, das bei gesetzter Einspiel-Marke nicht startet).
        crate::mail::mail_idle(mail)?;
        with_restore_lock(lock, || {
            // Nach dem Setzen der Sperre: alle Sitzungsenden, die die Engine
            // bis dahin gemeldet hat, sind damit geschrieben.
            flush_journal()?;
            // Bricht das Programm ab, meldet der nächste Start das Einspielen
            // als unterbrochen; die Marke wird nach dem Ziel freigegeben.
            let _marker = backup::RestoreMarker::begin(data_dir);
            work()
        })
    })
}

#[tauri::command]
pub async fn create_backup(
    app: AppHandle,
    parts: Vec<Part>,
    password: Option<String>,
    path: String,
) -> Result<backup::CreateReport, String> {
    let password = password.map(Zeroizing::new);
    backup_call(app, move |state| {
        create_allowed(&state.restore_running)?;
        check_backup_dest(
            Path::new(&path),
            &[state.config_dir.as_path(), state.data_dir.as_path()],
        )?;
        let mut t = AppTarget::new(state)?;
        backup::create(
            &mut t,
            &parts,
            password.as_ref().map(|p| p.as_str()),
            Path::new(&path),
        )
    })
    .await
}

/// Betriebssystem mit Version, ohne Unterprozess über den Suchpfad.
fn os_description() -> String {
    let name = std::env::consts::OS;
    #[cfg(unix)]
    {
        if let Ok(t) = std::fs::read_to_string("/etc/os-release") {
            let pretty = t
                .lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string());
            if let Some(p) = pretty.filter(|p| !p.is_empty()) {
                return format!("{name} ({p})");
            }
        }
    }
    #[cfg(windows)]
    {
        // Absoluter Pfad, damit kein Programm aus dem Suchpfad läuft.
        if let Some(root) = std::env::var_os("SystemRoot") {
            let cmd = Path::new(&root).join("System32").join("cmd.exe");
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: kein Konsolenfenster aufblitzen lassen.
            let out = std::process::Command::new(cmd)
                .args(["/C", "ver"])
                .creation_flags(0x0800_0000)
                .output();
            if let Ok(o) = out {
                let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if !v.is_empty() {
                    return format!("{name} ({v})");
                }
            }
        }
    }
    format!("{name} (Version unbekannt)")
}

/// Erstellt das Diagnosepaket (ZIP) am gewünschten Ort.
#[tauri::command]
pub async fn create_diagnostics(
    app: AppHandle,
    path: String,
    include_captures: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        check_backup_dest(
            Path::new(&path),
            &[state.config_dir.as_path(), state.data_dir.as_path()],
        )?;
        let capture_dir = capture_dir().ok();
        let user_name = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .ok()
            .filter(|u| !u.is_empty());
        let home_name = directories::BaseDirs::new()
            .and_then(|b| {
                b.home_dir()
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            })
            .filter(|h| Some(h) != user_name.as_ref());
        let logs_dir = state.data_dir.join("logs");
        let input = hamterm_app::diagnostics::PackageInput {
            app_version: env!("CARGO_PKG_VERSION"),
            os: os_description(),
            arch: std::env::consts::ARCH,
            webview: tauri::webview_version().ok(),
            config_dir: &state.config_dir,
            logs_dir: &logs_dir,
            capture_dir: capture_dir.as_deref(),
            include_captures,
            user_name,
            home_name,
            now: chrono::Local::now(),
        };
        hamterm_app::diagnostics::build_package(&input, Path::new(&path))
    })
    .await
    .map_err(|e| format!("Diagnosepaket abgebrochen: {e}"))?
}

/// Prüft eine Sicherung; braucht sie ein Passwort, ist der Fehler
/// `PASSWORD_REQUIRED`.
#[tauri::command]
pub async fn inspect_backup(path: String, password: Option<String>) -> Result<BackupInfo, String> {
    let password = password.map(Zeroizing::new);
    tauri::async_runtime::spawn_blocking(move || {
        backup::inspect(Path::new(&path), password.as_ref().map(|p| p.as_str()))
            .map_err(inspect_error_text)
    })
    .await
    .map_err(|e| format!("Prüfen abgebrochen: {e}"))?
}

/// Spielt die gewählten Teile ein; liefert den Pfad der Sicherung vorher
/// und Hinweise.
#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    path: String,
    password: Option<String>,
    parts: Vec<Part>,
) -> Result<RestoreResult, String> {
    let password = password.map(Zeroizing::new);
    backup_call(app, move |state| {
        restore_blocking(
            state,
            Path::new(&path),
            password.as_ref().map(|p| p.as_str()),
            &parts,
        )
    })
    .await
}

#[tauri::command]
pub async fn list_safety_backups(app: AppHandle) -> Vec<SafetyEntry> {
    let dir = safety_dir(&app.state::<AppState>().data_dir);
    tauri::async_runtime::spawn_blocking(move || backup::list_safety(&dir))
        .await
        .unwrap_or_default()
}

/// Öffnet `logs` oder `backups` im Datenordner (legt ihn bei Bedarf an).
#[tauri::command]
pub fn open_data_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    sub: String,
) -> Result<(), String> {
    let dir = data_subfolder(&state.data_dir, &sub)?;
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", dir.display()))?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("Ordner konnte nicht geöffnet werden: {e}"))
}

/// Ob der Passwortspeicher auf diesem System nutzbar ist (Teil Passwörter).
/// Außerhalb des Haupt-Threads: ein laufendes Backup kann den Tresor halten.
#[tauri::command]
pub async fn vault_available(app: AppHandle) -> bool {
    let vault = app.state::<AppState>().vault.clone();
    tauri::async_runtime::spawn_blocking(move || {
        vault.lock().map(|v| v.available()).unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// Hinweis: ein Einspielen wurde unterbrochen.
pub const NOTE_RESTORE_INTERRUPTED: &str = "notice_restore_interrupted";
/// Hinweis: seit dem letzten Start wurde ein Absturzbericht geschrieben.
pub const NOTE_CRASH_REPORT: &str = "notice_crash_report";

/// Hinweise für den Start, wichtigster zuerst.
pub fn startup_note_keys(restore_interrupted: bool, crash_reports: bool) -> Vec<String> {
    let mut v = Vec::new();
    if restore_interrupted {
        v.push(NOTE_RESTORE_INTERRUPTED.to_string());
    }
    if crash_reports {
        v.push(NOTE_CRASH_REPORT.to_string());
    }
    v
}

/// Hinweise seit dem letzten Start (Schlüssel der Oberflächentexte, siehe
/// [`startup_note_keys`]); die Oberfläche zeigt einmal den wichtigsten.
#[tauri::command]
pub fn startup_notes(state: State<'_, AppState>) -> Vec<String> {
    state.startup_notes.clone()
}

/// Stand der Updateprüfung, ohne Abfrage.
#[tauri::command]
pub fn update_status(state: State<'_, AppState>) -> UpdateStatus {
    state.updates.status()
}

/// Sieht auf GitHub nach einer neuen Version. `manual`: auf Wunsch, mit
/// Fehlermeldung; sonst nur, wenn eingeschaltet und fällig, Fehler bleiben still.
#[tauri::command]
pub async fn update_check(
    state: State<'_, AppState>,
    manual: bool,
) -> Result<UpdateStatus, String> {
    let updates = state.updates.clone();
    let enabled = state
        .settings
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .update
        .check;
    tauri::async_runtime::spawn_blocking(move || {
        if manual {
            updates.check_now()
        } else {
            Ok(updates.check_auto(enabled))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Hinweis zur Updateprüfung beim ersten Start beantwortet.
#[tauri::command]
pub fn update_ack(state: State<'_, AppState>) -> UpdateStatus {
    state.updates.acknowledge()
}

/// Version überspringen; ohne Version wieder anzeigen.
#[tauri::command]
pub fn update_skip(state: State<'_, AppState>, version: Option<String>) -> UpdateStatus {
    state.updates.skip(version)
}

/// Startet die Weiterleitung der Engine-Ereignisse an das Fenster. Wird von
/// `onEngineEvent` aufgerufen, nachdem der Listener steht; so gehen die
/// frühen Ereignisse (erstes `subscribe` spielt alles seit dem Start ab)
/// nicht verloren. Mehrfaches Aufrufen ist wirkungslos.
#[tauri::command]
pub fn start_events(app: AppHandle, state: State<'_, AppState>) {
    if state.forwarding.swap(true, Ordering::SeqCst) {
        return;
    }
    let mut rx = state.engine.subscribe();
    let mirror = state.mirror.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            let ev = match rx.recv().await {
                Ok(ev) => ev,
                Err(RecvError::Lagged(n)) => lagged_event(n),
                Err(RecvError::Closed) => break,
            };
            if let Ok(mut m) = mirror.lock() {
                m.apply(&ev);
            }
            // Roher Empfangsabgriff ist nur für die Engine-Nutzer im Kern da.
            if matches!(ev, Event::SessionRaw { .. }) {
                continue;
            }
            let _ = app.emit(EVENT_NAME, &ev);
        }
    });
}

// ---- APRS ----

/// Passcode-Prüfung: `None` ohne APRS-Rufzeichen oder ohne gespeicherten
/// Passcode, sonst ob er zum Grundrufzeichen passt.
pub fn passcode_check_in(
    vault: &Mutex<Vault>,
    settings: &Settings,
) -> Result<Option<bool>, String> {
    let Some(base) = own_aprs_call(settings).and_then(|c| call_base(&c)) else {
        return Ok(None);
    };
    let code = lock_vault(vault)?.get(&base, SecretKind::Aprs)?;
    Ok(code.map(|c| hamterm_aprs::passcode::matches(&base, c.as_str())))
}

/// Grundrufzeichen des eigenen APRS-Rufzeichens (`None` ohne Einrichtung).
fn aprs_base(state: &AppState) -> Result<Option<String>, String> {
    let s = state.settings.lock().map_err(|e| e.to_string())?;
    Ok(own_aprs_call(&s).and_then(|c| call_base(&c)))
}

/// Gesprächsänderungen nur für eigene Rufzeichen: `own_call` ist das
/// APRS-Grundrufzeichen oder eine SSID davon (wie `aprs_msgs_of_base`).
pub fn check_own_aprs_call(settings: &Settings, own_call: &str) -> Result<(), String> {
    let base = own_aprs_call(settings)
        .and_then(|c| call_base(&c))
        .ok_or_else(|| "Kein APRS-Rufzeichen eingerichtet".to_string())?;
    let own = own_call == base
        || own_call
            .strip_prefix(base.as_str())
            .is_some_and(|r| r.starts_with('-'));
    if own {
        Ok(())
    } else {
        Err(format!(
            "Rufzeichen „{own_call}“ gehört nicht zum eigenen APRS-Rufzeichen"
        ))
    }
}

/// Prüft `own_call` gegen die aktuellen Einstellungen.
fn ensure_own_aprs_call(state: &AppState, own_call: &str) -> Result<(), String> {
    let s = state.settings.lock().map_err(|e| e.to_string())?;
    check_own_aprs_call(&s, own_call)
}

/// Alle bekannten APRS-Stationen.
#[tauri::command]
pub async fn aprs_stations(
    state: State<'_, AppState>,
) -> Result<Vec<hamterm_aprs::stations::Station>, String> {
    match run_command(&state.engine, Command::AprsStations).await? {
        CommandReply::AprsStations(v) => Ok(v),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Rohframe eines Spurpunkts.
#[derive(serde::Serialize)]
pub struct AprsTrackFrame {
    pub ms: i64,
    pub raw: String,
}

/// Rohframes der Spur einer Station, Reihenfolge wie `track`.
#[tauri::command]
pub async fn aprs_track_frames(
    state: State<'_, AppState>,
    key: String,
) -> Result<Vec<AprsTrackFrame>, String> {
    match run_command(&state.engine, Command::AprsTrackFrames { key }).await? {
        CommandReply::AprsTrackFrames(v) => Ok(v
            .into_iter()
            .map(|(ms, raw)| AprsTrackFrame { ms, raw })
            .collect()),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Nachrichten des eigenen APRS-Rufzeichens mit allen SSIDs (aus der Datenbank).
#[tauri::command]
pub async fn aprs_messages(state: State<'_, AppState>) -> Result<Vec<AprsMsgRow>, String> {
    let Some(base) = aprs_base(&state)? else {
        return Ok(Vec::new());
    };
    db_call(&state, move |s| s.aprs_msgs_of_base(&base)).await
}

/// Nachricht einreihen; liefert die angelegte Zeile.
#[tauri::command]
pub async fn aprs_send(
    state: State<'_, AppState>,
    to: String,
    text: String,
) -> Result<AprsMsgRow, String> {
    match run_command(&state.engine, Command::AprsSend { to, text }).await? {
        CommandReply::AprsMsg(row) => Ok(row),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// „Jetzt erneut“, „Anhalten“, „Fortsetzen“, „Verwerfen“ an einer eigenen Nachricht.
#[tauri::command]
pub async fn aprs_msg_action(
    state: State<'_, AppState>,
    id: i64,
    action: AprsMsgAction,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsMsgAction { id, action })
        .await
        .map(|_| ())
}

/// Eingehende Nachrichten eines Gesprächs als gelesen markieren.
#[tauri::command]
pub async fn aprs_mark_read(
    state: State<'_, AppState>,
    own_call: String,
    peer: String,
) -> Result<(), String> {
    ensure_own_aprs_call(&state, &own_call)?;
    db_call(&state, move |s| s.aprs_mark_read(&own_call, &peer)).await
}

/// Alle Bulletins bis einschließlich `up_to_id` als gelesen markieren.
#[tauri::command]
pub async fn aprs_bulletins_read(state: State<'_, AppState>, up_to_id: i64) -> Result<(), String> {
    let Some(base) = aprs_base(&state)? else {
        return Ok(());
    };
    db_call(&state, move |s| s.aprs_bulletins_mark_read(&base, up_to_id)).await
}

/// Ganzes Gespräch löschen: über die Engine, damit offene Nachrichten die
/// Warteschlange verlassen, bevor die Zeilen in der Ablage verschwinden.
#[tauri::command]
pub async fn aprs_delete_peer(
    state: State<'_, AppState>,
    own_call: String,
    peer: String,
) -> Result<(), String> {
    ensure_own_aprs_call(&state, &own_call)?;
    run_command(&state.engine, Command::AprsDeletePeer { own_call, peer })
        .await
        .map(|_| ())
}

/// Vorschau: was von einem eigenen Bulletin hinausgeht bzw. was fehlt.
#[tauri::command]
pub fn aprs_bulletin_preview(
    content: hamterm_aprs::bulletin::BulletinText,
) -> Result<Vec<hamterm_aprs::bulletin::BulletinLine>, hamterm_aprs::bulletin::BulletinProblem> {
    hamterm_aprs::bulletin::compose(&content)
}

/// Eigene Bulletins (danach laufend über `Event::AprsBulletins`).
#[tauri::command]
pub async fn aprs_bulletins(state: State<'_, AppState>) -> Result<Vec<OwnBulletin>, String> {
    match run_command(&state.engine, Command::AprsBulletins).await? {
        CommandReply::AprsBulletins(v) => Ok(v),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Bulletin senden; `replace`: neuer Text für dieses laufende.
#[tauri::command]
pub async fn aprs_bulletin_send(
    state: State<'_, AppState>,
    spec: BulletinSpec,
    replace: Option<i64>,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsBulletinSend { spec, replace })
        .await
        .map(|_| ())
}

#[tauri::command]
pub async fn aprs_bulletin_action(
    state: State<'_, AppState>,
    id: i64,
    action: BulletinAction,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsBulletinAction { id, action })
        .await
        .map(|_| ())
}

/// Vorschau: Infofeld eines eigenen Objekts bzw. was fehlt.
#[tauri::command]
pub fn aprs_object_preview(
    content: hamterm_aprs::object::ObjectText,
) -> Result<ObjectPreview, hamterm_aprs::object::ObjectProblem> {
    hamterm_app::engine::object_preview(&content)
}

/// Eigene Objekte (danach laufend über `Event::AprsObjects`).
#[tauri::command]
pub async fn aprs_objects(state: State<'_, AppState>) -> Result<Vec<OwnObject>, String> {
    match run_command(&state.engine, Command::AprsObjects).await? {
        CommandReply::AprsObjects(v) => Ok(v),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Objekt setzen; `replace`: neuer Inhalt für dieses.
#[tauri::command]
pub async fn aprs_object_send(
    state: State<'_, AppState>,
    spec: ObjectSpec,
    replace: Option<i64>,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsObjectSend { spec, replace })
        .await
        .map(|_| ())
}

#[tauri::command]
pub async fn aprs_object_action(
    state: State<'_, AppState>,
    id: i64,
    action: BulletinAction,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsObjectAction { id, action })
        .await
        .map(|_| ())
}

/// Umschalter der Gespräche des eigenen APRS-Rufzeichens (Gegenstation,
/// Weg); Gespräche ohne Eintrag stehen auf Automatik.
#[tauri::command]
pub async fn aprs_routes(state: State<'_, AppState>) -> Result<Vec<(String, AprsRoute)>, String> {
    match run_command(&state.engine, Command::AprsRoutes).await? {
        CommandReply::AprsRoutes(v) => Ok(v),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Umschalter eines Gesprächs setzen (Automatik/Funk/NET).
#[tauri::command]
pub async fn aprs_set_route(
    state: State<'_, AppState>,
    peer: String,
    route: AprsRoute,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsSetRoute { peer, route })
        .await
        .map(|_| ())
}

#[tauri::command]
pub async fn aprs_beacon_now(state: State<'_, AppState>) -> Result<(), String> {
    run_command(&state.engine, Command::AprsBeaconNow)
        .await
        .map(|_| ())
}

/// Bake anhalten (`true`) oder fortsetzen; gilt bis Programmende.
#[tauri::command]
pub async fn aprs_beacon_pause(state: State<'_, AppState>, paused: bool) -> Result<(), String> {
    run_command(&state.engine, Command::AprsBeaconPause(paused))
        .await
        .map(|_| ())
}

/// Zustand der NET-Verbindung (danach laufend über `Event::AprsNet`).
#[tauri::command]
pub async fn aprs_net_status(
    state: State<'_, AppState>,
) -> Result<hamterm_app::engine::AprsNetStatus, String> {
    match run_command(&state.engine, Command::AprsNetStatus).await? {
        CommandReply::AprsNet(s) => Ok(s),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// Zustand der Bake (danach laufend über `Event::AprsBeacon`); die erste
/// Meldung beim Start kann vor dem Abonnieren der Ereignisse liegen.
#[tauri::command]
pub async fn aprs_beacon_status(
    state: State<'_, AppState>,
) -> Result<hamterm_app::engine::AprsBeaconStatus, String> {
    match run_command(&state.engine, Command::AprsBeaconStatus).await? {
        CommandReply::AprsBeacon(s) => Ok(s),
        other => Err(format!("Unerwartete Antwort: {other:?}")),
    }
}

/// NET neu anmelden (Passcode neu lesen), etwa nach geändertem Passcode.
#[tauri::command]
pub async fn aprs_net_relogin(state: State<'_, AppState>) -> Result<(), String> {
    run_command(&state.engine, Command::AprsNetRelogin)
        .await
        .map(|_| ())
}

/// Kartenausschnitt zusätzlich aus NET empfangen (Temperaturkarte); ohne
/// `area` endet das. `area` = `[Süd, West, Nord, Ost]`.
#[tauri::command]
pub async fn aprs_net_view(
    state: State<'_, AppState>,
    area: Option<(f64, f64, f64, f64)>,
) -> Result<(), String> {
    run_command(&state.engine, Command::AprsNetView(area))
        .await
        .map(|_| ())
}

/// Passt der gespeicherte Passcode? `None` = keiner gespeichert.
#[tauri::command]
pub async fn aprs_passcode_check(state: State<'_, AppState>) -> Result<Option<bool>, String> {
    let settings = state.settings.lock().map_err(|e| e.to_string())?.clone();
    vault_call(&state, move |v| passcode_check_in(v, &settings)).await
}

// ---- Kartenkacheln ----

/// Ziffernfolge ohne Vorzeichen (höchstens 10 Stellen) als Zahl.
fn tile_number<T: std::str::FromStr>(s: &str) -> Option<T> {
    if s.is_empty() || s.len() > 10 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Kachel aus der Adresse des Schemas: `hamtile://localhost/<map>/<z>/<x>/<y>`
/// (so übergibt wry sie auch unter Windows, wo die Seite
/// `http://hamtile.localhost/…` lädt) oder `http(s)://hamtile.localhost/…`;
/// alles andere `None`.
pub fn tile_key_from_uri(uri: &str) -> Option<TileKey> {
    let rest = [
        "hamtile://localhost/",
        "http://hamtile.localhost/",
        "https://hamtile.localhost/",
    ]
    .iter()
    .find_map(|p| uri.strip_prefix(p))?;
    let parts: Vec<&str> = rest.split('/').collect();
    let [map, z, x, y] = parts.as_slice() else {
        return None;
    };
    let map_ok = !map.is_empty()
        && map
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
    if !map_ok {
        return None;
    }
    Some(TileKey {
        map: (*map).to_string(),
        z: tile_number(z)?,
        x: tile_number(x)?,
        y: tile_number(y)?,
    })
}

/// Inhaltstyp nach der Dateiendung der Karte (unbekannt: PNG).
pub fn tile_mime(maps: &hamterm_app::aprs_settings::MapSettings, map: &str) -> &'static str {
    match maps.maps.iter().find(|m| m.id == map) {
        Some(m) if m.ext == "jpg" => "image/jpeg",
        _ => "image/png",
    }
}

/// Antwort des Schemas `hamtile` (blockierend: Ablage oder Abruf).
/// `Cache-Control: no-store`, damit nach „Neu laden“ keine alte Kachel bleibt.
pub fn tile_response(state: Option<&AppState>, uri: &str) -> tauri::http::Response<Vec<u8>> {
    let not_found = || {
        tauri::http::Response::builder()
            .status(404)
            .header("Cache-Control", "no-store")
            .body(Vec::new())
            .unwrap_or_default()
    };
    let (Some(state), Some(key)) = (state, tile_key_from_uri(uri)) else {
        return not_found();
    };
    match state.tiles.get(&key) {
        TileResult::Hit(bytes) => {
            let mime = match state.settings.lock() {
                Ok(s) => tile_mime(&s.map, &key.map),
                Err(_) => "image/png",
            };
            tauri::http::Response::builder()
                .status(200)
                .header("Content-Type", mime)
                .header("Cache-Control", "no-store")
                .body(bytes)
                .unwrap_or_else(|_| not_found())
        }
        TileResult::Miss => not_found(),
    }
}

/// Wetterberichte einer Station (Rufzeichen oder `obj:<Name>`) der letzten 24 Stunden.
#[tauri::command]
pub async fn aprs_wx_history(
    state: State<'_, AppState>,
    key: String,
) -> Result<Vec<hamterm_app::aprs_wx::WxSample>, String> {
    let since = chrono::Utc::now().timestamp_millis() - hamterm_app::aprs_wx::WX_HISTORY_MS;
    db_call(&state, move |s| {
        let name = key
            .strip_prefix(hamterm_aprs::stations::OBJECT_KEY_PREFIX)
            .unwrap_or(&key);
        let rows = s.aprs_frames_naming(since, name)?;
        Ok(hamterm_app::aprs_wx::wx_history(&rows, &key))
    })
    .await
}

/// Höhe, Geschwindigkeit und Messwerte einer Station (Rufzeichen oder
/// `obj:<Name>`) der letzten 24 Stunden.
#[tauri::command]
pub async fn aprs_track_history(
    state: State<'_, AppState>,
    key: String,
) -> Result<Vec<hamterm_app::aprs_track::TrackSample>, String> {
    let since = chrono::Utc::now().timestamp_millis() - hamterm_app::aprs_track::TRACK_HISTORY_MS;
    db_call(&state, move |s| {
        let name = key
            .strip_prefix(hamterm_aprs::stations::OBJECT_KEY_PREFIX)
            .unwrap_or(&key);
        let rows = s.aprs_frames_naming(since, name)?;
        Ok(hamterm_app::aprs_track::track_history(&rows, &key))
    })
    .await
}

/// Funkwege einer Station: wer hat welche Position gehört (alle gespeicherten Frames).
#[tauri::command]
pub async fn aprs_heard_paths(
    state: State<'_, AppState>,
    key: String,
) -> Result<Vec<hamterm_app::aprs_rf::HeardPath>, String> {
    db_call(&state, move |s| {
        let name = key
            .strip_prefix(hamterm_aprs::stations::OBJECT_KEY_PREFIX)
            .unwrap_or(&key);
        let rows = s.aprs_frames_naming(0, name)?;
        Ok(hamterm_app::aprs_rf::heard_paths(&rows, &key))
    })
    .await
}

/// Geländehöhen für mehrere Punkte `[lat, lon]` (je `None` ohne SRTM-Datei);
/// höchstens 2000 Punkte je Aufruf.
#[tauri::command]
pub async fn aprs_elevations(
    state: State<'_, AppState>,
    points: Vec<(f64, f64)>,
) -> Result<Vec<Option<f64>>, String> {
    if points.len() > 2000 {
        return Err("Zu viele Punkte".into());
    }
    let e = state.elevation.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if e.file_count() == 0 {
            return vec![None; points.len()];
        }
        points
            .iter()
            .map(|&(lat, lon)| e.height(lat, lon))
            .collect()
    })
    .await
    .map_err(|e| format!("Höhenabfrage abgebrochen: {e}"))
}

/// Geländehöhe in Metern unter einem Kartenpunkt (`None` ohne SRTM-Datei).
#[tauri::command]
pub async fn aprs_elevation(
    state: State<'_, AppState>,
    lat: f64,
    lon: f64,
) -> Result<Option<f64>, String> {
    let e = state.elevation.clone();
    tauri::async_runtime::spawn_blocking(move || e.height(lat, lon))
        .await
        .map_err(|e| format!("Höhenabfrage abgebrochen: {e}"))
}

/// Ordner der Kachelablage und der Höhendaten, Zahl der `.hgt`-Dateien.
#[derive(serde::Serialize)]
pub struct MapFolders {
    pub tiles: String,
    pub srtm: String,
    pub srtm_files: usize,
}

#[tauri::command]
pub async fn map_folders(state: State<'_, AppState>) -> Result<MapFolders, String> {
    let e = state.elevation.clone();
    let tiles = state.data_dir.join(TILES_DIR).display().to_string();
    tauri::async_runtime::spawn_blocking(move || MapFolders {
        tiles,
        srtm: e.root().display().to_string(),
        srtm_files: e.file_count(),
    })
    .await
    .map_err(|e| format!("Ordner nicht lesbar: {e}"))
}

/// Öffnet den Ordner der Höhendaten; legt ihn mit `srtm1` und `srtm3` an.
#[tauri::command]
pub fn srtm_open_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.elevation.root().to_path_buf();
    for sub in ["srtm1", "srtm3"] {
        let d = dir.join(sub);
        std::fs::create_dir_all(&d)
            .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", d.display()))?;
    }
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("Ordner konnte nicht geöffnet werden: {e}"))
}

/// Kachel als Bytes (Rückfall, falls das Schema nicht ausgeliefert wird).
#[tauri::command]
pub async fn tile_get(
    state: State<'_, AppState>,
    map: String,
    z: u8,
    x: u32,
    y: u32,
) -> Result<tauri::ipc::Response, String> {
    let tiles = state.tiles.clone();
    let key = TileKey { map, z, x, y };
    match tauri::async_runtime::spawn_blocking(move || tiles.get(&key))
        .await
        .map_err(|e| format!("Kachelabruf abgebrochen: {e}"))?
    {
        TileResult::Hit(bytes) => Ok(tauri::ipc::Response::new(bytes)),
        TileResult::Miss => Err("Kachel nicht vorhanden".into()),
    }
}

/// Sichtbaren Ausschnitt neu laden; liefert (neu, fehlgeschlagen).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn tile_reload(
    state: State<'_, AppState>,
    map: String,
    z: u8,
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
) -> Result<(u32, u32), String> {
    let tiles = state.tiles.clone();
    tauri::async_runtime::spawn_blocking(move || tiles.reload(&map, z, x0..=x1, y0..=y1))
        .await
        .map_err(|e| format!("Neuladen abgebrochen: {e}"))?
}

/// Quelle prüfen (Kachel 0/0/0); liefert die Dauer in ms.
#[tauri::command]
pub async fn tile_check(state: State<'_, AppState>, url: String) -> Result<u32, String> {
    let tiles = state.tiles.clone();
    tauri::async_runtime::spawn_blocking(move || tiles.check_source(&url))
        .await
        .map_err(|e| format!("Prüfen abgebrochen: {e}"))?
}

/// Belegte Größe der Ablage in Bytes.
#[tauri::command]
pub async fn tile_usage(state: State<'_, AppState>) -> Result<u64, String> {
    let tiles = state.tiles.clone();
    tauri::async_runtime::spawn_blocking(move || tiles.usage_bytes())
        .await
        .map_err(|e| format!("Größe nicht ermittelt: {e}"))
}

/// Ablage einer Karte oder (`None`) ganz leeren.
#[tauri::command]
pub async fn tile_clear(state: State<'_, AppState>, map: Option<String>) -> Result<(), String> {
    let tiles = state.tiles.clone();
    tauri::async_runtime::spawn_blocking(move || tiles.clear(map.as_deref()))
        .await
        .map_err(|e| format!("Ablage leeren abgebrochen: {e}"))?
}

/// Öffnet den Ordner der Ablage (legt ihn bei Bedarf an).
#[tauri::command]
pub fn tile_open_folder(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let dir = state.data_dir.join(TILES_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", dir.display()))?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| format!("Ordner konnte nicht geöffnet werden: {e}"))
}

/// Zustand der angezeigten Karte für die Kartenleiste.
#[tauri::command]
pub fn tile_status(state: State<'_, AppState>) -> TileStatus {
    state.tiles.status()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    #[test]
    fn peer_keys_list_and_actions() {
        use hamterm_app::hmode::sec::StationKey;
        let s = Store::open_memory().unwrap();
        let own = StationKey::generate().public();
        let (a, b) = (
            StationKey::generate().public(),
            StationKey::generate().public(),
        );
        s.key_seen("OE2ABC", &a, 10, None).unwrap();
        s.key_seen("OE2ABC", &b, 20, None).unwrap();
        let l = peer_keys_for(&s, &[("OE2WAO".into(), own)], "oe2abc-8").unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].pubkey, hex_encode(&a));
        assert_eq!(l[0].status, TrustStatus::Unconfirmed);
        assert_eq!(l[1].status, TrustStatus::Disputed);
        assert_eq!(l[0].fingerprint, fingerprint_text(&a));
        assert_eq!(
            l[0].check_code.as_deref(),
            Some(check_code(&own, &a).as_str())
        );
        // Ohne eigenen Schlüssel kein Prüfcode; ungültiges Rufzeichen: leer.
        assert!(peer_keys_for(&s, &[], "OE2ABC").unwrap()[0]
            .check_code
            .is_none());
        assert!(peer_keys_for(&s, &[], "CQ?").unwrap().is_empty());
        // Aktionen.
        set_peer_key_status_in(&s, "OE2ABC", &hex_encode(&a), PeerKeyAction::Confirm).unwrap();
        set_peer_key_status_in(&s, "OE2ABC", &hex_encode(&b), PeerKeyAction::Replace).unwrap();
        let l = peer_keys_for(&s, &[], "OE2ABC").unwrap();
        assert_eq!(l[0].status, TrustStatus::Replaced);
        assert_eq!(l[1].status, TrustStatus::Unconfirmed);
        assert!(set_peer_key_status_in(&s, "OE2ABC", "zz", PeerKeyAction::Confirm).is_err());
        assert_eq!(pubkey_from_hex(&hex_encode(&a)).unwrap(), a);
    }

    #[test]
    fn removing_call_deletes_its_mail_only() {
        use hamterm_app::store::{MailFolder, NewMail};
        let new = |rid: &str| NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: rid.into(),
            article_no: None,
            radio_no: None,
            from_addr: "OE2XZR@OE2XZR.AUT.EU".into(),
            to_addr: "OE2WAO".into(),
            subject: "Hallo".into(),
            date_ms: Some(1_000),
            size: 10,
            lines: 1,
            body: Some("Text".into()),
            raw_headers: String::new(),
            unread: true,
            raw: None,
        };
        let s = Store::open_memory().unwrap();
        for call in ["OE2WAO", "OE2XKL"] {
            s.mail_of(call).insert(&new("P1")).unwrap();
        }
        s.mail_of("OE2XKL").insert(&new("P2")).unwrap();
        for call in ["OE2WAO", "OE2XKL"] {
            s.mail_of(call).set_last_sync(5).unwrap();
            s.mail_of(call).set_radio_box("bpq:X").unwrap();
            s.mail_of(call).set_radio_high(9).unwrap();
        }
        let mut old = Settings::default();
        old.set_single_call("OE2WAO", 0);
        old.calls.push(old.calls[0].clone());
        old.calls[1].call = "OE2XKL".into();
        let mut new_s = old.clone();
        new_s.calls.remove(1);
        assert_eq!(removed_calls(&old, &new_s), ["OE2XKL"]);
        assert!(removed_calls(&new_s, &old).is_empty());
        assert!(removed_calls(&old, &old).is_empty());
        let n = delete_mail_of_calls(&s, &removed_calls(&old, &new_s));
        assert_eq!(n, 2);
        assert_eq!(s.mail_count_call("OE2XKL").unwrap(), 0);
        assert_eq!(s.mail_count_call("OE2WAO").unwrap(), 1);
        // Meta des entfernten Rufzeichens ist weg, das andere bleibt.
        let gone = s.mail_of("OE2XKL");
        assert_eq!(gone.last_sync().unwrap(), None);
        assert_eq!(gone.radio_box().unwrap(), None);
        assert_eq!(gone.radio_high().unwrap(), None);
        let kept = s.mail_of("OE2WAO");
        assert_eq!(kept.last_sync().unwrap(), Some(5));
        assert_eq!(kept.radio_box().unwrap().as_deref(), Some("bpq:X"));
        assert_eq!(kept.radio_high().unwrap(), Some(9));
    }

    #[test]
    fn prepare_for_save_drops_deleted_port_from_profiles() {
        let (mut s, _) = Settings::from_toml(
            "[station]
call = \"OE2WAO\"
ssid = 0
[[ports]]
id = 1
name = \"A\"
             [ports.kind]
type = \"kiss_tcp\"
",
        )
        .unwrap();
        s.calls[0].profiles[0].ports = vec![1, 2];
        let s = prepare_for_save(s).unwrap();
        assert!(s.calls[0].profiles.iter().all(|p| !p.ports.contains(&2)));
        assert!(s.calls[0].profiles[0].ports.contains(&1));
    }

    #[test]
    fn prepare_for_save_adopts_pending_mail_and_survives_reload() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        // Erstes Rufzeichen kommt von der Oberfläche mit Voreinstellungen.
        s.set_single_call("OE2WAO", 0);
        s.pending_mail = Some(hamterm_app::settings::MailSettings {
            host: "alt".into(),
            ..Default::default()
        });
        s.calls[0].mail = Default::default();
        let mut s = prepare_for_save(s).unwrap();
        assert!(s.pending_mail.is_none());
        assert_eq!(s.calls[0].mail.host, "alt");
        // Nutzer ändert die Mail, speichert, startet neu: Änderung bleibt.
        s.calls[0].mail.host = "neu".into();
        s.save(dir.path()).unwrap();
        let l = Settings::load(dir.path());
        assert_eq!(l.calls[0].mail.host, "neu");
        assert!(l.pending_mail.is_none());
    }

    #[test]
    fn peer_keys_check_code_per_own_call() {
        use hamterm_app::hmode::sec::StationKey;
        let s = Store::open_memory().unwrap();
        let (k1, k2) = (
            StationKey::generate().public(),
            StationKey::generate().public(),
        );
        let peer = StationKey::generate().public();
        s.key_seen("OE2ABC", &peer, 10, None).unwrap();
        let own = [("OE2WAO".to_string(), k1), ("OE2XKL".to_string(), k2)];
        let l = peer_keys_for(&s, &own, "OE2ABC").unwrap();
        assert_eq!(
            l[0].check_codes,
            vec![
                OwnCheckCode {
                    own_call: "OE2WAO".into(),
                    code: check_code(&k1, &peer)
                },
                OwnCheckCode {
                    own_call: "OE2XKL".into(),
                    code: check_code(&k2, &peer)
                },
            ]
        );
        assert_ne!(l[0].check_codes[0].code, l[0].check_codes[1].code);
        // Feld `check_code` bleibt der Code des Standard-Rufzeichens.
        assert_eq!(
            l[0].check_code.as_deref(),
            Some(check_code(&k1, &peer).as_str())
        );
    }

    #[test]
    fn own_calls_default_first_orders_and_dedups() {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        let mut zweit = s.calls[0].clone();
        zweit.call = "OE2XKL".into();
        zweit.profiles[0].id = 99;
        s.calls.insert(0, zweit);
        // Standard zeigt auf OE2WAO (jetzt an zweiter Stelle).
        assert_eq!(s.default_call(), Some("OE2WAO"));
        assert_eq!(own_calls_default_first(&s), vec!["OE2WAO", "OE2XKL"]);
    }

    #[test]
    fn capture_dir_prefers_documents() {
        let d = pick_capture_dir(Some("/docs".into()), Some("/home".into()));
        assert_eq!(d, Ok(PathBuf::from("/docs")));
    }

    #[test]
    fn capture_dir_ignores_missing_documents_dir() {
        let d = tempfile::tempdir().unwrap();
        let missing = d.path().join("gibt-es-nicht");
        let existing = d.path().to_path_buf();
        let filter = |p: PathBuf| Some(p).filter(|p| p.is_dir());
        assert_eq!(
            pick_capture_dir(filter(missing), Some("/home".into())),
            Ok(PathBuf::from("/home"))
        );
        assert_eq!(
            pick_capture_dir(filter(existing.clone()), Some("/home".into())),
            Ok(existing)
        );
    }

    #[test]
    fn capture_dir_falls_back_to_home() {
        assert_eq!(
            pick_capture_dir(None, Some("/home".into())),
            Ok(PathBuf::from("/home"))
        );
        assert!(pick_capture_dir(None, None).is_err());
    }

    #[test]
    fn startup_notes_most_important_first() {
        assert!(startup_note_keys(false, false).is_empty());
        assert_eq!(startup_note_keys(false, true), vec!["notice_crash_report"]);
        assert_eq!(
            startup_note_keys(true, false),
            vec!["notice_restore_interrupted"]
        );
        assert_eq!(
            startup_note_keys(true, true),
            vec!["notice_restore_interrupted", "notice_crash_report"]
        );
    }

    #[test]
    fn file_info_name_size_and_errors() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("bild.txt");
        std::fs::write(&f, b"12345").unwrap();
        assert_eq!(
            read_file_info(&f),
            Ok(FileInfo {
                name: "bild.txt".into(),
                size: 5,
                suggest_zip: true,
            })
        );
        let jpg = d.path().join("Foto.JPG");
        std::fs::write(&jpg, b"x").unwrap();
        assert!(!read_file_info(&jpg).unwrap().suggest_zip);
        assert!(read_file_info(d.path())
            .unwrap_err()
            .contains("keine Datei"));
        assert!(read_file_info(&d.path().join("fehlt"))
            .unwrap_err()
            .contains("nicht gefunden"));
    }

    #[test]
    fn send_file_compression_from_json() {
        let c: TxCompression = serde_json::from_str("\"huffman\"").unwrap();
        assert_eq!(c, TxCompression::Huffman);
        let c: TxCompression = serde_json::from_str("\"zip\"").unwrap();
        assert_eq!(c, TxCompression::Zip);
    }

    #[test]
    fn send_file_protocol_from_json() {
        let p: Option<TransferProtocol> = serde_json::from_str("\"didadit\"").unwrap();
        assert_eq!(p, Some(TransferProtocol::Didadit));
        let protokoll = |c: Command| match c {
            Command::SendFile {
                session,
                path,
                compression,
                protocol,
            } => {
                assert_eq!(session, SessionId(4));
                assert_eq!(path, PathBuf::from("C:/x/a.txt"));
                assert_eq!(compression, TxCompression::Zip);
                protocol
            }
            _ => panic!("kein SendFile"),
        };
        let c = send_file_command(4, "C:/x/a.txt".into(), TxCompression::Zip, p);
        assert_eq!(protokoll(c), TransferProtocol::Didadit);
        // Fehlt das Verfahren (ältere Oberfläche), gilt AutoBIN.
        let fehlt: Option<TransferProtocol> =
            serde_json::from_value(serde_json::Value::Null).unwrap();
        let c = send_file_command(4, "C:/x/a.txt".into(), TxCompression::Zip, fehlt);
        assert_eq!(protokoll(c), TransferProtocol::AutoBin);
    }

    /// Einstellungen mit `dir` als Download-Ordner.
    fn mit_download(dir: &Path) -> Settings {
        let mut s = Settings::default();
        s.transfer.download_dir = dir.to_string_lossy().into_owned();
        s
    }

    #[test]
    fn discard_partial_only_in_download_dir() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("dl");
        let anders = root.path().join("anders");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::create_dir_all(&anders).unwrap();
        for d in [&dl, &anders] {
            std::fs::write(d.join("a.bin.part"), b"123").unwrap();
            std::fs::write(d.join("a.bin.part.json"), b"{}").unwrap();
        }
        let s = mit_download(&dl);
        let fremd = anders.join("a.bin");
        assert!(discard_partial_in(&s, &fremd.to_string_lossy())
            .unwrap_err()
            .contains("nicht im Download-Ordner"));
        assert!(anders.join("a.bin.part").exists());
        assert!(anders.join("a.bin.part.json").exists());
        discard_partial_in(&s, &dl.join("a.bin").to_string_lossy()).unwrap();
        assert!(!dl.join("a.bin.part").exists());
        assert!(!dl.join("a.bin.part.json").exists());
        // Schon weg: kein Fehler.
        discard_partial_in(&s, &dl.join("a.bin").to_string_lossy()).unwrap();
    }

    #[test]
    fn partial_image_appends_eoi() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        let s = mit_download(&dl);
        let ziel = dl.join("foto.jpg");
        let b64 = |b: &[u8]| {
            use base64::Engine as _;
            format!(
                "data:image/jpeg;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(b)
            )
        };
        // Läuft noch: aus der Teildatei, `FF D9` angehängt.
        std::fs::write(dl.join("foto.jpg.part"), [0xFF, 0xD8, 1, 2, 3]).unwrap();
        assert_eq!(
            partial_image_in(&s, &ziel.to_string_lossy()),
            Ok(b64(&[0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9]))
        );
        // Fertig: aus der Datei, vorhandenes Ende bleibt einfach.
        std::fs::remove_file(dl.join("foto.jpg.part")).unwrap();
        std::fs::write(&ziel, [0xFF, 0xD8, 9, 0xFF, 0xD9]).unwrap();
        assert_eq!(
            partial_image_in(&s, &ziel.to_string_lossy()),
            Ok(b64(&[0xFF, 0xD8, 9, 0xFF, 0xD9]))
        );
        // Gepackter Strom: nicht anzeigbar.
        std::fs::write(dl.join("foto.jpg.part"), [1, 2, 3]).unwrap();
        let meta = hamterm_app::transfer::files::PartMeta {
            protocol: "hamterm".into(),
            deflate: Some(true),
            ..Default::default()
        };
        hamterm_app::transfer::files::write_meta(&dl.join("foto.jpg.part"), &meta).unwrap();
        assert!(partial_image_in(&s, &ziel.to_string_lossy()).is_err());
        // Über 10 MB: Fehler.
        let gross = dl.join("gross.jpg");
        std::fs::write(&gross, vec![0u8; 10 * 1024 * 1024 + 1]).unwrap();
        assert!(partial_image_in(&s, &gross.to_string_lossy()).is_err());
        // Kein JPEG, leer oder fehlend: Fehler.
        std::fs::write(dl.join("a.txt"), b"x").unwrap();
        assert!(partial_image_in(&s, &dl.join("a.txt").to_string_lossy()).is_err());
        std::fs::write(dl.join("leer.jpg"), b"").unwrap();
        assert!(partial_image_in(&s, &dl.join("leer.jpg").to_string_lossy()).is_err());
        assert!(partial_image_in(&s, &dl.join("fehlt.jpg").to_string_lossy()).is_err());
    }

    #[test]
    fn partial_image_outside_download_dir_rejected() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("dl");
        let anders = root.path().join("anders");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::create_dir_all(&anders).unwrap();
        std::fs::write(anders.join("x.jpg"), [0xFF, 0xD8]).unwrap();
        std::fs::write(root.path().join("x.jpg"), [0xFF, 0xD8]).unwrap();
        let s = mit_download(&dl);
        for p in [
            anders.join("x.jpg"),
            dl.join("..").join("x.jpg"),
            PathBuf::from(format!("{}/../x.jpg", dl.to_string_lossy())),
            PathBuf::from("x.jpg"),
            PathBuf::from(""),
        ] {
            let e = partial_image_in(&s, &p.to_string_lossy());
            assert!(e.is_err(), "{p:?}");
        }
    }

    #[test]
    fn discard_partial_rejects_traversal() {
        let root = tempfile::tempdir().unwrap();
        let dl = root.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::write(root.path().join("x.part"), b"1").unwrap();
        let s = mit_download(&dl);
        for p in [
            dl.join("..").join("x"),
            dl.join(".."),
            PathBuf::from(format!("{}/../x", dl.to_string_lossy())),
            PathBuf::from(""),
        ] {
            assert!(
                discard_partial_in(&s, &p.to_string_lossy()).is_err(),
                "{p:?}"
            );
        }
        assert!(root.path().join("x.part").exists());
    }

    #[test]
    fn title_and_clip() {
        assert_eq!(window_title(0), "hamterm");
        assert_eq!(window_title(3), "(3) hamterm");
        assert_eq!(clip("  kurz \n", 10), "kurz");
        assert_eq!(clip("äöüäöüäöü", 3), "äöü…");
        assert_eq!(clip("ab cd", 3), "ab…");
    }

    #[test]
    fn session_data_json_is_tagged() {
        let e = Event::SessionData {
            id: SessionId(3),
            text: "Hallo".into(),
            unverified: false,
            encryption: None,
            unencrypted: false,
        };
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["type"], "SessionData");
        assert_eq!(v["id"], 3);
        assert_eq!(v["text"], "Hallo");
        // Ohne Markierung bleibt das JSON wie bisher (kein Feld `unverified`).
        assert!(v.get("unverified").is_none());
        let e = Event::SessionData {
            id: SessionId(3),
            text: "x".into(),
            unverified: true,
            encryption: None,
            unencrypted: false,
        };
        assert_eq!(serde_json::to_value(&e).unwrap()["unverified"], true);
    }

    #[test]
    fn lagged_becomes_visible_error_event() {
        assert_eq!(
            lagged_event(7),
            Event::Error {
                message: "Anzeige hinkt nach: 7 Ereignisse übersprungen".into()
            }
        );
    }

    #[test]
    fn capture_name_format_and_no_overwrite() {
        let t = NaiveDate::from_ymd_opt(2026, 3, 5)
            .unwrap()
            .and_hms_opt(7, 9, 5)
            .unwrap();
        assert_eq!(capture_file_name(t), "hamterm-2026-03-05-070905.pcap");
        let d = Path::new("D");
        assert_eq!(
            capture_path(d, t, |_| false),
            d.join("hamterm-2026-03-05-070905.pcap")
        );
        let taken = [
            d.join("hamterm-2026-03-05-070905.pcap"),
            d.join("hamterm-2026-03-05-070905-2.pcap"),
        ];
        assert_eq!(
            capture_path(d, t, |p| taken.iter().any(|x| x == p)),
            d.join("hamterm-2026-03-05-070905-3.pcap")
        );
    }

    #[test]
    fn preview_uses_mirror_of_live_sessions() {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 1);
        let mut m = SessionMirror::default();
        assert_eq!(
            compute_preview(&s, &m.active(), "OE2XZR-8", 1).unwrap(),
            SsidPreview {
                call: "OE2WAO-1".into(),
                auto: false
            }
        );
        m.apply(&Event::SessionOpened {
            id: SessionId(1),
            local: "OE2WAO-1".into(),
            remote: "OE2XZR-8".into(),
            port: PortId(1),
            via: vec![],
            incoming: false,
            ssid_auto: false,
            port_name: "test".into(),
        });
        assert_eq!(
            compute_preview(&s, &m.active(), "OE2XZR-8", 1).unwrap(),
            SsidPreview {
                call: "OE2WAO-2".into(),
                auto: true
            }
        );
        m.apply(&Event::SessionState {
            id: SessionId(1),
            state: LinkState::Disconnected,
            reason: None,
        });
        assert!(
            !compute_preview(&s, &m.active(), "OE2XZR-8", 1)
                .unwrap()
                .auto
        );
        assert!(compute_preview(&s, &[], "!!", 1).is_err());
    }

    fn station(call: &str, locator: &str) -> Station {
        Station {
            call: call.into(),
            kind: StationKind::Mailbox,
            name: String::new(),
            qth: String::new(),
            locator: locator.into(),
            email: String::new(),
            website: String::new(),
            notes: String::new(),
            preferred_port: None,
            ..Default::default()
        }
    }

    #[test]
    fn station_info_with_locators() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE2XZR", "JN67NT"), None).unwrap();
        let i = compute_station_info(&db, "JN67MW", "oe2xzr").unwrap();
        assert_eq!(i.station.unwrap().call, "OE2XZR");
        let d = i.distance_km.unwrap();
        assert!((d - 15.2).abs() < 0.1, "Entfernung {d}");
        assert!(i.bearing_deg.is_some());
        assert_eq!(i.compass.as_deref(), Some("SE"));
        assert_eq!(i.stats.count, 0);
    }

    #[test]
    fn station_info_without_locator() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE2XZR", "JN67NT"), None).unwrap();
        db.save_station(&station("OE5DXL", ""), None).unwrap();
        for own in ["", "XX", "  "] {
            let i = compute_station_info(&db, own, "OE2XZR").unwrap();
            assert!(i.station.is_some());
            assert_eq!(
                (i.distance_km, i.bearing_deg, i.compass),
                (None, None, None)
            );
        }
        let i = compute_station_info(&db, "JN67MW", "OE5DXL").unwrap();
        assert_eq!(i.distance_km, None);
    }

    #[test]
    fn station_info_unknown_station() {
        let db = Store::open_memory().unwrap();
        let i = compute_station_info(&db, "JN67MW", "OE1ABC-3").unwrap();
        assert!(i.station.is_none());
        assert_eq!(i.stats.count, 0);
        assert_eq!(i.stats.last_ms, None);
        assert_eq!(i.distance_km, None);
        // Ungültiges Rufzeichen: unbekannt, kein Fehler
        assert!(compute_station_info(&db, "JN67MW", "!!")
            .unwrap()
            .station
            .is_none());
    }

    #[test]
    fn station_info_uses_assignment_rule() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE5DXL", "JN78"), None).unwrap();
        let i = compute_station_info(&db, "JN67MW", "OE5DXL-7").unwrap();
        assert_eq!(i.station.unwrap().call, "OE5DXL");
        assert!(i.distance_km.is_some());
    }

    #[test]
    fn station_info_count_per_callsign_date_per_entry() {
        use hamterm_app::store::{EndReason, NewLogEntry};
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE5DXL", ""), None).unwrap();
        db.save_station(&station("OE5DXL-7", ""), None).unwrap();
        for (remote, t) in [("OE5DXL-7", 1_000), ("OE5DXL-1", 5_000)] {
            let id = db
                .log_open(&NewLogEntry {
                    started_ms: t,
                    local: "OE2WAO".into(),
                    remote: remote.into(),
                    via: vec![],
                    incoming: true,
                    port_id: 1,
                    port_name: "HAMNET".into(),
                })
                .unwrap();
            db.log_connected(id, t + 10).unwrap();
            db.log_close(id, t + 100, EndReason::Remote, 0, 0).unwrap();
        }
        let i = compute_station_info(&db, "", "OE5DXL-7").unwrap();
        assert_eq!((i.stats.count, i.stats.last_ms), (2, Some(1_010)));
        let i = compute_station_info(&db, "", "OE5DXL-3").unwrap();
        assert_eq!((i.stats.count, i.stats.last_ms), (2, Some(5_010)));
    }

    #[test]
    fn without_database_commands_fail_with_text() {
        let db = Mutex::new(None);
        let err = with_db(&db, Some("kaputt"), |s| s.list_stations("", None)).unwrap_err();
        assert_eq!(err, "Datenbank nicht verfügbar: kaputt");
        let err = with_db(&db, None, |s| s.station("OE1ABC")).unwrap_err();
        assert!(err.starts_with("Datenbank nicht verfügbar: "));
        let ok = Mutex::new(Some(Store::open_memory().unwrap()));
        assert!(with_db(&ok, None, |s| s.list_stations("", None))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn open_databases_creates_file_and_three_connections() {
        let root = tempfile::tempdir().unwrap();
        // Erster Start: Ordner der Einstellungen gibt es noch nicht.
        let dir = root.path().join("neu");
        let (journal, cmd, engine) = open_databases(&dir).unwrap();
        cmd.save_station(&station("OE2XZR", ""), None).unwrap();
        assert!(journal.station("OE2XZR").unwrap().is_some());
        assert!(engine.station("OE2XZR").unwrap().is_some());
        assert!(dir.join(DB_FILE).exists());
    }

    #[test]
    fn engine_directory_is_never_missing() {
        // Ohne Datenbank: Ersatz, der Abfragen mit Fehler beantwortet
        // (sonst würde `known` stillschweigend alle annehmen).
        let d = engine_directory(None);
        assert!(d.find("OE1ABC").is_err());
        assert!(d.last_connection_ms("OE1ABC").is_err());
        // Mit Datenbank: echte Abfrage.
        let d = engine_directory(Some(Store::open_memory().unwrap()));
        assert_eq!(d.find("OE1ABC").unwrap(), None);
    }

    fn preview_settings() -> Settings {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 3);
        s.calls[0].name = "Mike".into();
        s
    }

    fn preview_now() -> NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(2026, 11, 22)
            .unwrap()
            .and_hms_opt(10, 30, 0)
            .unwrap()
    }

    #[test]
    fn preview_values_known_station() {
        let s = preview_settings();
        let ms = 1_700_000_000_000;
        let v = preview_values(&s, None, true, preview_now(), ms);
        assert_eq!(v.call, "OE5DXL");
        assert_eq!(v.name, "Hans");
        assert_eq!(v.qth, "Linz");
        let style = date_style(s.ui.date_format, &s.ui.lang);
        assert_eq!(v.last_conn, format_last_conn(Some(ms), style, &s.ui.lang));
        assert_eq!(v.mycall, "OE2WAO-3");
        assert_eq!(v.myname, "Mike");
        assert_eq!(v.date, "22.11.2026");
        assert_eq!(v.time, "10:30");
    }

    #[test]
    fn preview_values_use_configured_date_format() {
        let mut s = preview_settings();
        s.ui.date_format = hamterm_app::settings::DateFormat::Us;
        let v = preview_values(&s, None, false, preview_now(), 0);
        assert_eq!(v.date, "11/22/2026");
        assert_eq!(v.time, "10:30 AM");
        s.ui.date_format = hamterm_app::settings::DateFormat::Iso;
        let v = preview_values(&s, None, false, preview_now(), 0);
        assert_eq!(v.date, "2026-11-22");
    }

    #[test]
    fn preview_values_unknown_station_and_ssid_zero() {
        let mut s = preview_settings();
        s.set_single_call("OE2WAO", 0);
        s.calls[0].name = "Mike".into();
        let v = preview_values(&s, None, false, preview_now(), 0);
        assert_eq!(v.call, "OE9ABC-1");
        assert_eq!(v.name, "");
        assert_eq!(v.qth, "");
        assert_eq!(v.last_conn, "");
        assert_eq!(v.mycall, "OE2WAO");
    }

    #[test]
    fn preview_values_use_sending_call() {
        // Signatur einer Mail von OE2XKL: Name/QTH von OE2XKL, nie vom
        // Standard-Rufzeichen.
        let mut s = preview_settings();
        s.calls[0].qth = "Salzburg".into();
        let mut second = s.calls[0].clone();
        second.call = "OE2XKL".into();
        second.name = "Klaus".into();
        second.qth = "Linz".into();
        second.profiles.iter_mut().for_each(|p| p.id += 100);
        s.calls.push(second);
        let v = preview_values(&s, Some("oe2xkl-4"), false, preview_now(), 0);
        assert_eq!(v.mycall, "OE2XKL");
        assert_eq!(v.myname, "Klaus");
        assert_eq!(v.myqth, "Linz");
        // Unbekanntes Rufzeichen: leere Felder, kein Ausweichen.
        let v = preview_values(&s, Some("OE9ZZZ"), false, preview_now(), 0);
        assert_eq!(v.mycall, "OE9ZZZ");
        assert_eq!(v.myname, "");
        // Ohne Rufzeichen (Texte-Vorschau): Standard-Rufzeichen.
        let v = preview_values(&s, None, false, preview_now(), 0);
        assert_eq!(v.myname, "Mike");
    }

    fn set_user_version(p: &Path, v: i64) {
        rusqlite::Connection::open(p)
            .unwrap()
            .pragma_update(None, "user_version", v)
            .unwrap();
    }

    #[test]
    fn open_databases_reports_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        {
            let c = Store::open(&dir.path().join(DB_FILE)).unwrap();
            drop(c);
        }
        // Schema-Version von einer künftigen hamterm-Version vortäuschen.
        set_user_version(&dir.path().join(DB_FILE), 99);
        let err = open_databases(dir.path()).err().unwrap();
        assert!(err.contains("neueren"), "{err}");
    }

    #[test]
    fn open_databases_refuses_read_only_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(DB_FILE);
        drop(Store::open(&p).unwrap());
        let mut perm = std::fs::metadata(&p).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&p, perm.clone()).unwrap();
        let r = open_databases(dir.path());
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&p, perm).unwrap();
        let err = r.err().expect("schreibgeschützte Datenbank muss scheitern");
        assert!(!err.is_empty());
    }

    struct XorProtector;
    impl hamterm_app::vault::KeyProtector for XorProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            Ok(key.iter().map(|b| b ^ 0x5A).collect())
        }
        fn unprotect(
            &self,
            blob: &[u8],
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, hamterm_app::vault::UnprotectError> {
            Ok(zeroize::Zeroizing::new(
                blob.iter().map(|b| b ^ 0x5A).collect(),
            ))
        }
    }

    fn test_vault(dir: &Path) -> Mutex<Vault> {
        Mutex::new(Vault::new(dir.to_path_buf(), Box::new(XorProtector)))
    }

    fn flags(login: bool, sysop: bool) -> VaultStatus {
        VaultStatus {
            login,
            sysop,
            mail: false,
        }
    }

    /// Alte Einträge ohne eigenes Rufzeichen (Altbestand vor der Übernahme),
    /// direkt am Tresor – `secret_status` meldet sie nicht mehr.
    fn legacy_flags(v: &Mutex<Vault>, call: &str) -> VaultStatus {
        let (login, sysop, mail) = v.lock().unwrap().status(call).unwrap();
        VaultStatus { login, sysop, mail }
    }

    #[test]
    fn restore_path_never_deletes_mail_but_save_path_does() {
        use hamterm_app::backup::Target;
        use hamterm_app::store::{MailFolder, NewMail};
        let dir = tempfile::tempdir().unwrap();
        let mut two = Settings::default();
        two.set_single_call("OE2WAO", 0);
        two.calls.push(two.calls[0].clone());
        two.calls[1].call = "OE2XKL".into();
        two.calls[1].profiles[0].id = 2;
        two.calls[1].profiles[0].ssids = vec![5];
        let mut one = two.clone();
        one.calls.remove(1);
        let store = Store::open_memory().unwrap();
        store
            .mail_of("OE2XKL")
            .insert(&NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: "P1".into(),
                article_no: None,
                radio_no: None,
                from_addr: "OE2XZR@OE2XZR.AUT.EU".into(),
                to_addr: "OE2XKL".into(),
                subject: "Hallo".into(),
                date_ms: Some(1_000),
                size: 10,
                lines: 1,
                body: Some("Text".into()),
                raw_headers: String::new(),
                unread: true,
                raw: None,
            })
            .unwrap();
        let engine = Arc::new(hamterm_app::engine::start(two.clone()));
        let state = AppState::new(
            engine,
            two,
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            Arc::new(test_vault(dir.path())),
            Ok(store),
            None,
            None,
            Vec::new(),
            Arc::new(TabStore::new(dir.path(), false)),
        );
        // Einspielen eines Backups ohne OE2XKL: Mails bleiben.
        AppTarget::new(&state)
            .unwrap()
            .apply_settings(one.clone())
            .unwrap();
        let count = |s: &AppState| {
            with_db(s.command_store(), None, |d| d.mail_count_call("OE2XKL")).unwrap()
        };
        assert_eq!(count(&state), 1);
        // Speicherweg des Nutzers: apply gibt es zurück, purge löscht.
        let mut back = one.clone();
        back.calls.push(back.calls[0].clone());
        back.calls[1].call = "OE2XKL".into();
        back.calls[1].profiles[0].id = 2;
        back.calls[1].profiles[0].ssids = vec![5];
        apply_settings_blocking(&state, back).unwrap();
        let removed = apply_settings_blocking(&state, one).unwrap();
        assert_eq!(removed, ["OE2XKL"]);
        assert_eq!(count(&state), 1);
        // Während eines Einspielens wird nichts gelöscht.
        state.restore_flag().store(true, Ordering::SeqCst);
        purge_removed_mail(&state, &removed);
        assert_eq!(count(&state), 1);
        state.restore_flag().store(false, Ordering::SeqCst);
        purge_removed_mail(&state, &removed);
        assert_eq!(count(&state), 0);
    }

    #[test]
    fn status_without_own_call_ignores_legacy_login() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        {
            let mut g = v.lock().unwrap();
            g.set("OE2XZR-8", SecretKind::Login, Some("alt")).unwrap();
            g.set("OE2XZR-8", SecretKind::Sysop, Some("alt")).unwrap();
            g.set("OE2XZR-8", SecretKind::Mail, Some("m")).unwrap();
        }
        let got = secret_status(&v, "OE2XZR-8", None).unwrap();
        assert_eq!((got.login, got.sysop, got.mail), (false, false, true));
        let got = secret_status(&v, "OE2XZR-8", Some(" ")).unwrap();
        assert_eq!((got.login, got.sysop), (false, false));
        // Auch je eigenem Rufzeichen zählt der Altbestand nicht.
        let got = secret_status(&v, "OE2XZR-8", Some("OE2WAO")).unwrap();
        assert_eq!((got.login, got.sysop), (false, false));
    }

    #[test]
    fn key_command_rejects_unknown_call() {
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        assert_eq!(known_call(&s, "oe2wao-8").unwrap(), "OE2WAO");
        let err = known_call(&s, "OE2XYZ").unwrap_err();
        assert_eq!(err, "Rufzeichen OE2XYZ ist nicht eingetragen");
        assert!(known_call(&s, "").is_err());
    }

    #[test]
    fn station_key_info_creates_once_per_base_call() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let a = station_key_info_for(&v, "OE2WAO-8").unwrap();
        let b = station_key_info_for(&v, "OE2WAO").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.fingerprint.len(), 19);
        assert_ne!(station_key_info_for(&v, "OE2XYZ").unwrap(), a);
    }

    #[test]
    fn group_key_create_export_import_and_limits() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let mut v = v.lock().unwrap();
        let s = Store::open_memory().unwrap();
        let e = create_group_key_in(&s, &mut v, " Notfunk ").unwrap();
        assert_eq!(e.name, "Notfunk");
        assert_eq!(e.id.len(), 8);
        assert_eq!(e.file_name, "Notfunk.hamterm-group");
        assert!(create_group_key_in(&s, &mut v, "").is_err());
        // Export, dann Einlesen in einem zweiten Speicher.
        let out = d.path().join(&e.file_name);
        export_group_key_in(&s, &mut v, &e.id, &out).unwrap();
        let s2 = Store::open_memory().unwrap();
        let text = read_group_file(&out).unwrap();
        let e2 = import_group_key_text_in(&s2, &mut v, &text).unwrap();
        assert_eq!(e2.id, e.id);
        // Doppelt: „schon vorhanden“; kaputter Text und zu große Datei: Fehler.
        let err = import_group_key_text_in(&s2, &mut v, &text).unwrap_err();
        assert!(err.contains("schon vorhanden"), "{err}");
        assert!(import_group_key_text_in(&s2, &mut v, "hamterm-group:v1:AA:BB:CC").is_err());
        let big = d.path().join("big.hamterm-group");
        std::fs::write(&big, vec![b'A'; 5000]).unwrap();
        assert!(read_group_file(&big).is_err());
        assert!(group_key_open(&s, &mut v, "zz").is_err());
        assert!(group_key_open(&s, &mut v, "00000000").is_err());
        assert!(group_key_open(&s, &mut v, &e.id)
            .unwrap()
            .qr_svg()
            .unwrap()
            .contains("<svg"));
    }

    #[cfg(unix)]
    #[test]
    fn write_private_sets_mode_0600_even_when_overwriting() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("k");
        std::fs::write(&p, b"alt, viel laenger als neu").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_private(&p, b"neu").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"neu");
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let q = d.path().join("neu");
        write_private(&q, b"x").unwrap();
        assert_eq!(
            std::fs::metadata(&q).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn write_private_overwrites_and_truncates() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("k");
        write_private(&p, b"langer Inhalt").unwrap();
        write_private(&p, b"kurz").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"kurz");
    }

    #[test]
    fn station_key_export_checks_password_and_import_limits_size() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let out = d.path().join("k.hamterm-key");
        let err = export_station_key_to(&v, "OE2WAO", &out, Some("kurz")).unwrap_err();
        assert!(err.contains("mindestens 8"), "{err}");
        assert!(!out.exists());
        std::fs::write(&out, vec![b' '; keys::MAX_KEY_FILE + 10]).unwrap();
        let err = import_station_key_from(&v, "OE2WAO", &out, Some("passwort-1")).unwrap_err();
        assert_eq!(err, "Keine gültige hamterm-Schlüsseldatei");
        assert!(station_key_file_protected_at(&out).is_err());
        assert!(
            import_station_key_from(&v, "OE2WAO", &d.path().join("fehlt"), Some("passwort-1"))
                .unwrap_err()
                .starts_with("Datei nicht lesbar")
        );
        assert_eq!(call_base("oe2wao-8").as_deref(), Some("OE2WAO"));
        assert_eq!(call_base(""), None);
    }

    #[test]
    fn station_key_export_without_password_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let plain = d.path().join("ohne.hamterm-key");
        let prot = d.path().join("mit.hamterm-key");
        export_station_key_to(&v, "OE2WAO", &plain, None).unwrap();
        export_station_key_to(&v, "OE2WAO", &prot, Some("passwort-1")).unwrap();
        assert!(!station_key_file_protected_at(&plain).unwrap());
        assert!(station_key_file_protected_at(&prot).unwrap());
        let before = keys::key_info(&mut lock_vault(&v).unwrap(), "OE2WAO")
            .unwrap()
            .unwrap();
        // Auf einem zweiten Rechner einspielen: derselbe Fingerabdruck.
        let d2 = tempfile::tempdir().unwrap();
        let v2 = test_vault(d2.path());
        let info = import_station_key_from(&v2, "OE2WAO-3", &plain, None).unwrap();
        assert_eq!(info.fingerprint, before.fingerprint);
        let err = import_station_key_from(&v2, "OE2WAO", &prot, None).unwrap_err();
        assert!(err.contains("Passwort"), "{err}");
        let info = import_station_key_from(&v2, "OE2WAO", &prot, Some("passwort-1")).unwrap();
        assert_eq!(info.fingerprint, before.fingerprint);
    }

    #[test]
    fn vault_credentials_read_shared_vault() {
        let d = tempfile::tempdir().unwrap();
        let v = Arc::new(test_vault(d.path()));
        let creds = VaultCredentials(v.clone());
        assert!(creds
            .secret("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .is_none());
        // Später im Formular gesetzt: die Engine sieht es sofort.
        v.lock()
            .unwrap()
            .set("OE2XZR-8", SecretKind::Login, Some("pw-eins"))
            .unwrap();
        let got = creds
            .secret("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .unwrap();
        assert_eq!(got.as_str(), "pw-eins");
        assert!(creds
            .secret("OE2XZR-8", SecretKind::Sysop)
            .unwrap()
            .is_none());
    }

    #[test]
    fn login_secrets_need_own_call() {
        let d = tempfile::tempdir().unwrap();
        let v = Arc::new(test_vault(d.path()));
        for kind in [SecretKind::Login, SecretKind::Sysop] {
            assert_eq!(
                set_secret(&v, "OE2XZR-8", kind, Some("x"), None).unwrap_err(),
                MSG_OWN_CALL_MISSING
            );
            assert_eq!(
                reveal_secret(&v, "OE2XZR-8", kind, Some(" ")).unwrap_err(),
                MSG_OWN_CALL_MISSING
            );
        }
        set_secret(
            &v,
            "OE2XZR-8",
            SecretKind::Login,
            Some("wao"),
            Some("OE2WAO"),
        )
        .unwrap();
        set_secret(
            &v,
            "OE2XZR-8",
            SecretKind::Sysop,
            Some("xkl"),
            Some("OE2XKL"),
        )
        .unwrap();
        // Mail-Passwort ohne eigenes Rufzeichen wie bisher.
        set_secret(&v, "OE2WAO", SecretKind::Mail, Some("m"), None).unwrap();
        assert_eq!(
            reveal_secret(&v, "OE2WAO", SecretKind::Mail, None)
                .unwrap()
                .as_deref(),
            Some("m")
        );
        assert_eq!(
            reveal_secret(&v, "OE2XZR-8", SecretKind::Login, Some("OE2WAO-3"))
                .unwrap()
                .as_deref(),
            Some("wao")
        );
        assert_eq!(
            reveal_secret(&v, "OE2XZR-8", SecretKind::Login, Some("OE2XKL")).unwrap(),
            None
        );
        assert_eq!(
            secret_status(&v, "OE2XZR-8", Some("OE2XKL")).unwrap(),
            flags(false, true)
        );
        // Die Engine liest je eigenem Rufzeichen.
        let creds = VaultCredentials(v.clone());
        let got = creds
            .login_secret("OE2XZR-8", "OE2WAO", SecretKind::Login)
            .unwrap()
            .unwrap();
        assert_eq!(got.as_str(), "wao");
        assert!(creds
            .login_secret("OE2XZR-8", "OE2XKL", SecretKind::Login)
            .unwrap()
            .is_none());
    }

    #[test]
    fn migrate_logins_moves_db_and_vault() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let db = d.path().join("h.db");
        let store = Store::open(&db).unwrap();
        store
            .save_station(
                &Station {
                    call: "OE2XZR-8".into(),
                    kind: StationKind::Mailbox,
                    ..Default::default()
                },
                None,
            )
            .unwrap();
        // Alte Anmeldedaten in der Datenbank (nur noch über eine alte
        // Datenbank oder Sicherung erreichbar; `save_station` schreibt sie nicht).
        rusqlite::Connection::open(&db)
            .unwrap()
            .execute(
                "UPDATE stations SET login_method = 'numbers' WHERE call = 'OE2XZR-8'",
                [],
            )
            .unwrap();
        v.lock()
            .unwrap()
            .set("OE2XZR-8", SecretKind::Login, Some("pw"))
            .unwrap();
        migrate_logins(Some(&store), &v, "OE2WAO");
        assert!(store.station_login("OE2XZR-8", "OE2WAO").unwrap().is_some());
        assert_eq!(
            reveal_secret(&v, "OE2XZR-8", SecretKind::Login, Some("OE2WAO"))
                .unwrap()
                .as_deref(),
            Some("pw")
        );
        // Ohne Mail-Rufzeichen passiert nichts.
        migrate_logins(Some(&store), &v, " ");
    }

    #[test]
    fn migrate_logins_keeps_first_target_for_vault() {
        // Scheitert der Tresor-Teil und ändert der Nutzer danach das
        // Mail-Rufzeichen, gehen die Passwörter trotzdem an das Rufzeichen
        // der ersten Übernahme.
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let store = Store::open_memory().unwrap();
        migrate_logins(Some(&store), &v, "OE2WAO");
        v.lock()
            .unwrap()
            .set("OE2XZR-8", SecretKind::Login, Some("pw"))
            .unwrap();
        migrate_logins(Some(&store), &v, "OE2XKL");
        assert_eq!(
            reveal_secret(&v, "OE2XZR-8", SecretKind::Login, Some("OE2WAO"))
                .unwrap()
                .as_deref(),
            Some("pw")
        );
        assert_eq!(
            reveal_secret(&v, "OE2XZR-8", SecretKind::Login, Some("OE2XKL")).unwrap(),
            None
        );
    }

    #[test]
    fn vault_credentials_open_group_key_for_engine() {
        // Weg der Engine zu einem Gruppenschlüssel: Verzeichnis (versiegelt)
        // + Tresor ohne Entsperr-Abfrage; der Klartext liegt nie auf Platte.
        let d = tempfile::tempdir().unwrap();
        let v = Arc::new(test_vault(d.path()));
        let store = Store::open_memory().unwrap();
        let g = hamterm_app::groupkey::GroupKey::generate("Notfunk").unwrap();
        let id = store.group_key_add(&mut v.lock().unwrap(), &g, 1).unwrap();
        let dir = engine_directory(Some(store));
        let (name, sealed) = dir.group_key_sealed(&id).unwrap().unwrap();
        assert_eq!(name, "Notfunk");
        assert!(!sealed.windows(g.key.len()).any(|w| w == g.key.as_slice()));
        let creds = VaultCredentials(v.clone());
        let got =
            hamterm_app::store::groupkeys::unseal_row(&id, name, &sealed, |s| creds.open_sealed(s))
                .unwrap();
        assert_eq!(got.key.as_slice(), g.key.as_slice());
        assert_eq!(dir.group_key_sealed(&[0; 4]).unwrap(), None);
    }

    #[test]
    fn try_lock_brief_retries_briefly_then_gives_up() {
        // Kurz belegt (10 ms): ein späterer Versuch bekommt den Tresor. Mit vielen
        // Pausen, damit ein ausgelasteter Testrechner (Windows-CI) den Halter
        // nicht über die drei kurzen Pausen hinaus schlafen lässt.
        let m = Arc::new(Mutex::new(7u8));
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let holder = {
            let m = m.clone();
            std::thread::spawn(move || {
                let _g = m.lock().unwrap();
                held_tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(10));
            })
        };
        held_rx.recv().unwrap();
        assert_eq!(*try_lock_retry(&m, 400, VAULT_BUSY_PAUSE).unwrap(), 7);
        holder.join().unwrap();
        // Dauerhaft belegt: aufgeben nach höchstens drei Pausen.
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let m = m.clone();
            std::thread::spawn(move || {
                let _g = m.lock().unwrap();
                held_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        let start = std::time::Instant::now();
        let err = try_lock_brief(&m).unwrap_err();
        let dauer = start.elapsed();
        assert_eq!(err, MSG_VAULT_BUSY);
        assert!(dauer >= VAULT_BUSY_PAUSE * VAULT_BUSY_RETRIES, "{dauer:?}");
        assert!(dauer < Duration::from_millis(500), "{dauer:?}");
        assert!(VAULT_BUSY_PAUSE * VAULT_BUSY_RETRIES <= Duration::from_millis(50));
        release_tx.send(()).unwrap();
        holder.join().unwrap();
    }

    #[test]
    fn vault_credentials_never_block_on_busy_vault() {
        let d = tempfile::tempdir().unwrap();
        let v = Arc::new(test_vault(d.path()));
        let creds = VaultCredentials(v.clone());
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = {
            let v = v.clone();
            std::thread::spawn(move || {
                let _g = v.lock().unwrap();
                held_tx.send(()).unwrap();
                let _ = release_rx.recv();
            })
        };
        held_rx.recv().unwrap();
        let start = std::time::Instant::now();
        let err = creds.secret("OE2XZR-8", SecretKind::Login).unwrap_err();
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(err.contains("Schlüsselbund gesperrt"), "{err}");
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        assert!(creds
            .secret("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .is_none());
    }

    #[test]
    fn rename_moves_secrets_delete_removes() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        {
            let mut g = v.lock().unwrap();
            g.set("OE2XZR", SecretKind::Login, Some("pw-eins")).unwrap();
            g.set("OE2XZR", SecretKind::Sysop, Some("pw-zwei")).unwrap();
        }
        assert_eq!(legacy_flags(&v, "oe2xzr"), flags(true, true));
        rename_secrets(&v, "OE2XZR", "OE2XZR-8").unwrap();
        assert_eq!(legacy_flags(&v, "OE2XZR"), flags(false, false));
        let moved = v
            .lock()
            .unwrap()
            .get("OE2XZR-8", SecretKind::Sysop)
            .unwrap()
            .unwrap();
        assert_eq!(moved.as_str(), "pw-zwei");
        // Nur andere Schreibweise desselben Rufzeichens: nichts passiert.
        rename_secrets(&v, "OE2XZR-8", "oe2xzr-8").unwrap();
        assert_eq!(legacy_flags(&v, "OE2XZR-8"), flags(true, true));
        remove_secrets(&v, "OE2XZR-8").unwrap();
        assert_eq!(legacy_flags(&v, "OE2XZR-8"), flags(false, false));
        // Unbekannte Rufzeichen sind kein Fehler.
        remove_secrets(&v, "DL1ABC").unwrap();
        rename_secrets(&v, "DL1ABC", "DL1ABD").unwrap();
    }

    #[test]
    fn new_station_keeps_existing_secrets() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        // Anmeldepasswort der Box aus den Mail-Einstellungen, danach legt
        // der Nutzer den Kontakt von Hand an: das Passwort bleibt.
        v.lock()
            .unwrap()
            .set("OE2XZR-8", SecretKind::Login, Some("box-pw"))
            .unwrap();
        secrets_after_save(&v, None, "OE2XZR-8").unwrap();
        assert_eq!(legacy_flags(&v, "OE2XZR-8"), flags(true, false));
        let pw = v
            .lock()
            .unwrap()
            .get("OE2XZR-8", SecretKind::Login)
            .unwrap()
            .unwrap();
        assert_eq!(pw.as_str(), "box-pw");
        // Umbenennen nimmt die Passwörter dagegen mit.
        v.lock()
            .unwrap()
            .set("OE2XZR-8", SecretKind::Sysop, Some("s"))
            .unwrap();
        secrets_after_save(&v, Some("OE2XZR-8"), "OE2XZR-9").unwrap();
        assert_eq!(legacy_flags(&v, "OE2XZR-9"), flags(true, true));
    }

    #[test]
    fn station_with_mail_user_call_keeps_mail_secret() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let mail = |v: &Mutex<Vault>, call: &str| {
            v.lock()
                .unwrap()
                .get(call, SecretKind::Mail)
                .unwrap()
                .map(|s| s.as_str().to_string())
        };
        v.lock()
            .unwrap()
            .set("OE2WAO", SecretKind::Mail, Some("tcp-pw"))
            .unwrap();
        // Neuer Stationseintrag mit dem Rufzeichen des Mail-Benutzers.
        secrets_after_save(&v, None, "OE2WAO").unwrap();
        assert_eq!(mail(&v, "OE2WAO").as_deref(), Some("tcp-pw"));
        // Umbenennen nimmt das Mail-Passwort nicht mit.
        secrets_after_save(&v, Some("OE2WAO"), "OE2WAO-5").unwrap();
        assert_eq!(mail(&v, "OE2WAO").as_deref(), Some("tcp-pw"));
        assert_eq!(mail(&v, "OE2WAO-5"), None);
        // Zurück und löschen: Mail-Passwort bleibt.
        secrets_after_save(&v, Some("OE2WAO-5"), "OE2WAO").unwrap();
        remove_secrets(&v, "OE2WAO").unwrap();
        assert_eq!(mail(&v, "OE2WAO").as_deref(), Some("tcp-pw"));
        // Eine andere Station auf dieses Rufzeichen umbenennen überschreibt es nicht.
        v.lock()
            .unwrap()
            .set("DL1ABC", SecretKind::Login, Some("l"))
            .unwrap();
        secrets_after_save(&v, Some("DL1ABC"), "OE2WAO").unwrap();
        assert_eq!(mail(&v, "OE2WAO").as_deref(), Some("tcp-pw"));
        assert!(legacy_flags(&v, "OE2WAO").login);
    }

    #[test]
    fn new_station_ignores_unreadable_vault() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(hamterm_app::vault::VAULT_FILE), b"kaputt").unwrap();
        let v = test_vault(d.path());
        assert!(secret_status(&v, "OE2ABC", None).is_err());
        // Neuer Eintrag: kein Tresorzugriff, kein Fehler fürs Formular.
        secrets_after_save(&v, None, "OE2ABC").unwrap();
        // Umbenennen meldet den Fehler weiterhin.
        assert!(secrets_after_save(&v, Some("OE2ABC"), "OE2ABD").is_err());
    }

    #[test]
    fn unreadable_vault_gives_error_text_without_secret() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        v.lock()
            .unwrap()
            .set("OE2XZR", SecretKind::Login, Some("geheim-xyz"))
            .unwrap();
        std::fs::write(d.path().join(hamterm_app::vault::VAULT_FILE), b"kaputt").unwrap();
        let v = test_vault(d.path());
        let err = rename_secrets(&v, "OE2XZR", "OE2XZR-1").unwrap_err();
        assert!(!err.is_empty() && !err.contains("geheim-xyz"), "{err}");
        assert!(secret_status(&v, "OE2XZR", None).is_err());
        assert!(remove_secrets(&v, "OE2XZR").is_err());
        // Gleiches Rufzeichen (auch andere Schreibweise): Tresor bleibt unberührt.
        rename_secrets(&v, "OE2XZR", "oe2xzr-0").unwrap();
    }

    #[test]
    fn vault_status_serializes_flags_only() {
        let j = serde_json::to_value(flags(true, false)).unwrap();
        assert_eq!(
            j,
            serde_json::json!({"login": true, "sysop": false, "mail": false})
        );
    }

    /// Attrappe der Engine-Sperre: zeichnet die Aufrufe auf.
    struct FakeLock {
        sessions: u32,
        fail_on: Option<bool>,
        calls: std::cell::RefCell<Vec<bool>>,
    }

    impl FakeLock {
        fn new(sessions: u32) -> FakeLock {
            FakeLock {
                sessions,
                fail_on: None,
                calls: Default::default(),
            }
        }
    }

    impl RestoreLock for FakeLock {
        fn set_restoring(&self, on: bool) -> Result<u32, String> {
            self.calls.borrow_mut().push(on);
            if self.fail_on == Some(on) {
                return Err("Engine antwortet nicht".into());
            }
            Ok(self.sessions)
        }
    }

    #[test]
    fn restore_refused_with_open_session() {
        let lock = FakeLock::new(1);
        let mut ran = false;
        let r = with_restore_lock(&lock, || {
            ran = true;
            Ok(())
        });
        assert_eq!(r, Err("Bitte zuerst alle Verbindungen trennen".to_string()));
        assert!(!ran, "ohne Einspielen");
        assert_eq!(*lock.calls.borrow(), vec![true, false], "Sperre wieder aus");
    }

    #[test]
    fn restore_lock_is_always_released() {
        // Erfolg
        let lock = FakeLock::new(0);
        assert_eq!(with_restore_lock(&lock, || Ok(7)), Ok(7));
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        // Fehler beim Einspielen
        let lock = FakeLock::new(0);
        let r: Result<(), String> = with_restore_lock(&lock, || Err("kaputt".into()));
        assert_eq!(r, Err("kaputt".to_string()));
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        // Panik beim Einspielen
        let lock = FakeLock::new(0);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = with_restore_lock(&lock, || -> Result<(), String> { panic!("Absturz") });
        }));
        assert!(r.is_err());
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        // Sperre nicht setzbar (Engine antwortet nicht): trotzdem lösen, nicht einspielen.
        let mut lock = FakeLock::new(0);
        lock.fail_on = Some(true);
        let mut ran = false;
        let r = with_restore_lock(&lock, || {
            ran = true;
            Ok(())
        });
        assert_eq!(r, Err("Engine antwortet nicht".to_string()));
        assert!(!ran);
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
    }

    #[test]
    fn second_restore_is_refused_while_running() {
        let running = AtomicBool::new(false);
        let r = with_exclusive_restore(&running, || {
            assert!(running.load(Ordering::SeqCst));
            // Doppelklick: zweiter Aufruf, während der erste läuft.
            let mut ran = false;
            let second = with_exclusive_restore(&running, || {
                ran = true;
                Ok(())
            });
            assert_eq!(second, Err("Einspielen läuft bereits".to_string()));
            assert!(!ran);
            assert!(running.load(Ordering::SeqCst), "erster läuft weiter");
            Ok(1)
        });
        assert_eq!(r, Ok(1));
        assert!(!running.load(Ordering::SeqCst), "danach frei");
        // Auch nach Fehler und Panik wieder frei.
        let _ = with_exclusive_restore(&running, || -> Result<(), String> { Err("x".into()) });
        assert!(!running.load(Ordering::SeqCst));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ =
                with_exclusive_restore(&running, || -> Result<(), String> { panic!("Absturz") });
        }));
        assert!(!running.load(Ordering::SeqCst));
        // Backup erstellen während des Einspielens: abgewiesen.
        running.store(true, Ordering::SeqCst);
        assert_eq!(
            create_allowed(&running),
            Err("Einspielen läuft".to_string())
        );
        running.store(false, Ordering::SeqCst);
        assert_eq!(create_allowed(&running), Ok(()));
    }

    /// Sperre, deren Lösen einmal scheitert.
    struct FlakyRelease {
        failures: std::cell::Cell<u32>,
        calls: std::cell::RefCell<Vec<bool>>,
    }

    impl RestoreLock for FlakyRelease {
        fn set_restoring(&self, on: bool) -> Result<u32, String> {
            self.calls.borrow_mut().push(on);
            if !on && self.failures.get() > 0 {
                self.failures.set(self.failures.get() - 1);
                return Err("Engine antwortet nicht".into());
            }
            Ok(0)
        }
    }

    #[test]
    fn release_is_retried_once() {
        let lock = FlakyRelease {
            failures: std::cell::Cell::new(1),
            calls: Default::default(),
        };
        assert_eq!(with_restore_lock(&lock, || Ok(())), Ok(()));
        assert_eq!(*lock.calls.borrow(), vec![true, false, false]);
        // Nur ein zweiter Versuch, keine Schleife.
        let lock = FlakyRelease {
            failures: std::cell::Cell::new(5),
            calls: Default::default(),
        };
        assert_eq!(with_restore_lock(&lock, || Ok(())), Ok(()));
        assert_eq!(*lock.calls.borrow(), vec![true, false, false]);
    }

    #[test]
    fn backup_dest_inside_private_dirs_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let config = root.path().join("config");
        let data = root.path().join("data");
        let docs = root.path().join("docs");
        for d in [&config, &data.join("backups"), &docs] {
            std::fs::create_dir_all(d).unwrap();
        }
        let private = [config.as_path(), data.as_path()];
        let msg = Err("Bitte einen anderen Speicherort wählen".to_string());
        assert_eq!(check_backup_dest(&config.join("a.htbak"), &private), msg);
        assert_eq!(
            check_backup_dest(&data.join("backups").join("a.htbak"), &private),
            msg
        );
        // Über Umwege (`..`) in denselben Ordner.
        assert_eq!(
            check_backup_dest(&docs.join("..").join("config").join("a.htbak"), &private),
            msg
        );
        assert_eq!(check_backup_dest(&docs.join("a.htbak"), &private), Ok(()));
        // Nur ähnlicher Name, anderer Ordner.
        let similar = root.path().join("config2");
        std::fs::create_dir_all(&similar).unwrap();
        assert_eq!(
            check_backup_dest(&similar.join("a.htbak"), &private),
            Ok(())
        );
        // Datenordner existiert noch nicht: kein Fehler.
        let missing = root.path().join("fehlt");
        assert_eq!(
            check_backup_dest(&docs.join("a.htbak"), &[missing.as_path()]),
            Ok(())
        );
    }

    #[test]
    fn open_data_folder_rejects_other_names() {
        let d = Path::new("D");
        assert_eq!(data_subfolder(d, "logs"), Ok(d.join("logs")));
        assert_eq!(data_subfolder(d, "backups"), Ok(d.join("backups")));
        for bad in [
            "", ".", "..", "../logs", "logs/..", "Logs", "BACKUPS", "captures", "/", "C:\\",
        ] {
            assert!(data_subfolder(d, bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn inspect_errors_map_to_text() {
        use hamterm_app::backup::InspectError;
        assert_eq!(
            inspect_error_text(InspectError::NeedsPassword),
            "PASSWORD_REQUIRED"
        );
        assert_eq!(inspect_error_text(InspectError::Other("x y".into())), "x y");
    }

    #[test]
    fn open_databases_reports_unopenable_path() {
        let dir = tempfile::tempdir().unwrap();
        // Ein Ordner mit dem Namen der Datenbankdatei lässt sich nicht öffnen.
        std::fs::create_dir(dir.path().join(DB_FILE)).unwrap();
        assert!(open_databases(dir.path()).is_err());
    }

    fn aprs_settings_for(call: &str, ssid: u8) -> Settings {
        let mut s = Settings::default();
        s.set_single_call(call, 1);
        s.aprs.profile = s.calls[0].profiles[0].id;
        s.aprs.ssid = ssid;
        s
    }

    #[test]
    fn restore_with_aprs_part_reloads_engine() {
        let mut calls = 0;
        let mut notes = Vec::new();
        reload_aprs_after_restore(&[Part::Settings, Part::Log], &mut notes, || {
            calls += 1;
            Ok(CommandReply::None)
        });
        assert_eq!(calls, 0, "ohne APRS-Teil kein Neuladen");
        reload_aprs_after_restore(&[Part::Settings, Part::Aprs], &mut notes, || {
            calls += 1;
            Ok(CommandReply::None)
        });
        assert_eq!(calls, 1);
        assert!(notes.is_empty());
        reload_aprs_after_restore(&[Part::Aprs], &mut notes, || Err("weg".into()));
        assert_eq!(notes.len(), 1);
        assert!(notes[0].contains("weg"), "{notes:?}");
    }

    #[test]
    fn aprs_conversation_only_for_own_calls() {
        let s = aprs_settings_for("OE2WAO", 9);
        for ok in ["OE2WAO", "OE2WAO-9", "OE2WAO-1"] {
            assert_eq!(check_own_aprs_call(&s, ok), Ok(()), "{ok}");
        }
        for bad in ["OE2WAOX", "OE2WA", "DL1ABC-9", "", "oe2wao-9"] {
            assert!(check_own_aprs_call(&s, bad).is_err(), "{bad:?}");
        }
        // Ohne APRS-Rufzeichen ist nichts änderbar.
        assert!(check_own_aprs_call(&Settings::default(), "OE2WAO").is_err());
    }

    #[test]
    fn passcode_check_none_without_secret() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let s = aprs_settings_for("OE2WAO", 9);
        assert_eq!(passcode_check_in(&v, &s), Ok(None));
        // Ohne APRS-Rufzeichen ebenfalls nichts zu prüfen.
        assert_eq!(passcode_check_in(&v, &Settings::default()), Ok(None));
    }

    #[test]
    fn passcode_check_true_for_matching() {
        let d = tempfile::tempdir().unwrap();
        let v = test_vault(d.path());
        let s = aprs_settings_for("OE2WAO", 9);
        let code = hamterm_aprs::passcode::compute("OE2WAO").to_string();
        // Gespeichert unter dem Grundrufzeichen, geprüft mit SSID 9.
        v.lock()
            .unwrap()
            .set("OE2WAO", SecretKind::Aprs, Some(&code))
            .unwrap();
        assert_eq!(passcode_check_in(&v, &s), Ok(Some(true)));
        v.lock()
            .unwrap()
            .set("OE2WAO", SecretKind::Aprs, Some("1"))
            .unwrap();
        assert_eq!(passcode_check_in(&v, &s), Ok(Some(false)));
    }

    #[test]
    fn tile_key_parses_strictly() {
        let key = Some(hamterm_app::tiles::TileKey {
            map: "standard".into(),
            z: 5,
            x: 17,
            y: 11,
        });
        // So kommt die Adresse an: wry schreibt unter Windows
        // `http://hamtile.localhost/…` in `hamtile://localhost/…` um;
        // Linux/macOS laden `hamtile://localhost/…` direkt.
        assert_eq!(
            tile_key_from_uri("hamtile://localhost/standard/5/17/11"),
            key
        );
        // Falls eine wry-Fassung nicht umschreibt.
        assert_eq!(
            tile_key_from_uri("http://hamtile.localhost/standard/5/17/11"),
            key
        );
        assert_eq!(
            tile_key_from_uri("https://hamtile.localhost/standard/5/17/11"),
            key
        );
        // Karte als Host: nicht mehr gültig (wäre mit „localhost“ mehrdeutig).
        assert_eq!(tile_key_from_uri("hamtile://standard/5/17/11"), None);
        for rest in [
            "",
            "/",
            "standard/5/17",
            "standard/5/17/11/",
            "standard/5/17/11/2",
            "standard/5/17/11.png",
            "standard/5/17/11?x=1",
            "standard/-1/0/0",
            "standard/+5/0/0",
            "standard/5/0x1/0",
            "standard/999/0/0",
            "standard/5/99999999999/0",
            "standard//0/0",
            "../5/0/0",
            "/5/0/0",
            "a%20b/5/0/0",
            "Standard/5/0/0",
        ] {
            for prefix in ["http://hamtile.localhost/", "hamtile://localhost/"] {
                let uri = format!("{prefix}{rest}");
                assert_eq!(tile_key_from_uri(&uri), None, "{uri:?}");
            }
        }
        for other in [
            "http://ipc.localhost/standard/5/17/11",
            "http://hamtile.localhost.evil/standard/5/17/11",
            "file://standard/5/17/11",
            "hamtile://localhost.evil/standard/5/17/11",
            "hamtile://evil/standard/5/17/11",
        ] {
            assert_eq!(tile_key_from_uri(other), None, "{other:?}");
        }
    }

    #[test]
    fn tile_mime_by_extension() {
        let s = hamterm_app::aprs_settings::MapSettings::default();
        assert_eq!(tile_mime(&s, "standard"), "image/png");
        assert_eq!(tile_mime(&s, "sat"), "image/jpeg");
        assert_eq!(tile_mime(&s, "unbekannt"), "image/png");
    }
}
