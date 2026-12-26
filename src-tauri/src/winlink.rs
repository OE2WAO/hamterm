//! Brücke für das Winlink-Konto: Abgleich von Hand und im Intervall über
//! Telnet zum Winlink-Server (CMS, W1), über ein Packet-Gateway (W2a) oder
//! über ein Funkmodem (ARDOP, VARA; W3),
//! „Konto prüfen“ je Weg, Passwort im Schlüsselspeicher, Nachrichten in den
//! Winlink-Postausgang.
//!
//! Der Winlink-Abgleich hat eine eigene Sperre je Rufzeichen
//! ([`WinlinkShared`]); über Telnet läuft er unabhängig vom
//! PR-Box-Abgleich. Über Funk (Packet, Funkmodem) belegt er zusätzlich
//! Rufzeichen und Port
//! ([`RadioClaims`], gemeinsam mit dem PR-Box-Abruf über Funk). Ergebnis
//! und Zwischenstand gehen als Ereignis `mail` mit `account: "winlink"` an
//! die Oberfläche ([`WinlinkStatus`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use hamterm_app::diagnostics::TARGET_APP;
use hamterm_app::mail::radio::link::RadioError;
use hamterm_app::mail::radio::route::{parse_route, RadioRoute};
use hamterm_app::mail::winlink::b2f::{Credentials as B2fCredentials, SessionParams, MAX_MESSAGE};
use hamterm_app::mail::winlink::link::ByteLink;
use hamterm_app::mail::winlink::message::new_mid;
use hamterm_app::mail::winlink::packet::{connect_gateway, gateway_wait, modem_wait, route_hops};
use hamterm_app::mail::winlink::sync::{self as wl_sync, SyncReport as WlSyncReport};
use hamterm_app::mail::winlink::{address, telnet};
use hamterm_app::own_calls::ProfileId;
use hamterm_app::settings::{
    MailCharset, PortKind, Settings, WinlinkRoute, WinlinkSettings, MAIL_RADIO_INTERVAL_MIN,
};
use hamterm_app::store::mail::{MailAccount, MailCounts, MailMessage};
use hamterm_app::store::Store;
use hamterm_app::vault::SecretKind;
use hamterm_app::{Credentials, EngineHandle};
use hamterm_ax25::Callsign;
use hamterm_transport::{ExtModemType, PortId, VARA_CALLS_MAX};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use zeroize::Zeroizing;

use crate::commands::{lock_vault, AppState, VaultCredentials};
use crate::mail::{
    files_info, is_due, mail_call_in, mime_mail, next_due_ms, open_net_store, port_label,
    radio_busy_text, RadioClaims, RadioUser, RouteState, RouteStatus, MAIL_EVENT, MSG_NOT_FOUND,
    MSG_OUTBOX_BUSY,
};

pub const MSG_WL_OFF: &str = "Winlink ist aus – bitte in den Optionen einschalten";
pub const MSG_WL_TELNET_OFF: &str = "Telnet ist aus – bitte in den Optionen einschalten";
pub const MSG_WL_NO_HOST: &str = "Winlink: Telnet-Host oder -Port fehlt";
pub const MSG_WL_NO_PASSWORD: &str = "Kein Winlink-Passwort hinterlegt";
pub const MSG_WL_RUNNING: &str = "Winlink-Abgleich läuft – bitte gleich noch einmal versuchen";
pub const MSG_WL_RESTORING: &str = "Einspielen läuft – Winlink-Abgleich übersprungen";
pub const MSG_NO_RECIPIENT: &str = "Kein Empfänger";
pub const MSG_WL_PACKET_OFF: &str = "Winlink über Packet ist aus oder nicht eingerichtet";
pub const MSG_WL_MODEM_OFF: &str = "Winlink über Funkmodem ist aus oder nicht eingerichtet";
pub const MSG_WL_ABORTED: &str = "Winlink-Abgleich abgebrochen";

/// Höchstzeit für den TCP-Verbindungsaufbau zum CMS.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Längster Betreff (Winlink-Grenze 128 Zeichen, wl2k-go/CMS).
const SUBJECT_MAX: usize = 128;
/// Längster Text (wie beim PR-Box-Postausgang).
const BODY_MAX: usize = 1024 * 1024;

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Grundrufzeichen (ohne SSID, groß).
fn base(call: &str) -> String {
    call.trim()
        .split('-')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase()
}

// ------------------------------------------------------------ Zustand

/// Ergebnis der letzten „Konto prüfen“ über Packet (nur im Speicher; die
/// Oberfläche entscheidet damit über den Tab der Prüfung).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WinlinkCheckResult {
    /// Fehlertext; `None` = Anmeldung erfolgreich.
    pub error: Option<String>,
    pub finished_ms: i64,
}

/// Bericht eines Winlink-Abgleichs für die Oberfläche (ohne Verlauf).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WinlinkReport {
    /// Vom Server angenommen.
    pub sent: u32,
    /// Neu im Posteingang.
    pub received: u32,
    /// Abgelehnt (bleibt mit Fehlertext im Postausgang).
    pub rejected: u32,
    /// Fehlertext (ohne Zugangsdaten).
    pub error: Option<String>,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
    pub finished_ms: i64,
    pub duration_ms: i64,
}

impl WinlinkReport {
    fn from_sync(r: &WlSyncReport, started: Instant) -> Self {
        WinlinkReport {
            sent: r.sent,
            received: r.received,
            rejected: r.rejected,
            error: r.error.clone(),
            tx_bytes: r.bytes.0,
            rx_bytes: r.bytes.1,
            finished_ms: now_ms(),
            duration_ms: started.elapsed().as_millis() as i64,
        }
    }
}

/// Inhalt des Ereignisses `mail` für das Winlink-Konto eines Rufzeichens
/// (`account` ist immer `winlink`; die PR-Box meldet `MailStatus`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WinlinkStatus {
    pub account: MailAccount,
    /// Eigenes Grundrufzeichen.
    pub call: String,
    /// Winlink-Abgleich dieses Rufzeichens läuft.
    pub running: bool,
    /// „Winlink nutzen“ eingeschaltet.
    pub enabled: bool,
    /// Winlink-Passwort hinterlegt (Tresor nicht lesbar: `false`).
    pub has_password: bool,
    /// Ende des letzten fehlerfreien Abgleichs (in der Datenbank gemerkt).
    pub last_ok_ms: Option<i64>,
    pub last_report: Option<WinlinkReport>,
    pub counts: MailCounts,
    /// Warum zuletzt nicht abgeglichen wurde.
    pub note: Option<String>,
    /// Nächster Abgleich nach Intervall (fehlt bei Intervall 0 oder aus).
    pub next_ms: Option<i64>,
    /// Weg-Knöpfe Telnet, Packet und Funkmodem (wie beim PR-Box-Konto).
    pub routes: WinlinkRoutes,
    /// Sitzung (Engine) des laufenden Abgleichs über Packet oder Funkmodem; die
    /// Oberfläche öffnet damit den Tab wie beim PR-Box-Abruf über Funk.
    pub packet_session: Option<u64>,
    /// Gateway des Packet-Wegs (leer = nicht eingerichtet).
    pub packet_gateway: String,
    /// Gateway des Wegs Funkmodem (leer = nicht eingerichtet).
    pub modem_gateway: String,
    /// Der laufende Packet- oder Modem-Lauf ist „Konto prüfen“ (kein Abgleich).
    pub checking: bool,
    /// Ergebnis der letzten Kontoprüfung über Funk.
    pub last_check: Option<WinlinkCheckResult>,
}

/// Weg-Knöpfe des Winlink-Kontos.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct WinlinkRoutes {
    pub telnet: RouteStatus,
    pub packet: RouteStatus,
    pub modem: RouteStatus,
}

#[derive(Default)]
struct CallState {
    running: bool,
    /// Letzter Versuch über Telnet.
    last_attempt_ms: Option<i64>,
    /// Letzter Versuch über Packet (eigenes Intervall).
    last_packet_ms: Option<i64>,
    /// Letzter Versuch über Funkmodem (eigenes Intervall).
    last_modem_ms: Option<i64>,
    last_report: Option<WinlinkReport>,
    note: Option<String>,
    /// Weg des laufenden Abgleichs.
    current: Option<WinlinkRoute>,
    /// Weg des letzten fehlerfreien Abgleichs.
    active: Option<WinlinkRoute>,
    /// Fehler des letzten Versuchs je Weg.
    telnet_error: Option<String>,
    packet_error: Option<String>,
    modem_error: Option<String>,
    /// Sitzung des laufenden Abgleichs über Funk.
    session: Option<u64>,
    /// Laufender Funk-Lauf ist eine Kontoprüfung.
    checking: bool,
    /// Ergebnis der letzten Kontoprüfung über Funk.
    last_check: Option<WinlinkCheckResult>,
    /// „Abbrechen“ (nur über Funk wirksam); zu Beginn jedes Laufs gelöscht.
    abort: Arc<AtomicBool>,
}

impl CallState {
    /// Letzter Versuch über `route`.
    fn last_ms(&self, route: WinlinkRoute) -> Option<i64> {
        match route {
            WinlinkRoute::Telnet => self.last_attempt_ms,
            WinlinkRoute::Packet => self.last_packet_ms,
            WinlinkRoute::Modem => self.last_modem_ms,
        }
    }

    fn last_ms_mut(&mut self, route: WinlinkRoute) -> &mut Option<i64> {
        match route {
            WinlinkRoute::Telnet => &mut self.last_attempt_ms,
            WinlinkRoute::Packet => &mut self.last_packet_ms,
            WinlinkRoute::Modem => &mut self.last_modem_ms,
        }
    }
}

#[derive(Default)]
struct Inner {
    calls: HashMap<String, CallState>,
    started_ms: Option<i64>,
}

/// Zustand der Winlink-Abgleiche aller Rufzeichen (Teil von `MailShared`).
#[derive(Default)]
pub struct WinlinkShared {
    inner: Mutex<Inner>,
}

/// Sperre „Winlink-Abgleich von `call` läuft“; beim Verlassen gelöst
/// (auch bei Panik).
pub struct WinlinkGuard<'a> {
    shared: &'a WinlinkShared,
    call: String,
}

impl Drop for WinlinkGuard<'_> {
    fn drop(&mut self) {
        let mut g = self.shared.lock();
        let c = g.calls.entry(self.call.clone()).or_default();
        c.running = false;
        c.current = None;
        c.session = None;
        c.checking = false;
    }
}

impl WinlinkShared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Belegt die Sperre von `call`, wenn dort kein Abgleich und kein
    /// Einspielen läuft. Erst belegen, dann die Einspiel-Marke lesen
    /// (Gegenstück `mail_idle`: erst Marke setzen, dann
    /// [`WinlinkShared::any_running`] lesen).
    pub fn begin(&self, call: &str, restoring: &AtomicBool) -> Result<WinlinkGuard<'_>, String> {
        let call = base(call);
        {
            let mut g = self.lock();
            let c = g.calls.entry(call.clone()).or_default();
            if c.running {
                return Err(MSG_WL_RUNNING.into());
            }
            c.running = true;
        }
        let guard = WinlinkGuard { shared: self, call };
        if restoring.load(Ordering::SeqCst) {
            return Err(MSG_WL_RESTORING.into());
        }
        Ok(guard)
    }

    #[cfg(test)]
    pub fn is_running(&self, call: &str) -> bool {
        self.lock()
            .calls
            .get(&base(call))
            .is_some_and(|c| c.running)
    }

    /// Läuft irgendein Winlink-Abgleich (Einspielen wartet darauf)?
    pub fn any_running(&self) -> bool {
        self.lock().calls.values().any(|c| c.running)
    }

    /// Start des Läufers (erster Intervall-Abgleich nach der Startverzögerung).
    pub fn set_started(&self, now_ms: i64) {
        self.lock().started_ms = Some(now_ms);
    }

    /// Setzt den Hinweis von `call`; `true`, wenn er sich geändert hat.
    fn set_note(&self, call: &str, note: Option<String>) -> bool {
        let mut g = self.lock();
        let c = g.calls.entry(base(call)).or_default();
        let changed = c.note != note;
        c.note = note;
        changed
    }

    /// Verwirft den Zustand nicht mehr eingetragener Rufzeichen (laufende bleiben).
    pub fn retain_calls(&self, settings: &Settings) {
        self.lock()
            .calls
            .retain(|call, c| c.running || settings.call_entry(call).is_some());
    }

    /// Über `route` nach Intervall fällige Rufzeichen (Weg bereit, Intervall
    /// nicht 0, Passwort hinterlegt, kein Abgleich läuft); belegt sie mit `now_ms`
    /// als letztem Versuch auf diesem Weg, damit sie nicht gleich noch einmal
    /// fällig sind. Rufzeichen in `skip` (in dieser Runde schon über einen
    /// anderen Weg dran) bleiben fällig.
    fn claim_due_via(
        &self,
        route: WinlinkRoute,
        now_ms: i64,
        settings: &Settings,
        has_password: &dyn Fn(&str) -> bool,
        skip: &[String],
    ) -> Vec<String> {
        let mut g = self.lock();
        let started = g.started_ms;
        let mut due = Vec::new();
        for entry in &settings.calls {
            let w = &settings.winlink_effective(&entry.winlink);
            let interval = route_interval(w, route);
            if !route_ready(w, route) || interval == 0 {
                continue;
            }
            let call = base(&entry.call);
            // Ohne Passwort kein Versuch (kein Thread, kein Hinweis im Takt).
            if skip.contains(&call) || !has_password(&call) {
                continue;
            }
            let c = g.calls.entry(call.clone()).or_default();
            if !c.running && is_due(now_ms, c.last_ms(route), started, interval) {
                *c.last_ms_mut(route) = Some(now_ms);
                due.push(call);
            }
        }
        due
    }

    /// Fällige Abgleiche einer Runde: je Rufzeichen höchstens ein Weg, in der
    /// Reihenfolge Telnet, Packet, Funkmodem.
    fn claim_round(
        &self,
        now_ms: i64,
        settings: &Settings,
        has_password: &dyn Fn(&str) -> bool,
    ) -> Vec<(String, WinlinkRoute)> {
        let mut due: Vec<(String, WinlinkRoute)> = Vec::new();
        for route in ROUTES {
            let skip: Vec<String> = due.iter().map(|(call, _)| call.clone()).collect();
            let calls = self.claim_due_via(route, now_ms, settings, has_password, &skip);
            due.extend(calls.into_iter().map(|call| (call, route)));
        }
        due
    }

    /// Nächste Fälligkeit von `call` über alle Wege (ohne laufenden Abgleich).
    fn due_of(g: &Inner, call: &str, w: &WinlinkSettings) -> Option<i64> {
        let c = g.calls.get(&base(call));
        if c.is_some_and(|c| c.running) {
            return None;
        }
        ROUTES
            .into_iter()
            .filter(|&r| route_ready(w, r))
            .filter_map(|r| {
                next_due_ms(
                    c.and_then(|c| c.last_ms(r)),
                    g.started_ms,
                    route_interval(w, r),
                )
            })
            .min()
    }

    /// Zeit bis zum nächsten fälligen Winlink-Abgleich (mindestens 1 s);
    /// `None`, wenn keiner im Intervall läuft.
    pub fn next_wait(&self, now_ms: i64, settings: &Settings) -> Option<Duration> {
        let g = self.lock();
        settings
            .calls
            .iter()
            .filter_map(|e| Self::due_of(&g, &e.call, &settings.winlink_effective(&e.winlink)))
            .map(|due| Duration::from_millis(due.saturating_sub(now_ms).max(1_000) as u64))
            .min()
    }

    fn next_ms(&self, call: &str, w: &WinlinkSettings) -> Option<i64> {
        Self::due_of(&self.lock(), call, w)
    }

    /// Abbruch-Kennzeichen von `call`, gelöscht (Beginn eines Laufs).
    fn fresh_abort(&self, call: &str) -> Arc<AtomicBool> {
        let mut g = self.lock();
        let a = g.calls.entry(base(call)).or_default().abort.clone();
        a.store(false, Ordering::SeqCst);
        a
    }
}

/// „Abbrechen“ des Winlink-Abgleichs von `call` (über Funk: Verbindung
/// trennen; Telnet läuft zu Ende). Ohne laufenden Abgleich ohne Wirkung:
/// jeder Lauf beginnt mit gelöschtem Kennzeichen.
pub fn winlink_abort_in(shared: &WinlinkShared, call: &str) {
    shared
        .lock()
        .calls
        .entry(base(call))
        .or_default()
        .abort
        .store(true, Ordering::SeqCst);
}

/// Alle Wege in der Reihenfolge, in der sie drankommen.
const ROUTES: [WinlinkRoute; 3] = [
    WinlinkRoute::Telnet,
    WinlinkRoute::Packet,
    WinlinkRoute::Modem,
];

/// Weg nutzbar: Winlink an, der Weg an und eingerichtet.
fn route_ready(w: &WinlinkSettings, route: WinlinkRoute) -> bool {
    match route {
        WinlinkRoute::Telnet => w.ready(),
        WinlinkRoute::Packet => w.enabled && w.packet.ready(),
        WinlinkRoute::Modem => w.enabled && w.modem.ready(),
    }
}

/// Intervall des Wegs in Minuten, 0 = aus; über Funk sonst mindestens
/// 10 Minuten.
fn route_interval(w: &WinlinkSettings, route: WinlinkRoute) -> u32 {
    let radio = |n: u32| match n {
        0 => 0,
        n => n.max(MAIL_RADIO_INTERVAL_MIN),
    };
    match route {
        WinlinkRoute::Telnet => w.interval_min,
        WinlinkRoute::Packet => radio(w.packet.interval_min),
        WinlinkRoute::Modem => radio(w.modem.interval_min),
    }
}

/// Weg eines Abgleichs: der gewählte (nie Rückfall), ohne Wahl der
/// bevorzugte; ist der nicht eingerichtet, der erste bereite in der
/// Reihenfolge Telnet, Packet, Funkmodem. Fehler = Grund des
/// gewählten bzw. bevorzugten Wegs.
pub fn choose_route(
    w: &WinlinkSettings,
    route: Option<WinlinkRoute>,
) -> Result<WinlinkRoute, String> {
    if !w.enabled {
        return Err(MSG_WL_OFF.into());
    }
    let ready = |r: WinlinkRoute| route_ready(w, r);
    let why = |r: WinlinkRoute| match r {
        WinlinkRoute::Telnet if !w.telnet_enabled => MSG_WL_TELNET_OFF.to_string(),
        WinlinkRoute::Telnet => MSG_WL_NO_HOST.to_string(),
        WinlinkRoute::Packet => MSG_WL_PACKET_OFF.to_string(),
        WinlinkRoute::Modem => MSG_WL_MODEM_OFF.to_string(),
    };
    match route {
        Some(r) if ready(r) => Ok(r),
        Some(r) => Err(why(r)),
        None => std::iter::once(w.prefer)
            .chain(ROUTES)
            .find(|&r| ready(r))
            .ok_or_else(|| why(w.prefer)),
    }
}

/// Stand eines Weg-Knopfs (wie `route_status` der PR-Box).
fn route_status(
    route: WinlinkRoute,
    configured: bool,
    enabled: bool,
    c: Option<&CallState>,
) -> RouteStatus {
    let error = c.and_then(|c| match route {
        WinlinkRoute::Telnet => c.telnet_error.clone(),
        WinlinkRoute::Packet => c.packet_error.clone(),
        WinlinkRoute::Modem => c.modem_error.clone(),
    });
    let state = if c.is_some_and(|c| c.current == Some(route)) {
        RouteState::Running
    } else if error.is_some() {
        RouteState::Failed
    } else if c.is_some_and(|c| c.active == Some(route)) {
        RouteState::Active
    } else {
        RouteState::Idle
    };
    RouteStatus {
        configured,
        enabled,
        state,
        detail: if state == RouteState::Failed {
            error
        } else {
            None
        },
    }
}

/// Winlink-Passwort des eigenen Rufzeichens `call` (Schlüssel: Grundrufzeichen).
fn password(call: &str, creds: &dyn Credentials) -> Result<Option<Zeroizing<String>>, String> {
    Ok(creds
        .secret(&base(call), SecretKind::Winlink)?
        .filter(|p| !p.is_empty()))
}

/// Stand des Winlink-Kontos von `call` (ohne Datenbank: Zähler 0).
pub fn status_of(
    shared: &WinlinkShared,
    settings: &Settings,
    call: &str,
    creds: &dyn Credentials,
    store: Option<&Store>,
) -> WinlinkStatus {
    let call = base(call);
    let w = settings
        .call_entry(&call)
        .map(|e| settings.winlink_effective(&e.winlink))
        .unwrap_or_default();
    let (running, last_report, note, routes, packet_session, checking, last_check) = {
        let g = shared.lock();
        let c = g.calls.get(&call);
        let routes = WinlinkRoutes {
            telnet: route_status(
                WinlinkRoute::Telnet,
                !w.host.trim().is_empty() && w.port != 0,
                w.enabled && w.telnet_enabled,
                c,
            ),
            packet: route_status(
                WinlinkRoute::Packet,
                !w.packet.gateway.trim().is_empty(),
                w.enabled && w.packet.enabled,
                c,
            ),
            modem: route_status(
                WinlinkRoute::Modem,
                w.modem.port != 0 && !w.modem.gateway.trim().is_empty(),
                w.enabled && w.modem.enabled,
                c,
            ),
        };
        let (running, last_report, note, session) = c.map_or((false, None, None, None), |c| {
            (c.running, c.last_report.clone(), c.note.clone(), c.session)
        });
        let checking = c.is_some_and(|c| c.checking);
        let last_check = c.and_then(|c| c.last_check.clone());
        (
            running,
            last_report,
            note,
            routes,
            session,
            checking,
            last_check,
        )
    };
    let scope = store.map(|s| s.winlink_of(&call));
    WinlinkStatus {
        account: MailAccount::Winlink,
        running,
        enabled: w.enabled,
        has_password: matches!(password(&call, creds), Ok(Some(_))),
        last_ok_ms: scope.as_ref().and_then(|s| s.last_sync().ok().flatten()),
        last_report,
        counts: scope
            .as_ref()
            .and_then(|s| s.counts().ok())
            .unwrap_or_default(),
        note,
        next_ms: shared.next_ms(&call, &w),
        routes,
        packet_session,
        packet_gateway: w.packet.gateway.trim().to_ascii_uppercase(),
        modem_gateway: w.modem.gateway.trim().to_ascii_uppercase(),
        checking,
        last_check,
        call,
    }
}

// ------------------------------------------------------------ Abgleich

/// Leitung zu einem Gateway über Funk (Läufer: über die Engine; Tests:
/// Gateway-Simulator). AX.25-Quelle ist das eigene Rufzeichen aus
/// `profile`; auf Modemports meldet sich hamterm mit `local`.
/// `on_session` erfährt die Sitzung der Engine (Tab).
pub trait PacketConnect: Sync {
    fn connect<'a>(
        &self,
        port: PortId,
        profile: ProfileId,
        route: &RadioRoute,
        local: Option<&str>,
        abort: &'a AtomicBool,
        on_session: &dyn Fn(u64),
    ) -> Result<Box<dyn ByteLink + 'a>, RadioError>;
}

/// [`PacketConnect`] über die Engine ([`connect_gateway`]).
pub struct EngineGateway(pub Arc<EngineHandle>);

impl PacketConnect for EngineGateway {
    fn connect<'a>(
        &self,
        port: PortId,
        profile: ProfileId,
        route: &RadioRoute,
        local: Option<&str>,
        abort: &'a AtomicBool,
        on_session: &dyn Fn(u64),
    ) -> Result<Box<dyn ByteLink + 'a>, RadioError> {
        let link = connect_gateway(
            &self.0,
            port,
            profile,
            route,
            abort,
            &|id| on_session(id.0),
            local,
        )?;
        Ok(Box::new(link))
    }
}

/// Eingaben für einen Winlink-Abgleich (Befehl, Läufer, Tests).
pub struct WlCtx<'a> {
    pub shared: &'a WinlinkShared,
    pub settings: &'a Settings,
    /// Eigenes Rufzeichen (SSID egal).
    pub call: &'a str,
    pub creds: &'a dyn Credentials,
    pub store: &'a Store,
    pub restoring: &'a AtomicBool,
    pub emit: &'a dyn Fn(WinlinkStatus),
    /// Funk-Belegung (gemeinsam mit dem PR-Box-Abruf über Funk).
    pub radio: &'a RadioClaims,
    /// Leitung zum Gateway über Funk.
    pub gateway: &'a dyn PacketConnect,
}

impl WlCtx<'_> {
    fn status(&self, call: &str) -> WinlinkStatus {
        status_of(
            self.shared,
            self.settings,
            call,
            self.creds,
            Some(self.store),
        )
    }

    /// Nicht abgeglichen: Hinweis merken, bei Änderung melden.
    fn refuse(&self, call: &str, why: String) -> String {
        if self.shared.set_note(call, Some(why.clone())) {
            tracing::warn!(target: TARGET_APP, "Winlink-Abgleich {call} nicht möglich: {why}");
            (self.emit)(self.status(call));
        }
        why
    }
}

/// Winlink-Einstellungen eines eingetragenen eigenen Rufzeichens.
fn winlink_of(settings: &Settings, call: &str) -> Result<(String, WinlinkSettings), String> {
    let call = mail_call_in(settings, call)?;
    let w = settings
        .call_entry(&call)
        .map(|e| settings.winlink_effective(&e.winlink))
        .unwrap_or_default();
    Ok((call, w))
}

/// Alles für einen Lauf über Funk (Packet, Funkmodem), vor dem Senden geprüft.
struct PacketPlan {
    /// Über ein Funkmodem (sonst Packet).
    modem: bool,
    port: PortId,
    /// Unterkonfiguration des Winlink-Rufzeichens auf `port` (AX.25-Quelle).
    profile: ProfileId,
    /// Winlink-Rufzeichen (Quelle und Anmeldung).
    source: String,
    route: RadioRoute,
    /// Höchstdauer je Warten ([`gateway_wait`] bzw. [`modem_wait`]).
    wait: Duration,
}

impl PacketPlan {
    fn user(&self) -> RadioUser {
        if self.modem {
            RadioUser::WinlinkModem
        } else {
            RadioUser::WinlinkPacket
        }
    }

    /// Rufzeichen, mit dem sich das Modem meldet (Packet: keines).
    fn local(&self) -> Option<&str> {
        self.modem.then_some(self.source.as_str())
    }

    fn params(&self) -> SessionParams {
        if self.modem {
            SessionParams::modem(self.wait)
        } else {
            SessionParams::packet(self.wait)
        }
    }

    /// Bezeichnung des Wegs in der Diagnose.
    fn via_name(&self) -> &'static str {
        if self.modem {
            "Funkmodem"
        } else {
            "Packet"
        }
    }
}

/// Port, Quelle und Weg für Winlink über Packet. Das Winlink-Rufzeichen
/// muss ein eigenes mit Unterkonfiguration auf dem Port sein (nie mit
/// fremdem Rufzeichen senden). Port 0 = erster Port, der kein externes Modem
/// ist.
fn packet_plan(settings: &Settings, call: &str, w: &WinlinkSettings) -> Result<PacketPlan, String> {
    let port = match w.packet.port {
        0 => settings
            .ports
            .iter()
            .find(|p| !p.is_ext_modem())
            .map(|p| p.id)
            .ok_or(MSG_WL_PACKET_OFF)?,
        n => PortId(n),
    };
    // Modemports gehören dem Weg Funkmodem.
    if settings
        .ports
        .iter()
        .any(|p| p.id == port && p.is_ext_modem())
    {
        return Err(MSG_WL_PACKET_OFF.into());
    }
    let source = w.effective_call(call);
    let profile = settings.mail_profile_for_port(&source, port).map_err(|_| {
        format!(
            "Winlink über Packet: {source} ist auf Port {} nicht eingerichtet",
            port_label(settings, port)
        )
    })?;
    let route = parse_route(&w.packet.via, &w.packet.gateway)?;
    let baud = settings
        .ports
        .iter()
        .find(|p| p.id == port)
        .map_or(0, |p| p.link.radio_baud);
    Ok(PacketPlan {
        modem: false,
        port,
        profile,
        source,
        wait: gateway_wait(baud, route_hops(&route)),
        route,
    })
}

/// Port, Quelle und Ziel für Winlink über Funkmodem. Das Winlink-Rufzeichen
/// muss eine Unterkonfiguration auf dem Port haben und zu den Rufzeichen des
/// Modems gehören.
fn modem_plan(settings: &Settings, call: &str, w: &WinlinkSettings) -> Result<PacketPlan, String> {
    let port = PortId(w.modem.port);
    let kind = settings
        .ports
        .iter()
        .find(|p| p.id == port)
        .and_then(|p| match &p.kind {
            PortKind::ExternalModem { modem, .. } => Some(*modem),
            _ => None,
        })
        .ok_or(MSG_WL_MODEM_OFF)?;
    let entered = w.effective_call(call);
    let missing = |source: &str| {
        format!(
            "Winlink über Funkmodem: {source} ist auf Port {} nicht eingerichtet \
             (SSID in keiner Unterkonfiguration des Ports)",
            port_label(settings, port)
        )
    };
    // Kanonische Schreibweise („-0“ entfällt) wie in den Rufzeichen des Modems.
    let parsed = Callsign::parse(&entered).map_err(|_| missing(&entered))?;
    let source = parsed.to_string();
    // Die Unterkonfiguration des Ports, deren Vorrat die SSID enthält (die
    // Engine prüft nur deren Vorrat); Vorrang wie `mail_profile_for_port`.
    let profile = settings
        .call_entry(&source)
        .and_then(|e| {
            e.profiles
                .iter()
                .filter(|p| p.has_port(port) && p.ssids.contains(&parsed.ssid))
                .min_by_key(|p| (p.id != settings.station.default_profile, p.id))
        })
        .map(|p| p.id)
        .or_else(|| settings.mail_profile_for_port(&source, port).ok())
        .ok_or_else(|| missing(&source))?;
    let at = settings
        .ext_modem_calls(port)
        .iter()
        .position(|c| *c == source)
        .ok_or_else(|| missing(&source))?;
    // VARA meldet nur die ersten Rufzeichen an (`MYCALL`).
    if matches!(kind, ExtModemType::VaraHf | ExtModemType::VaraFm) && at >= VARA_CALLS_MAX {
        return Err(format!(
            "Winlink über Funkmodem: {source} ist auf Port {} nicht eingerichtet \
             (das Modem meldet nur die ersten {VARA_CALLS_MAX} Rufzeichen des Ports an)",
            port_label(settings, port)
        ));
    }
    Ok(PacketPlan {
        modem: true,
        port,
        profile,
        route: parse_route("", &w.modem.gateway)?,
        wait: modem_wait(kind),
        source,
    })
}

/// Ein Winlink-Abgleich (verbinden → Postausgang senden → Posteingang
/// holen → trennen) über `route` (ohne: bevorzugter Weg, siehe
/// [`choose_route`]), blockierend. `Err` = nicht versucht (aus, kein
/// Passwort, läuft schon, Einspielen, Port belegt, Rufzeichen auf dem Port
/// nicht eingerichtet); Fehler unterwegs stehen im Bericht. Meldet `mail`
/// zu Beginn und am Ende.
pub fn sync_once(
    ctx: &WlCtx<'_>,
    route: Option<WinlinkRoute>,
    now_ms: i64,
) -> Result<WinlinkReport, String> {
    let (call, w) = winlink_of(ctx.settings, ctx.call)?;
    let route = choose_route(&w, route).map_err(|e| ctx.refuse(&call, e))?;
    let pw = match password(&call, ctx.creds) {
        Ok(Some(p)) => p,
        Ok(None) => return Err(ctx.refuse(&call, MSG_WL_NO_PASSWORD.into())),
        Err(e) => return Err(ctx.refuse(&call, e)),
    };
    let plan = match route {
        WinlinkRoute::Telnet => None,
        WinlinkRoute::Packet => {
            Some(packet_plan(ctx.settings, &call, &w).map_err(|e| ctx.refuse(&call, e))?)
        }
        WinlinkRoute::Modem => {
            Some(modem_plan(ctx.settings, &call, &w).map_err(|e| ctx.refuse(&call, e))?)
        }
    };
    let report = {
        let guard = ctx.shared.begin(&call, ctx.restoring)?;
        // Über Funk: Rufzeichen und Port belegen (nie zugleich mit dem
        // PR-Box-Abruf über Funk, kein zweiter Verbindungsaufbau).
        let _claim = match &plan {
            None => None,
            Some(p) => match ctx.radio.claim(&p.source, p.port, p.user()) {
                Ok(c) => Some(c),
                Err(other) => {
                    drop(guard);
                    let why = radio_busy_text(ctx.settings, &p.source, p.port, other);
                    return Err(ctx.refuse(&call, why));
                }
            },
        };
        let abort = ctx.shared.fresh_abort(&call);
        {
            let mut g = ctx.shared.lock();
            let c = g.calls.entry(call.clone()).or_default();
            *c.last_ms_mut(route) = Some(now_ms);
            c.note = None;
            c.current = Some(route);
            c.session = None;
        }
        (ctx.emit)(ctx.status(&call));
        let started = Instant::now();
        let wl_call = w.effective_call(&call);
        let creds = B2fCredentials {
            call: wl_call.clone(),
            password: pw,
        };
        let mut rep = match &plan {
            None => {
                tracing::info!(
                    target: TARGET_APP,
                    "Winlink {call}: Abgleich als {wl_call} über {}:{}",
                    w.host.trim(),
                    w.port
                );
                match telnet::connect_cms(w.host.trim(), w.port, &wl_call, CONNECT_TIMEOUT) {
                    Ok(mut link) => wl_sync::sync(ctx.store, &call, &creds, &mut link),
                    Err(e) => WlSyncReport {
                        error: Some(wl_sync::error_text(&e)),
                        ..WlSyncReport::default()
                    },
                }
            }
            Some(p) => {
                // Den Weg (Digis, Knoten) gibt es nur bei Packet.
                let via = if p.modem {
                    String::new()
                } else {
                    format!(", Weg „{}“", w.packet.via.trim())
                };
                tracing::info!(
                    target: TARGET_APP,
                    "Winlink {call}: Abgleich als {wl_call} über {} {} (Port {}{via})",
                    p.via_name(),
                    p.route.target(),
                    port_label(ctx.settings, p.port)
                );
                let on_session = |id: u64| {
                    ctx.shared
                        .lock()
                        .calls
                        .entry(call.clone())
                        .or_default()
                        .session = Some(id);
                    (ctx.emit)(ctx.status(&call));
                };
                match ctx.gateway.connect(
                    p.port,
                    p.profile,
                    &p.route,
                    p.local(),
                    &abort,
                    &on_session,
                ) {
                    Ok(mut link) => {
                        wl_sync::sync_with(ctx.store, &call, &creds, link.as_mut(), &p.params())
                    }
                    Err(e) => WlSyncReport {
                        error: Some(e.to_string()),
                        ..WlSyncReport::default()
                    },
                }
            }
        };
        // Abbruch von Hand (nur über Funk wirksam): als solcher melden,
        // nicht als Leitungsfehler (`PacketByteLink` meldet ihn als
        // `LinkError::Io`). Über Telnet bleibt der echte Fehler stehen.
        if plan.is_some() && rep.error.is_some() && abort.load(Ordering::SeqCst) {
            rep.error = Some(MSG_WL_ABORTED.into());
        }
        log_session(&call, &rep);
        let report = WinlinkReport::from_sync(&rep, started);
        {
            let mut g = ctx.shared.lock();
            let c = g.calls.entry(call.clone()).or_default();
            c.current = None;
            c.session = None;
            if report.error.is_none() {
                c.active = Some(route);
            }
            match route {
                WinlinkRoute::Telnet => c.telnet_error = report.error.clone(),
                WinlinkRoute::Packet => c.packet_error = report.error.clone(),
                WinlinkRoute::Modem => c.modem_error = report.error.clone(),
            }
            c.last_report = Some(report.clone());
        }
        drop(guard);
        report
    };
    (ctx.emit)(ctx.status(&call));
    Ok(report)
}

/// Verbindungsverlauf (Steuerzeilen; `;PR:`-Wert und Passwort sind in
/// `sync` schon unkenntlich) und Ergebnis in die Diagnose.
fn log_session(call: &str, rep: &WlSyncReport) {
    for line in &rep.log {
        tracing::debug!(target: TARGET_APP, "Winlink {call}: {line}");
    }
    tracing::info!(
        target: TARGET_APP,
        sent = rep.sent,
        received = rep.received,
        rejected = rep.rejected,
        tx = rep.bytes.0,
        rx = rep.bytes.1,
        error = rep.error.as_deref().unwrap_or(""),
        "Winlink-Abgleich beendet ({call})"
    );
}

/// „Konto prüfen“ über Telnet: anmelden ohne Nachrichtenaustausch.
pub fn check_in(settings: &Settings, call: &str, creds: &dyn Credentials) -> Result<(), String> {
    let (call, w) = winlink_of(settings, call)?;
    if w.host.trim().is_empty() || w.port == 0 {
        return Err(MSG_WL_NO_HOST.into());
    }
    let pw = password(&call, creds)?.ok_or(MSG_WL_NO_PASSWORD)?;
    let wl_call = w.effective_call(&call);
    let creds = B2fCredentials {
        call: wl_call.clone(),
        password: pw,
    };
    let mut link = telnet::connect_cms(w.host.trim(), w.port, &wl_call, CONNECT_TIMEOUT)
        .map_err(|e| wl_sync::error_text(&e))?;
    let r = wl_sync::check_account(&creds, &mut link).map_err(|e| wl_sync::error_text(&e));
    match &r {
        Ok(()) => tracing::info!(target: TARGET_APP, "Winlink {call}: Konto {wl_call} geprüft"),
        Err(e) => tracing::warn!(target: TARGET_APP, "Winlink {call}: Konto prüfen: {e}"),
    }
    r
}

/// Weg für „Konto prüfen“: wie beim Abgleich, aber auch vor dem
/// Einschalten („Winlink nutzen“). Der Weg selbst muss eingeschaltet sein
/// („Telnet nutzen“, „Packet nutzen“ bzw. „Funkmodem nutzen“, wie die Knöpfe
/// der Oberfläche).
/// Die Kopplung an die Notfallfunktionen gilt nach dem Übersteuern
/// (`Settings::winlink_effective`): geschlossen → `MSG_WL_OFF`, bevor
/// irgendeine Verbindung aufgebaut wird.
fn check_route_of(
    settings: &Settings,
    w: &WinlinkSettings,
    route: Option<WinlinkRoute>,
) -> Result<WinlinkRoute, String> {
    let mut on = w.clone();
    on.enabled = true;
    choose_route(&settings.winlink_effective(&on), route)
}

/// „Konto prüfen“ über `route` (ohne: bevorzugter Weg). Prüft auch vor
/// dem Einschalten („Winlink nutzen“), solange der Weg eingerichtet und
/// eingeschaltet ist. Über Funk wie ein Abgleich: dieselbe Sperre (kein
/// Prüfen, während ein Abgleich desselben Rufzeichens oder Einspielen
/// läuft), Rufzeichen und Port belegt, Stand „läuft“ samt Sitzung (Tab)
/// gemeldet; „Abbrechen“ trennt. Über Telnet unverändert ohne Sperre.
pub fn check_via(ctx: &WlCtx<'_>, route: Option<WinlinkRoute>) -> Result<(), String> {
    let settings = ctx.settings;
    let (call, w) = winlink_of(settings, ctx.call)?;
    let route = check_route_of(settings, &w, route)?;
    let p = match route {
        WinlinkRoute::Telnet => return check_in(settings, &call, ctx.creds),
        WinlinkRoute::Packet => packet_plan(settings, &call, &w)?,
        WinlinkRoute::Modem => modem_plan(settings, &call, &w)?,
    };
    let pw = password(&call, ctx.creds)?.ok_or(MSG_WL_NO_PASSWORD)?;
    let r = {
        let guard = ctx.shared.begin(&call, ctx.restoring)?;
        let _claim = ctx
            .radio
            .claim(&p.source, p.port, p.user())
            .map_err(|other| radio_busy_text(settings, &p.source, p.port, other))?;
        let abort = ctx.shared.fresh_abort(&call);
        {
            let mut g = ctx.shared.lock();
            let c = g.calls.entry(call.clone()).or_default();
            c.current = Some(route);
            c.session = None;
            c.checking = true;
        }
        (ctx.emit)(ctx.status(&call));
        let creds = B2fCredentials {
            call: p.source.clone(),
            password: pw,
        };
        let aborted = || {
            abort
                .load(Ordering::SeqCst)
                .then(|| MSG_WL_ABORTED.to_string())
        };
        let on_session = |id: u64| {
            ctx.shared
                .lock()
                .calls
                .entry(call.clone())
                .or_default()
                .session = Some(id);
            (ctx.emit)(ctx.status(&call));
        };
        let r =
            match ctx
                .gateway
                .connect(p.port, p.profile, &p.route, p.local(), &abort, &on_session)
            {
                Ok(mut link) => wl_sync::check_account_with(&creds, link.as_mut(), p.wait)
                    .map_err(|e| aborted().unwrap_or_else(|| wl_sync::error_text(&e))),
                Err(e) => Err(aborted().unwrap_or_else(|| e.to_string())),
            };
        // Ergebnis merken; Sperre lösen (setzt „läuft“, Weg, Sitzung und
        // „prüft“ zurück), dann melden.
        ctx.shared
            .lock()
            .calls
            .entry(call.clone())
            .or_default()
            .last_check = Some(WinlinkCheckResult {
            error: r.as_ref().err().cloned(),
            finished_ms: now_ms(),
        });
        drop(guard);
        r
    };
    (ctx.emit)(ctx.status(&call));
    match &r {
        Ok(()) => tracing::info!(
            target: TARGET_APP,
            "Winlink {call}: Konto {} über {} {} geprüft",
            p.source,
            p.via_name(),
            p.route.target()
        ),
        Err(e) => {
            tracing::warn!(
                target: TARGET_APP,
                "Winlink {call}: Konto prüfen über {}: {e}",
                p.via_name()
            )
        }
    }
    r
}

// ------------------------------------------------------------ Postausgang

/// Anhänge zusammen höchstens [`MAX_MESSAGE`] (technische Obergrenze einer
/// B2F-Nachricht; die Winlink-Grenze ist nur ein Hinweis beim Schreiben).
fn check_attach_size(total: u64) -> Result<(), String> {
    if total > MAX_MESSAGE as u64 {
        return Err(format!(
            "Anhänge zu groß ({} KB, höchstens {} KB)",
            total.div_ceil(1024),
            MAX_MESSAGE / 1024
        ));
    }
    Ok(())
}

/// Empfänger aufteilen (Komma/Semikolon), leere weglassen.
fn split_addrs(list: &[String]) -> Vec<String> {
    list.iter()
        .flat_map(|a| a.split([',', ';']))
        .map(|a| a.trim().to_string())
        .filter(|a| !a.is_empty())
        .collect()
}

/// Neue Nachricht in den Winlink-Postausgang von `call`: Empfänger prüfen,
/// MIME bauen (Anhänge wie beim PR-Box-Postausgang), `Mid` vergeben.
#[allow(clippy::too_many_arguments)]
pub fn queue_in(
    settings: &Settings,
    store: &Store,
    call: &str,
    to: &[String],
    cc: &[String],
    subject: &str,
    body: &str,
    files: &[(String, Vec<u8>)],
) -> Result<i64, String> {
    let (call, w) = winlink_of(settings, call)?;
    if !w.enabled {
        return Err(MSG_WL_OFF.into());
    }
    let (to, cc) = (split_addrs(to), split_addrs(cc));
    if to.is_empty() && cc.is_empty() {
        return Err(MSG_NO_RECIPIENT.into());
    }
    let invalid: Vec<&str> = to
        .iter()
        .chain(&cc)
        .filter(|a| a.chars().any(char::is_control) || !address::validate(a))
        .map(String::as_str)
        .collect();
    if !invalid.is_empty() {
        return Err(format!("Ungültige Winlink-Adresse: {}", invalid.join(", ")));
    }
    let subject = subject.trim();
    if subject.is_empty() {
        return Err("Betreff fehlt".into());
    }
    if subject.chars().count() > SUBJECT_MAX {
        return Err(format!("Betreff zu lang (höchstens {SUBJECT_MAX} Zeichen)"));
    }
    if subject.chars().any(char::is_control) {
        return Err("Betreff darf keine Steuerzeichen enthalten".into());
    }
    if body.len() > BODY_MAX {
        return Err("Text zu lang (höchstens 1 MB)".into());
    }
    check_attach_size(files.iter().map(|(_, d)| d.len() as u64).sum())?;
    let (mime_headers, mime_body) = if files.is_empty() {
        (
            "MIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8\n\
             Content-Transfer-Encoding: 8bit"
                .to_string(),
            body.to_string(),
        )
    } else {
        mime_mail(body, MailCharset::Utf8, files)
    };
    let mut raw = format!("From: {}\nTo: {}\n", w.effective_call(&call), to.join(", "));
    if !cc.is_empty() {
        raw.push_str(&format!("Cc: {}\n", cc.join(", ")));
    }
    raw.push_str(&format!(
        "Subject: {subject}\nDate: {}\n{mime_headers}\n\n{mime_body}",
        chrono::Utc::now().to_rfc2822()
    ));
    let shown = if to.is_empty() { &cc } else { &to };
    store
        .winlink_of(&call)
        .queue_mime(&shown.join(", "), subject, raw.as_bytes(), &new_mid())
}

/// Winlink-Zeile nur lokal löschen (nie in der Box vormerken); der
/// Postausgang nicht, solange der Winlink-Abgleich dieses Rufzeichens läuft.
pub fn delete_local(shared: &WinlinkShared, store: &Store, m: &MailMessage) -> Result<(), String> {
    // Sperre halten: kein Abgleich kann währenddessen beginnen.
    let g = shared.lock();
    if m.folder == hamterm_app::store::mail::MailFolder::Outbox
        && g.calls.get(&base(&m.own_call)).is_some_and(|c| c.running)
    {
        return Err(MSG_OUTBOX_BUSY.into());
    }
    let deleted = store.winlink_of(&m.own_call).delete_local(m.id)?;
    drop(g);
    if deleted {
        Ok(())
    } else {
        Err(MSG_NOT_FOUND.into())
    }
}

// ------------------------------------------------------------ Läufer

/// Abgleich von `call` über `route` auf eigener Verbindung; Ereignisse an
/// die Oberfläche.
fn run_for(
    app: &AppHandle,
    call: &str,
    route: Option<WinlinkRoute>,
) -> Result<WinlinkReport, String> {
    let state = app.state::<AppState>();
    let settings = crate::mail::settings_of(&state);
    let creds = VaultCredentials(state.vault.clone());
    let emit = |s: WinlinkStatus| {
        let _ = app.emit(MAIL_EVENT, s);
    };
    let store = open_net_store(state.config_dir.as_path(), state.store_error())?;
    let gateway = EngineGateway(state.engine.clone());
    let ctx = WlCtx {
        shared: &state.mail.winlink,
        settings: &settings,
        call,
        creds: &creds,
        store: &store,
        restoring: state.restore_flag(),
        emit: &emit,
        radio: &state.mail.radio_claims,
        gateway: &gateway,
    };
    sync_once(&ctx, route, now_ms())
}

/// Vom Mail-Läufer je Runde: fällige Winlink-Abgleiche in eigenen Threads
/// starten (sie blockieren den PR-Box-Abgleich nicht). Je Rufzeichen
/// höchstens ein Weg je Runde: Telnet vor Packet vor Funkmodem.
pub fn start_due(app: &AppHandle, settings: &Settings) {
    let state = app.state::<AppState>();
    if state.restore_flag().load(Ordering::SeqCst) {
        return;
    }
    let creds = VaultCredentials(state.vault.clone());
    let has_pw = |c: &str| matches!(password(c, &creds), Ok(Some(_)));
    let now = now_ms();
    let due = state.mail.winlink.claim_round(now, settings, &has_pw);
    for (call, route) in due {
        let app = app.clone();
        let name = format!("winlink-{call}");
        if let Err(e) = std::thread::Builder::new().name(name).spawn(move || {
            if let Err(e) = run_for(&app, &call, Some(route)) {
                tracing::debug!(target: TARGET_APP, "Winlink {call} im Intervall: {e}");
            }
        }) {
            tracing::error!(target: TARGET_APP, "Winlink-Abgleich nicht gestartet: {e}");
        }
    }
}

// ------------------------------------------------------------ Befehle

async fn blocking<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppHandle) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(move || f(&app))
        .await
        .map_err(|e| format!("Winlink-Zugriff abgebrochen: {e}"))?
}

/// Stand des Winlink-Kontos von `call` als Ereignis `mail`.
pub(crate) fn emit_status(app: &AppHandle, call: &str) {
    let state = app.state::<AppState>();
    let settings = crate::mail::settings_of(&state);
    let creds = VaultCredentials(state.vault.clone());
    let guard = state
        .command_store()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let s = status_of(&state.mail.winlink, &settings, call, &creds, guard.as_ref());
    drop(guard);
    let _ = app.emit(MAIL_EVENT, s);
}

/// Abgleich von Hand über `route` (ohne: bevorzugter Weg, Rückfall auf
/// einen anderen nur, wenn der bevorzugte nicht eingerichtet ist); kehrt nach
/// dem Lauf zurück. Ergebnis als Ereignis `mail` (`account: "winlink"`);
/// `Err` nur, wenn nicht abgeglichen wurde.
#[tauri::command]
pub async fn winlink_sync_now(
    app: AppHandle,
    call: String,
    route: Option<WinlinkRoute>,
) -> Result<(), String> {
    blocking(app, move |app| run_for(app, &call, route).map(|_| ())).await
}

/// „Konto prüfen“ (Anmeldung ohne Nachrichtenaustausch) über `route`.
#[tauri::command]
pub async fn winlink_check(
    app: AppHandle,
    call: String,
    route: Option<WinlinkRoute>,
) -> Result<(), String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = crate::mail::settings_of(&state);
        let creds = VaultCredentials(state.vault.clone());
        // Telnet wie bisher ohne Datenbank und Sperre.
        let (own, w) = winlink_of(&settings, &call)?;
        if check_route_of(&settings, &w, route)? == WinlinkRoute::Telnet {
            return check_in(&settings, &own, &creds);
        }
        let gateway = EngineGateway(state.engine.clone());
        let emit = |s: WinlinkStatus| {
            let _ = app.emit(MAIL_EVENT, s);
        };
        let store = open_net_store(state.config_dir.as_path(), state.store_error())?;
        let ctx = WlCtx {
            shared: &state.mail.winlink,
            settings: &settings,
            call: &call,
            creds: &creds,
            store: &store,
            restoring: state.restore_flag(),
            emit: &emit,
            radio: &state.mail.radio_claims,
            gateway: &gateway,
        };
        check_via(&ctx, route)
    })
    .await
}

/// „Abbrechen“ des Winlink-Abgleichs von `call` über Funk (Verbindung
/// wird getrennt, nicht Gesendetes bleibt im Postausgang).
#[tauri::command]
pub fn winlink_abort(state: State<'_, AppState>, call: String) -> Result<(), String> {
    let call = mail_call_in(&crate::mail::settings_of(&state), &call)?;
    winlink_abort_in(&state.mail.winlink, &call);
    Ok(())
}

/// Winlink-Passwort setzen; `None` oder leer entfernt es.
#[tauri::command]
pub async fn winlink_set_password(
    app: AppHandle,
    call: String,
    password: Option<String>,
) -> Result<(), String> {
    let password = password.map(Zeroizing::new);
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&crate::mail::settings_of(&state), &call)?;
        let value = password
            .as_ref()
            .map(|p| p.as_str())
            .filter(|p| !p.is_empty());
        lock_vault(&state.vault)?.set(&call, SecretKind::Winlink, value)?;
        emit_status(app, &call);
        Ok(())
    })
    .await
}

/// Ob ein Winlink-Passwort hinterlegt ist.
#[tauri::command]
pub async fn winlink_has_password(app: AppHandle, call: String) -> Result<bool, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let call = mail_call_in(&crate::mail::settings_of(&state), &call)?;
        let has = lock_vault(&state.vault)?
            .get(&call, SecretKind::Winlink)?
            .is_some_and(|p| !p.is_empty());
        Ok(has)
    })
    .await
}

/// Stand des Winlink-Kontos (wie das Ereignis `mail` mit `account: "winlink"`).
#[tauri::command]
pub async fn winlink_status(app: AppHandle, call: String) -> Result<WinlinkStatus, String> {
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let settings = crate::mail::settings_of(&state);
        let call = mail_call_in(&settings, &call)?;
        let creds = VaultCredentials(state.vault.clone());
        let guard = state
            .command_store()
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Ok(status_of(
            &state.mail.winlink,
            &settings,
            &call,
            &creds,
            guard.as_ref(),
        ))
    })
    .await
}

/// Neue Nachricht in den Winlink-Postausgang; liefert die Kennung. Stößt
/// keinen Abgleich an (von Hand oder im Intervall).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn winlink_queue(
    app: AppHandle,
    state: State<'_, AppState>,
    call: String,
    to: Vec<String>,
    cc: Vec<String>,
    subject: String,
    body: String,
    files: Vec<String>,
) -> Result<i64, String> {
    let settings = crate::mail::settings_of(&state);
    blocking(app, move |app| {
        let state = app.state::<AppState>();
        let info = files_info(&files)?;
        check_attach_size(info.iter().map(|f| f.size).sum())?;
        let data = info
            .into_iter()
            .map(|f| {
                let d = std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.path))?;
                Ok((f.name, d))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let id = crate::commands::with_db(state.command_store(), state.store_error(), |s| {
            queue_in(&settings, s, &call, &to, &cc, &subject, &body, &data)
        })?;
        emit_status(app, &call);
        Ok(id)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;

    use hamterm_app::mail::winlink::cmssim::CmsSim;
    use hamterm_app::mail::winlink::message::{from_mime, WlMessage};
    use hamterm_app::settings::Settings;
    use hamterm_app::store::mail::{MailAccount, MailFolder};
    use hamterm_app::store::Store;
    use hamterm_app::vault::SecretKind;
    use hamterm_app::Credentials;
    use zeroize::Zeroizing;

    use super::*;

    const PW: &str = "Winlink-Geheim-17";

    /// Tresor-Attrappe: Winlink-Passwort für OE2WAO.
    struct WlCreds(Option<&'static str>);

    impl Credentials for WlCreds {
        fn secret(
            &self,
            call: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(kind, SecretKind::Winlink);
            assert_eq!(call, "OE2WAO");
            Ok(self.0.map(|s| Zeroizing::new(s.to_string())))
        }
    }

    /// Notfallfunktionen freigeben (Winlink ist daran gekoppelt).
    fn allow_winlink(s: &mut Settings) {
        s.advanced.emergency.enabled = true;
        s.advanced.emergency.legal_ack_at = Some(1);
    }

    fn settings(port: u16) -> Settings {
        let mut s = Settings::default();
        allow_winlink(&mut s);
        s.set_single_call("OE2WAO-1", 0);
        let w = &mut s.calls[0].winlink;
        w.enabled = true;
        w.host = "127.0.0.1".into();
        w.port = port;
        s
    }

    fn store() -> (tempfile::TempDir, Store) {
        let d = tempfile::tempdir().unwrap();
        let s = Store::open(&d.path().join("hamterm.db")).unwrap();
        (d, s)
    }

    fn incoming(mid: &str) -> WlMessage {
        WlMessage {
            mid: mid.into(),
            date_ms: 1_764_999_960_000,
            msg_type: "Private".into(),
            from: "OE1ABC".into(),
            to: vec!["OE2WAO".into()],
            cc: vec![],
            subject: "Grüße aus Wien".into(),
            mbo: "OE1ABC".into(),
            body: b"Hallo Mike\r\n".to_vec(),
            files: vec![],
        }
    }

    struct Run {
        result: Result<WinlinkReport, String>,
        events: Vec<WinlinkStatus>,
    }

    fn run(
        shared: &WinlinkShared,
        settings: &Settings,
        creds: &dyn Credentials,
        store: &Store,
    ) -> Run {
        let events = Mutex::new(Vec::new());
        let emit = |s: WinlinkStatus| events.lock().unwrap().push(s);
        let restoring = AtomicBool::new(false);
        let ctx = WlCtx {
            shared,
            settings,
            call: "oe2wao-1",
            creds,
            store,
            restoring: &restoring,
            emit: &emit,
            radio: &crate::mail::RadioClaims::default(),
            gateway: &NoGateway,
        };
        let result = sync_once(&ctx, None, chrono::Utc::now().timestamp_millis());
        Run {
            result,
            events: events.into_inner().unwrap(),
        }
    }

    #[test]
    fn winlink_sync_now_against_sim_emits_report() {
        let (sim, port) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        sim.deliver("OE2WAO", incoming("INCOMING0001"));
        let (_d, store) = store();
        let settings = settings(port);
        let id = queue_in(
            &settings,
            &store,
            "OE2WAO",
            &["OE1ABC".into()],
            &[],
            "Erste Winlink-Mail",
            "Text\n",
            &[],
        )
        .unwrap();
        let shared = WinlinkShared::default();
        let r = run(&shared, &settings, &WlCreds(Some(PW)), &store);
        let rep = r.result.unwrap();
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!((rep.sent, rep.received, rep.rejected), (1, 1, 0));
        assert!(rep.tx_bytes > 0 && rep.rx_bytes > 0);
        // Ereignisse: Beginn (läuft) und Ende (Bericht, Zähler).
        let first = r.events.first().unwrap();
        assert!(first.running && first.last_report.is_none());
        let last = r.events.last().unwrap();
        assert!(!last.running);
        assert_eq!(last.call, "OE2WAO");
        assert_eq!(last.last_report.as_ref(), Some(&rep));
        assert!(last.last_ok_ms.is_some());
        assert_eq!((last.counts.inbox_unread, last.counts.outbox), (1, 0));
        let json = serde_json::to_value(last).unwrap();
        assert_eq!(json["account"], "winlink");
        assert_eq!(json["last_report"]["received"], 1);
        // Gesendet beim CMS, Mail im Gesendet-Ordner, Eingang im Posteingang.
        let got = sim.received("OE2WAO");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].to, vec!["OE1ABC".to_string()]);
        assert_eq!(got[0].subject, "Erste Winlink-Mail");
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().folder,
            MailFolder::Sent
        );
        let inbox = store
            .winlink_of("OE2WAO")
            .list(MailFolder::Inbox, "", 10)
            .unwrap();
        assert_eq!(inbox.len(), 1);
        assert_eq!(inbox[0].account, MailAccount::Winlink);
        // PR-Box sieht davon nichts.
        assert!(store
            .mail_of("OE2WAO")
            .list(MailFolder::Inbox, "", "", 10)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn second_sync_of_same_call_refused_while_running() {
        let (_sim, port) = CmsSim::start();
        let (_d, store) = store();
        let settings = settings(port);
        let shared = WinlinkShared::default();
        let restoring = AtomicBool::new(false);
        let guard = shared.begin("OE2WAO", &restoring).unwrap();
        assert!(shared.is_running("oe2wao-3") && shared.any_running());
        let r = run(&shared, &settings, &WlCreds(Some(PW)), &store);
        assert_eq!(r.result.unwrap_err(), MSG_WL_RUNNING);
        // Anderes Rufzeichen ist frei.
        assert!(!shared.is_running("OE2XKL"));
        let other = shared.begin("OE2XKL", &restoring).unwrap();
        assert!(shared.is_running("OE2XKL"));
        drop(other);
        assert!(shared.is_running("OE2WAO"));
        drop(guard);
        assert!(!shared.any_running());
        // Einspielen läuft: kein Abgleich, Sperre bleibt frei.
        restoring.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(shared.begin("OE2WAO", &restoring).is_err());
        assert!(!shared.any_running());
    }

    #[test]
    fn sync_refused_when_off_or_without_password() {
        let (_d, store) = store();
        let shared = WinlinkShared::default();
        let mut s = settings(1);
        s.calls[0].winlink.enabled = false;
        let r = run(&shared, &s, &WlCreds(Some(PW)), &store);
        assert_eq!(r.result.unwrap_err(), MSG_WL_OFF);
        let s = settings(1);
        let r = run(&shared, &s, &WlCreds(None), &store);
        assert_eq!(r.result.unwrap_err(), MSG_WL_NO_PASSWORD);
        // Hinweis als Ereignis.
        assert_eq!(
            r.events.last().unwrap().note.as_deref(),
            Some(MSG_WL_NO_PASSWORD)
        );
        assert!(!shared.any_running());
    }

    #[test]
    fn connect_error_lands_in_report() {
        // Freier Port ohne Server: Verbindungsfehler steht im Bericht.
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let (_d, store) = store();
        let shared = WinlinkShared::default();
        let r = run(&shared, &settings(port), &WlCreds(Some(PW)), &store);
        let rep = r.result.unwrap();
        assert!(
            rep.error.as_deref().unwrap_or("").contains("127.0.0.1"),
            "{rep:?}"
        );
        assert_eq!(r.events.last().unwrap().last_ok_ms, None);
    }

    /// „Abbrechen“ wirkt nur über Packet: Ein Fehler über Telnet bleibt
    /// der echte Fehler, auch wenn währenddessen abgebrochen wurde.
    #[test]
    fn telnet_error_not_reported_as_abort() {
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let (_d, store) = store();
        let shared = WinlinkShared::default();
        let settings = settings(port);
        let restoring = AtomicBool::new(false);
        // Abbruch, sobald der Lauf begonnen hat (erstes Ereignis).
        let emit = |_: WinlinkStatus| winlink_abort_in(&shared, "OE2WAO");
        let ctx = WlCtx {
            shared: &shared,
            settings: &settings,
            call: "OE2WAO",
            creds: &WlCreds(Some(PW)),
            store: &store,
            restoring: &restoring,
            emit: &emit,
            radio: &crate::mail::RadioClaims::default(),
            gateway: &NoGateway,
        };
        let rep = sync_once(&ctx, Some(WinlinkRoute::Telnet), now_ms()).unwrap();
        let err = rep.error.unwrap_or_default();
        assert_ne!(err, MSG_WL_ABORTED);
        assert!(err.contains("127.0.0.1"), "{err}");
    }

    #[test]
    fn wrong_password_is_login_rejected() {
        let (sim, port) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let (_d, store) = store();
        let shared = WinlinkShared::default();
        let r = run(&shared, &settings(port), &WlCreds(Some("falsch")), &store);
        assert_eq!(
            r.result.unwrap().error.as_deref(),
            Some("Winlink-Anmeldung abgelehnt")
        );
        // Konto prüfen: richtig und falsch.
        assert_eq!(
            check_in(&settings(port), "OE2WAO", &WlCreds(Some(PW))),
            Ok(())
        );
        assert_eq!(
            check_in(&settings(port), "OE2WAO", &WlCreds(Some("falsch"))),
            Err("Winlink-Anmeldung abgelehnt".to_string())
        );
        assert_eq!(
            check_in(&settings(port), "OE2WAO", &WlCreds(None)),
            Err(MSG_WL_NO_PASSWORD.to_string())
        );
    }

    /// Wie `diagnostics::testing::keep_callsites_enabled` in hamterm-app: ohne
    /// zweiten Subscriber schaltet ein paralleler Test Meldestellen für alle ab.
    fn keep_callsites_enabled() {
        static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
        KEEP.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    }

    #[test]
    fn diagnostic_log_hides_login_response() {
        use hamterm_app::diagnostics::{logfile::subscriber, LogLevel};
        #[derive(Clone, Default)]
        struct Cap(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Cap {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let cap = Cap::default();
        let (sub, _ctl) = subscriber(cap.clone(), LogLevel::Debug);
        keep_callsites_enabled();
        let _g = tracing::subscriber::set_default(sub);
        let (sim, port) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        sim.deliver("OE2WAO", incoming("INCOMING0002"));
        let (_d, store) = store();
        let shared = WinlinkShared::default();
        let r = run(&shared, &settings(port), &WlCreds(Some(PW)), &store);
        assert_eq!(r.result.unwrap().error, None);
        let log = String::from_utf8_lossy(&cap.0.lock().unwrap()).into_owned();
        // Verbindungsverlauf steht drin (Steuerzeilen, SID, Herausforderung) …
        assert!(log.contains("Winlink OE2WAO: < ;PQ:"), "{log}");
        assert!(log.contains("> [hamterm-"), "{log}");
        assert!(log.contains("Winlink-Abgleich beendet"), "{log}");
        // … aber weder Passwort noch Antwort auf die Herausforderung.
        assert!(!log.contains(PW), "{log}");
        for l in log.lines().filter(|l| l.contains(";PR:")) {
            assert!(l.trim_end().ends_with(";PR: ***"), "{l}");
        }
        assert!(log.lines().any(|l| l.contains(";PR: ***")), "{log}");
        // Verlauf auf Stufe Debug, Ergebnis auf Info.
        assert!(
            log.lines()
                .filter(|l| l.contains("Winlink OE2WAO: < ;PQ:"))
                .all(|l| l.contains(" DEBUG ")),
            "{log}"
        );
        assert!(
            log.lines()
                .any(|l| l.contains(" INFO ") && l.contains("Winlink-Abgleich beendet")),
            "{log}"
        );
    }

    #[test]
    fn queue_validates_addresses_and_builds_mime() {
        let (_d, store) = store();
        let settings = settings(1);
        let q = |to: &[&str], cc: &[&str], subject: &str| {
            queue_in(
                &settings,
                &store,
                "OE2WAO",
                &to.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                &cc.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                subject,
                "Text",
                &[],
            )
        };
        let e = q(
            &["OE1ABC", "kein adresse", "x@"],
            &["ok@example.at", "@@"],
            "Hallo",
        )
        .unwrap_err();
        assert!(
            e.contains("kein adresse") && e.contains("x@") && e.contains("@@"),
            "{e}"
        );
        assert!(!e.contains("OE1ABC") && !e.contains("ok@example.at"), "{e}");
        assert_eq!(q(&[], &[], "Hallo").unwrap_err(), MSG_NO_RECIPIENT);
        assert!(q(&["OE1ABC"], &[], "").is_err());
        assert!(q(&["OE1ABC"], &[], &"x".repeat(129)).is_err());
        for bad in ["a\nb", "a\tb", "a\u{7}b"] {
            assert_eq!(
                q(&["OE1ABC"], &[], bad).unwrap_err(),
                "Betreff darf keine Steuerzeichen enthalten"
            );
        }
        // Anhänge über der Grenze: ein gemeinsamer Text.
        let e = check_attach_size(MAX_MESSAGE as u64 + 1).unwrap_err();
        assert!(e.starts_with("Anhänge zu groß"), "{e}");
        assert!(check_attach_size(MAX_MESSAGE as u64).is_ok());
        assert!(store
            .winlink_of("OE2WAO")
            .list(MailFolder::Outbox, "", 10)
            .unwrap()
            .is_empty());
        // Gültig, mit Anhang.
        let files = vec![("bild.jpg".to_string(), vec![0xffu8, 0xd8, 0xff, 1, 2, 3])];
        let id = queue_in(
            &settings,
            &store,
            "oe2wao-1",
            &["OE1ABC@winlink.org".into(), "x@y.at".into()],
            &["LA5NTA".into()],
            "Grüße",
            "Hallo Ö\n",
            &files,
        )
        .unwrap();
        let m = store.mail_get(id).unwrap().unwrap();
        assert_eq!(m.account, MailAccount::Winlink);
        assert_eq!(m.folder, MailFolder::Outbox);
        assert_eq!(m.to_addr, "OE1ABC@winlink.org, x@y.at");
        assert_eq!(m.remote_id.len(), 12);
        let raw = store.mail_raw(id).unwrap().unwrap();
        let wl = from_mime(&raw, "OE2WAO", &m.remote_id, 0).unwrap();
        assert_eq!(wl.to, vec!["OE1ABC".to_string(), "SMTP:x@y.at".to_string()]);
        assert_eq!(wl.cc, vec!["LA5NTA".to_string()]);
        assert_eq!(wl.subject, "Grüße");
        assert_eq!(String::from_utf8_lossy(&wl.body), "Hallo Ö\r\n");
        assert_eq!(wl.files.len(), 1);
        assert_eq!(wl.files[0].data, files[0].1);
        assert!(wl.date_ms > 0);
        // Winlink aus: nicht wählbar.
        let mut off = settings.clone();
        off.calls[0].winlink.enabled = false;
        assert_eq!(
            queue_in(
                &off,
                &store,
                "OE2WAO",
                &["OE1ABC".into()],
                &[],
                "x",
                "y",
                &[]
            )
            .unwrap_err(),
            MSG_WL_OFF
        );
        // Unbekanntes Rufzeichen.
        assert!(queue_in(
            &settings,
            &store,
            "OE9ZZZ",
            &["OE1ABC".into()],
            &[],
            "x",
            "y",
            &[]
        )
        .is_err());
    }

    impl WinlinkShared {
        fn claim_due(
            &self,
            now_ms: i64,
            s: &Settings,
            has_password: &dyn Fn(&str) -> bool,
        ) -> Vec<String> {
            self.claim_due_via(WinlinkRoute::Telnet, now_ms, s, has_password, &[])
        }

        fn claim_due_packet(
            &self,
            now_ms: i64,
            s: &Settings,
            has_password: &dyn Fn(&str) -> bool,
            skip: &[String],
        ) -> Vec<String> {
            self.claim_due_via(WinlinkRoute::Packet, now_ms, s, has_password, skip)
        }

        /// `claim_due` mit hinterlegtem Passwort.
        fn claim_due_with(&self, now_ms: i64, s: &Settings) -> Vec<String> {
            self.claim_due(now_ms, s, &|_| true)
        }
    }

    #[test]
    fn interval_timer_uses_is_due_and_own_last_attempt() {
        let mut s = settings(1);
        let shared = WinlinkShared::default();
        let t0 = 1_000_000_000_000i64;
        shared.set_started(t0);
        // Intervall 0 (ab Werk): nie fällig.
        assert!(shared.claim_due_with(t0 + 3_600_000, &s).is_empty());
        assert_eq!(shared.next_wait(t0, &s), None);
        s.calls[0].winlink.interval_min = 15;
        // Vor der Startverzögerung nicht, danach fällig (einmal: belegt).
        assert!(shared.claim_due_with(t0 + 1_000, &s).is_empty());
        assert!(shared.next_wait(t0 + 1_000, &s).is_some());
        assert_eq!(
            shared.claim_due_with(t0 + 20_000, &s),
            vec!["OE2WAO".to_string()]
        );
        assert!(shared.claim_due_with(t0 + 21_000, &s).is_empty());
        // Nach dem Intervall wieder.
        assert!(shared
            .claim_due_with(t0 + 20_000 + 14 * 60_000, &s)
            .is_empty());
        assert_eq!(
            shared.claim_due_with(t0 + 20_000 + 15 * 60_000, &s),
            vec!["OE2WAO".to_string()]
        );
        // Ausgeschaltet: nicht.
        s.calls[0].winlink.enabled = false;
        assert!(shared.claim_due_with(t0 + 3 * 3_600_000, &s).is_empty());
        // Ohne hinterlegtes Passwort: nie fällig (kein Thread).
        s.calls[0].winlink.enabled = true;
        let later = t0 + 10 * 3_600_000;
        assert!(shared.claim_due(later, &s, &|_| false).is_empty());
        assert_eq!(
            shared.claim_due(later, &s, &|c| c == "OE2WAO"),
            vec!["OE2WAO".to_string()]
        );
    }

    #[test]
    fn delete_winlink_outbox_refused_while_its_sync_runs() {
        let (_d, store) = store();
        let settings = settings(1);
        let id = queue_in(
            &settings,
            &store,
            "OE2WAO",
            &["OE1ABC".into()],
            &[],
            "x",
            "y",
            &[],
        )
        .unwrap();
        let shared = WinlinkShared::default();
        let restoring = AtomicBool::new(false);
        let m = store.mail_get_visible(id).unwrap().unwrap();
        let g = shared.begin("OE2WAO", &restoring).unwrap();
        assert!(delete_local(&shared, &store, &m).is_err());
        drop(g);
        delete_local(&shared, &store, &m).unwrap();
        assert!(store.mail_get(id).unwrap().is_none());
        // Schon weg: „nicht gefunden“.
        assert_eq!(
            delete_local(&shared, &store, &m).unwrap_err(),
            crate::mail::MSG_NOT_FOUND
        );
    }

    // -------------------------------------------------- W2a: Packet

    use std::sync::atomic::Ordering;
    use std::sync::{mpsc, Arc};

    use hamterm_app::mail::radio::link::RadioError;
    use hamterm_app::mail::radio::route::RadioRoute;
    use hamterm_app::mail::radio::run::RadioScope;
    use hamterm_app::mail::sync::SyncReport;
    use hamterm_app::mail::winlink::cmssim::{CmsState, GatewaySim};
    use hamterm_app::mail::winlink::link::{ByteLink, LinkError};
    use hamterm_app::own_calls::ProfileId;
    use hamterm_app::settings::{PortSettings, WinlinkModem, WinlinkPacket, WinlinkRoute};
    use hamterm_transport::PortId;

    use crate::mail::{radio_once, MailShared, RadioUser, RouteState, SyncCtx};

    const GW: &str = "OE2XZR-11";

    /// OE2WAO mit Winlink nur über Packet (Port 1, Gateway direkt).
    fn packet_settings() -> Settings {
        let mut s = Settings::default();
        allow_winlink(&mut s);
        s.set_single_call("OE2WAO-1", 0);
        for p in &mut s.calls[0].profiles {
            p.ports.push(1);
        }
        let w = &mut s.calls[0].winlink;
        w.enabled = true;
        w.host.clear();
        w.port = 0;
        w.prefer = WinlinkRoute::Packet;
        w.packet = WinlinkPacket {
            enabled: true,
            port: 1,
            gateway: GW.into(),
            via: String::new(),
            interval_min: 0,
        };
        s
    }

    /// Dazu der PR-Box-Abruf über Funk auf demselben Port.
    fn with_prbox_radio(mut s: Settings) -> Settings {
        let m = &mut s.calls[0].mail;
        m.radio.box_call = "OE0BOX-8".into();
        m.radio.port = 1;
        m.radio.enabled = true;
        s
    }

    /// Leitung zum Gateway-Simulator; prüft `abort` wie `PacketByteLink`.
    struct SimLink<'a> {
        gw: GatewaySim,
        abort: &'a AtomicBool,
        /// Wird beim ersten Datenblock von hamterm (STX) einmal gerufen.
        on_block: Option<Arc<dyn Fn() + Send + Sync>>,
        closed: Arc<AtomicBool>,
    }

    impl ByteLink for SimLink<'_> {
        fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
            if data.contains(&0x02) {
                if let Some(f) = self.on_block.take() {
                    f();
                }
            }
            if self.abort.load(Ordering::SeqCst) {
                return Err(LinkError::Io("Abgebrochen".into()));
            }
            self.gw.send(data)
        }

        fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
            let end = Instant::now() + wait;
            loop {
                if self.abort.load(Ordering::SeqCst) {
                    return Err(LinkError::Io("Abgebrochen".into()));
                }
                let left = end.saturating_duration_since(Instant::now());
                let slice = left.min(Duration::from_millis(50));
                if let Some(d) = self.gw.recv(slice)? {
                    return Ok(Some(d));
                }
                if left <= slice {
                    return Ok(None);
                }
            }
        }

        fn close(&mut self) {
            self.closed.store(true, Ordering::SeqCst);
            self.gw.close();
        }
    }

    /// Gateway-Simulator statt Engine: merkt jeden Verbindungsaufbau.
    #[derive(Default)]
    struct SimGateway {
        cms: Option<CmsState>,
        connects: Mutex<Vec<Connect>>,
        on_block: Option<Arc<dyn Fn() + Send + Sync>>,
        closed: Arc<AtomicBool>,
        /// Aufbau hält an: meldet sich hier und wartet auf die Freigabe
        /// (dann „nicht erreicht“).
        hold: Option<Hold>,
        /// Aufbau hält an, bis `abort` gesetzt ist (wie `connect_gateway`
        /// beim Warten auf das UA), dann `Aborted`; ruft vorher einmal
        /// diese Funktion (z. B. „Abbrechen“ von Hand).
        until_abort: Option<Arc<dyn Fn() + Send + Sync>>,
    }

    /// (Port, Unterkonfiguration, Ziel, eigenes Rufzeichen für das Modem).
    type Connect = (PortId, ProfileId, String, Option<String>);

    /// (meldet „Aufbau begonnen“, wartet auf Freigabe).
    type Hold = (Mutex<mpsc::Sender<()>>, Mutex<mpsc::Receiver<()>>);

    impl SimGateway {
        fn new(cms: &CmsState) -> Self {
            SimGateway {
                cms: Some(cms.clone()),
                ..SimGateway::default()
            }
        }

        fn count(&self) -> usize {
            self.connects.lock().unwrap().len()
        }
    }

    impl PacketConnect for SimGateway {
        fn connect<'a>(
            &self,
            port: PortId,
            profile: ProfileId,
            route: &RadioRoute,
            local: Option<&str>,
            abort: &'a AtomicBool,
            on_session: &dyn Fn(u64),
        ) -> Result<Box<dyn ByteLink + 'a>, RadioError> {
            self.connects.lock().unwrap().push((
                port,
                profile,
                route.target().to_string(),
                local.map(str::to_string),
            ));
            on_session(77);
            if let Some(f) = &self.until_abort {
                f();
                let end = Instant::now() + Duration::from_secs(10);
                while !abort.load(Ordering::SeqCst) {
                    assert!(Instant::now() < end, "kein Abbruch");
                    std::thread::sleep(Duration::from_millis(10));
                }
                return Err(RadioError::Aborted);
            }
            if let Some((entered, release)) = &self.hold {
                entered.lock().unwrap().send(()).unwrap();
                let _ = release.lock().unwrap().recv();
                return Err(RadioError::Gateway(format!("keine Verbindung zu {GW}")));
            }
            let cms = self.cms.as_ref().expect("Simulator");
            Ok(Box::new(SimLink {
                gw: cms.gateway(Duration::ZERO),
                abort,
                on_block: self.on_block.clone(),
                closed: self.closed.clone(),
            }))
        }
    }

    /// Für die Telnet-Tests: Packet darf nie aufgebaut werden.
    struct NoGateway;

    impl PacketConnect for NoGateway {
        fn connect<'a>(
            &self,
            _: PortId,
            _: ProfileId,
            _: &RadioRoute,
            _: Option<&str>,
            _: &'a AtomicBool,
            _: &dyn Fn(u64),
        ) -> Result<Box<dyn ByteLink + 'a>, RadioError> {
            panic!("kein Packet-Aufbau erwartet");
        }
    }

    /// Kein Passwort für die PR-Box (Funk braucht keins).
    struct NoCreds;

    impl Credentials for NoCreds {
        fn secret(&self, _: &str, _: SecretKind) -> Result<Option<Zeroizing<String>>, String> {
            Ok(None)
        }
    }

    fn run_route(
        mail: &MailShared,
        settings: &Settings,
        creds: &dyn Credentials,
        store: &Store,
        gateway: &dyn PacketConnect,
        route: Option<WinlinkRoute>,
    ) -> Run {
        run_call("oe2wao-1", mail, settings, creds, store, gateway, route)
    }

    /// Wie [`run_route`] für das eigene Rufzeichen `call`.
    fn run_call(
        call: &str,
        mail: &MailShared,
        settings: &Settings,
        creds: &dyn Credentials,
        store: &Store,
        gateway: &dyn PacketConnect,
        route: Option<WinlinkRoute>,
    ) -> Run {
        let events = Mutex::new(Vec::new());
        let emit = |s: WinlinkStatus| events.lock().unwrap().push(s);
        let restoring = AtomicBool::new(false);
        let ctx = WlCtx {
            shared: &mail.winlink,
            settings,
            call,
            creds,
            store,
            restoring: &restoring,
            emit: &emit,
            radio: &mail.radio_claims,
            gateway,
        };
        let result = sync_once(&ctx, route, chrono::Utc::now().timestamp_millis());
        Run {
            result,
            events: events.into_inner().unwrap(),
        }
    }

    /// „Konto prüfen“ für OE2WAO; Ergebnis und gemeldete Stände.
    fn check_route(
        mail: &MailShared,
        settings: &Settings,
        creds: &dyn Credentials,
        store: &Store,
        gateway: &dyn PacketConnect,
        route: Option<WinlinkRoute>,
        restoring: &AtomicBool,
    ) -> (Result<(), String>, Vec<WinlinkStatus>) {
        let events = Mutex::new(Vec::new());
        let emit = |s: WinlinkStatus| events.lock().unwrap().push(s);
        let ctx = WlCtx {
            shared: &mail.winlink,
            settings,
            call: "OE2WAO",
            creds,
            store,
            restoring,
            emit: &emit,
            radio: &mail.radio_claims,
            gateway,
        };
        let r = check_via(&ctx, route);
        (r, events.into_inner().unwrap())
    }

    /// „Konto prüfen“ über Packet zeigt den Lauf wie ein Abgleich (läuft,
    /// Sitzung für den Tab) und nimmt dieselbe Sperre: kein Prüfen, während
    /// ein Abgleich desselben Rufzeichens läuft oder eingespielt wird.
    #[test]
    fn packet_check_shows_running_session_and_takes_guard() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let (_d, store) = store();
        let settings = packet_settings();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let restoring = AtomicBool::new(false);
        let (r, events) = check_route(
            &mail,
            &settings,
            &WlCreds(Some(PW)),
            &store,
            &gw,
            Some(WinlinkRoute::Packet),
            &restoring,
        );
        assert_eq!(r, Ok(()));
        let first = events.first().expect("Stand zu Beginn");
        assert!(first.running);
        // Der Lauf ist eine Kontoprüfung (Tab richtet sich nach ihrem Ergebnis).
        assert!(first.checking);
        assert_eq!(first.last_check, None);
        assert_eq!(first.routes.packet.state, RouteState::Running);
        assert!(events.iter().any(|e| e.packet_session == Some(77)));
        let last = events.last().unwrap();
        assert!(!last.running);
        assert!(!last.checking);
        assert_eq!(last.packet_session, None);
        assert_eq!(
            last.last_check.as_ref().map(|c| c.error.clone()),
            Some(None)
        );
        assert!(last.last_check.as_ref().unwrap().finished_ms > 0);
        let json = serde_json::to_value(last).unwrap();
        assert_eq!(json["checking"], false);
        assert_eq!(json["last_check"]["error"], serde_json::Value::Null);
        // Prüfen ist kein Abgleich: kein Bericht, Weg nicht als zuletzt benutzt.
        assert_eq!(last.last_report, None);
        assert_eq!(last.routes.packet.state, RouteState::Idle);
        assert!(!mail.winlink.any_running());

        // Abgleich läuft: Prüfen abgewiesen, ohne Verbindungsaufbau.
        let guard = mail.winlink.begin("OE2WAO", &restoring).unwrap();
        let (r, _) = check_route(
            &mail,
            &settings,
            &WlCreds(Some(PW)),
            &store,
            &gw,
            Some(WinlinkRoute::Packet),
            &restoring,
        );
        assert_eq!(r, Err(MSG_WL_RUNNING.to_string()));
        drop(guard);
        // Einspielen läuft: ebenso.
        restoring.store(true, Ordering::SeqCst);
        let (r, _) = check_route(
            &mail,
            &settings,
            &WlCreds(Some(PW)),
            &store,
            &gw,
            Some(WinlinkRoute::Packet),
            &restoring,
        );
        assert_eq!(r, Err(MSG_WL_RESTORING.to_string()));
        assert_eq!(gw.count(), 1);
        assert!(!mail.winlink.any_running());
        restoring.store(false, Ordering::SeqCst);
        // Abgelehnte Anmeldung: Ergebnis mit Fehler.
        let (r, events) = check_route(
            &mail,
            &settings,
            &WlCreds(Some("falsch")),
            &store,
            &gw,
            Some(WinlinkRoute::Packet),
            &restoring,
        );
        let e = r.unwrap_err();
        let last = events.last().unwrap();
        assert!(!last.checking);
        assert_eq!(
            last.last_check.as_ref().unwrap().error.as_deref(),
            Some(e.as_str())
        );
        // Ein Abgleich ist keine Prüfung.
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        assert!(r.events.iter().all(|e| !e.checking));
    }

    /// PR-Box-Abruf über Funk von OE2WAO; `connect` statt Engine.
    fn prbox_radio(
        mail: &MailShared,
        settings: &Settings,
        store: &Store,
        connect: &crate::mail::RadioConnect<'_>,
    ) -> Result<SyncReport, String> {
        let restoring = AtomicBool::new(false);
        let m = settings.mail_of("OE2WAO").unwrap().clone();
        let ctx = SyncCtx {
            shared: mail,
            settings,
            call: "OE2WAO",
            mail: &m,
            creds: &NoCreds,
            store,
            restoring: &restoring,
            emit: &|_| {},
        };
        radio_once(
            &ctx,
            chrono::Utc::now().timestamp_millis(),
            RadioScope::Full,
            connect,
        )
    }

    #[test]
    fn packet_sync_against_gateway_sim_emits_report() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        sim.deliver("OE2WAO", incoming("PACKET000001"));
        let (_d, store) = store();
        let settings = packet_settings();
        let id = queue_in(
            &settings,
            &store,
            "OE2WAO",
            &["OE1ABC".into()],
            &[],
            "Über Packet",
            "Text\n",
            &[],
        )
        .unwrap();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        let rep = r.result.unwrap();
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!((rep.sent, rep.received, rep.rejected), (1, 1, 0));
        // Aufbau: Port 1, Profil des Winlink-Rufzeichens, Ziel Gateway.
        let profile = settings.mail_profile_for_port("OE2WAO", PortId(1)).unwrap();
        assert_eq!(
            *gw.connects.lock().unwrap(),
            vec![(PortId(1), profile, GW.to_string(), None)]
        );
        // Packet-Blockgröße.
        assert!(!sim.block_sizes().is_empty());
        assert!(
            sim.block_sizes().iter().all(|&n| n <= 125),
            "{:?}",
            sim.block_sizes()
        );
        // Ereignisse: läuft über Packet, Sitzung für den Tab, dann fertig.
        let first = r.events.first().unwrap();
        assert!(first.running);
        assert_eq!(first.routes.packet.state, RouteState::Running);
        assert_eq!(first.routes.telnet.state, RouteState::Idle);
        assert!(!first.routes.telnet.configured);
        assert!(first.routes.packet.configured && first.routes.packet.enabled);
        assert!(r.events.iter().any(|e| e.packet_session == Some(77)));
        let last = r.events.last().unwrap();
        assert!(!last.running);
        assert_eq!(last.packet_session, None);
        assert_eq!(last.packet_gateway, GW);
        assert_eq!(last.routes.packet.state, RouteState::Active);
        assert_eq!(last.last_report.as_ref(), Some(&rep));
        assert_eq!((last.counts.inbox_unread, last.counts.outbox), (1, 0));
        let json = serde_json::to_value(last).unwrap();
        assert_eq!(json["routes"]["packet"]["state"], "active");
        assert_eq!(json["routes"]["telnet"]["configured"], false);
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().folder,
            MailFolder::Sent
        );
        assert_eq!(sim.received("OE2WAO").len(), 1);
        assert!(!mail.winlink.any_running());
        // Konto prüfen über Packet: richtig und falsch.
        let restoring = AtomicBool::new(false);
        let check = |pw| {
            check_route(
                &mail,
                &settings,
                &WlCreds(Some(pw)),
                &store,
                &gw,
                Some(WinlinkRoute::Packet),
                &restoring,
            )
            .0
        };
        assert_eq!(check(PW), Ok(()));
        assert_eq!(
            check("falsch"),
            Err("Winlink-Anmeldung abgelehnt".to_string())
        );
        assert_eq!(gw.count(), 3);
    }

    /// Review-Schwerpunkt 4: Abbrechen mitten im Senden trennt die
    /// Verbindung; der Postausgang bleibt, wie er war.
    #[test]
    fn packet_abort_disconnects_and_keeps_outbox() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let (_d, store) = store();
        let settings = packet_settings();
        let id = queue_in(
            &settings,
            &store,
            "OE2WAO",
            &["OE1ABC".into()],
            &[],
            "Wird abgebrochen",
            &"Langer Text über Funk\n".repeat(200),
            &[],
        )
        .unwrap();
        let mail = Arc::new(MailShared::default());
        let m2 = mail.clone();
        let mut gw = SimGateway::new(&sim);
        // „Abbrechen“ im Augenblick des ersten Datenblocks.
        gw.on_block = Some(Arc::new(move || {
            winlink_abort_in(&m2.winlink, "OE2WAO");
        }));
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        let rep = r.result.unwrap();
        assert_eq!(rep.error.as_deref(), Some(MSG_WL_ABORTED), "{rep:?}");
        assert!(gw.closed.load(Ordering::SeqCst), "Verbindung getrennt");
        let m = store.mail_get(id).unwrap().unwrap();
        assert_eq!(m.folder, MailFolder::Outbox);
        assert!(sim.received("OE2WAO").is_empty());
        let last = r.events.last().unwrap();
        assert!(!last.running);
        assert_eq!(last.routes.packet.state, RouteState::Failed);
        assert_eq!(last.routes.packet.detail.as_deref(), Some(MSG_WL_ABORTED));
        // Der nächste Lauf beginnt ohne alten Abbruch und sendet.
        let mut gw = SimGateway::new(&sim);
        gw.on_block = None;
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        assert_eq!(r.result.unwrap().sent, 1);
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().folder,
            MailFolder::Sent
        );
    }

    /// Review W2a: Abbrechen, während der Aufbau zum Gateway noch wartet →
    /// als Abbruch gemeldet, keine B2F-Sitzung, Postausgang unverändert.
    #[test]
    fn packet_abort_during_connect_keeps_outbox() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let (_d, store) = store();
        let settings = packet_settings();
        let id = queue_in(
            &settings,
            &store,
            "OE2WAO",
            &["OE1ABC".into()],
            &[],
            "Wartet auf Aufbau",
            "Text\n",
            &[],
        )
        .unwrap();
        let mail = Arc::new(MailShared::default());
        let m2 = mail.clone();
        let mut gw = SimGateway::new(&sim);
        gw.until_abort = Some(Arc::new(move || {
            winlink_abort_in(&m2.winlink, "OE2WAO");
        }));
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        let rep = r.result.unwrap();
        assert_eq!(rep.error.as_deref(), Some(MSG_WL_ABORTED), "{rep:?}");
        assert_eq!((rep.sent, rep.received), (0, 0));
        assert_eq!(gw.count(), 1);
        // Keine B2F-Sitzung beim Simulator, Mail bleibt im Postausgang.
        assert!(sim.block_sizes().is_empty());
        assert!(sim.received("OE2WAO").is_empty());
        assert_eq!(
            store.mail_get(id).unwrap().unwrap().folder,
            MailFolder::Outbox
        );
        let last = r.events.last().unwrap();
        assert!(!last.running);
        assert_eq!(last.packet_session, None);
        assert_eq!(last.routes.packet.state, RouteState::Failed);
        assert_eq!(last.routes.packet.detail.as_deref(), Some(MSG_WL_ABORTED));
        assert_eq!(last.counts.outbox, 1);
    }

    /// Review-Schwerpunkt 3: Das Gateway trennt mitten im Block – keine
    /// halbe Mail; der nächste Lauf holt sie.
    #[test]
    fn drop_mid_block_over_packet_then_next_sync_fetches() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let mut big = incoming("PACKETDROP01");
        big.body = "Zeile über Funk mit etwas Text\r\n".repeat(80).into_bytes();
        sim.deliver("OE2WAO", big);
        sim.drop_next_mid_block();
        let (_d, store) = store();
        let settings = packet_settings();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let rep = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None)
            .result
            .unwrap();
        assert!(rep.error.is_some(), "{rep:?}");
        assert_eq!(rep.received, 0);
        let inbox = |s: &Store| {
            s.winlink_of("OE2WAO")
                .list(MailFolder::Inbox, "", 10)
                .unwrap()
        };
        assert!(inbox(&store).is_empty(), "keine halbe Mail");
        assert_eq!(sim.pending("OE2WAO"), 1);
        let rep = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None)
            .result
            .unwrap();
        assert_eq!((rep.error.clone(), rep.received), (None, 1), "{rep:?}");
        assert_eq!(inbox(&store).len(), 1);
        assert_eq!(sim.pending("OE2WAO"), 0);
    }

    /// Review-Schwerpunkt 5: Läuft der PR-Box-Abruf über Funk von OE2WAO
    /// auf Port 1, wird Winlink über Packet dort abgewiesen (kein Aufbau).
    #[test]
    fn packet_refused_while_prbox_radio_runs_same_call_port() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        let (d, store) = store();
        let settings = with_prbox_radio(packet_settings());
        let mail = MailShared::default();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        std::thread::scope(|sc| {
            let (mail, settings, store) = (&mail, &settings, &store);
            let db = d.path().join("hamterm.db");
            let prbox = sc.spawn(move || {
                // Eigene Verbindung zur Datenbank (wie der Läufer).
                let own = Store::open(&db).unwrap();
                let connect = |_: &RadioRoute, _: &AtomicBool, on: &dyn Fn(u64)| {
                    on(5);
                    entered_tx.send(()).unwrap();
                    let _ = release_rx.recv();
                    Err(RadioError::Route("Testende".into()))
                };
                prbox_radio(mail, settings, &own, &connect)
            });
            entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let gw = SimGateway::new(&sim);
            let r = run_route(mail, settings, &WlCreds(Some(PW)), store, &gw, None);
            let e = r.result.unwrap_err();
            assert_eq!(
                e,
                "Port 1 ist belegt: PR-Box-Abruf über Funk von OE2WAO läuft – bitte gleich noch einmal versuchen"
            );
            assert_eq!(gw.count(), 0, "kein zweiter Verbindungsaufbau");
            assert_eq!(r.events.last().unwrap().note.as_deref(), Some(e.as_str()));
            assert!(!mail.winlink.any_running());
            // Anderer Port bzw. anderes Rufzeichen: frei.
            assert!(mail
                .radio_claims
                .claim("OE2WAO", PortId(2), RadioUser::WinlinkPacket)
                .is_ok());
            assert!(mail
                .radio_claims
                .claim("OE2XKL", PortId(1), RadioUser::WinlinkPacket)
                .is_ok());
            release_tx.send(()).unwrap();
            assert!(prbox.join().unwrap().is_ok());
        });
        // Danach läuft Winlink über Packet.
        let gw = SimGateway::new(&sim);
        let r = run_route(&mail, &settings, &WlCreds(Some(PW)), &store, &gw, None);
        assert_eq!(r.result.unwrap().error, None);
    }

    /// Review-Schwerpunkt 5 umgekehrt: Läuft Winlink über Packet, wird der
    /// PR-Box-Abruf über Funk desselben Rufzeichens und Ports abgewiesen.
    #[test]
    fn prbox_radio_refused_while_packet_runs_same_call_port() {
        let (d, store) = store();
        let settings = with_prbox_radio(packet_settings());
        let mail = MailShared::default();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let gw = SimGateway {
            hold: Some((Mutex::new(entered_tx), Mutex::new(release_rx))),
            ..SimGateway::default()
        };
        std::thread::scope(|sc| {
            let (mail, settings, store, gw) = (&mail, &settings, &store, &gw);
            let db = d.path().join("hamterm.db");
            let packet = sc.spawn(move || {
                let own = Store::open(&db).unwrap();
                run_route(mail, settings, &WlCreds(Some(PW)), &own, gw, None).result
            });
            entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            let tries = std::sync::atomic::AtomicUsize::new(0);
            let connect = |_: &RadioRoute, _: &AtomicBool, _: &dyn Fn(u64)| {
                tries.fetch_add(1, Ordering::SeqCst);
                Err(RadioError::Route("darf nicht laufen".into()))
            };
            let e = prbox_radio(mail, settings, store, &connect).unwrap_err();
            assert_eq!(
                e,
                "Port 1 ist belegt: Winlink über Packet von OE2WAO läuft – bitte gleich noch einmal versuchen"
            );
            assert_eq!(
                tries.load(Ordering::SeqCst),
                0,
                "kein zweiter Verbindungsaufbau"
            );
            release_tx.send(()).unwrap();
            let rep = packet.join().unwrap().unwrap();
            assert_eq!(
                rep.error.as_deref(),
                Some("Gateway nicht erreicht: keine Verbindung zu OE2XZR-11")
            );
        });
        // Danach ist der Port frei.
        assert!(mail
            .radio_claims
            .claim("OE2WAO", PortId(1), RadioUser::PrBox)
            .is_ok());
    }

    /// Nie mit fremdem Rufzeichen senden: Das Winlink-Rufzeichen muss ein
    /// eigenes mit Unterkonfiguration auf dem Port sein.
    #[test]
    fn packet_rejects_foreign_source_call() {
        let (sim, _) = CmsSim::start();
        let (_d, store) = store();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let mut s = packet_settings();
        s.calls[0].winlink.call = "OE9XYZ".into();
        let r = run_route(&mail, &s, &WlCreds(Some(PW)), &store, &gw, None);
        let want = "Winlink über Packet: OE9XYZ ist auf Port 1 nicht eingerichtet";
        assert_eq!(r.result.unwrap_err(), want);
        assert_eq!(r.events.last().unwrap().note.as_deref(), Some(want));
        // Eigenes Rufzeichen, aber keine Unterkonfiguration auf Port 2.
        let mut s = packet_settings();
        s.calls[0].winlink.packet.port = 2;
        let r = run_route(&mail, &s, &WlCreds(Some(PW)), &store, &gw, None);
        assert_eq!(
            r.result.unwrap_err(),
            "Winlink über Packet: OE2WAO ist auf Port 2 nicht eingerichtet"
        );
        // Konto prüfen ebenso.
        assert_eq!(
            check_route(
                &mail,
                &s,
                &WlCreds(Some(PW)),
                &store,
                &gw,
                Some(WinlinkRoute::Packet),
                &AtomicBool::new(false),
            )
            .0,
            Err("Winlink über Packet: OE2WAO ist auf Port 2 nicht eingerichtet".to_string())
        );
        assert_eq!(gw.count(), 0);
        assert!(!mail.winlink.any_running());
    }

    #[test]
    fn route_defaults_and_fallback() {
        use WinlinkRoute::{Packet, Telnet};
        let ready_packet = WinlinkPacket {
            enabled: true,
            port: 1,
            gateway: GW.into(),
            via: String::new(),
            interval_min: 0,
        };
        // Ab Werk: Telnet.
        let mut w = WinlinkSettings {
            enabled: true,
            ..WinlinkSettings::default()
        };
        assert_eq!(choose_route(&w, None), Ok(Telnet));
        // Bevorzugt Packet, aber nicht eingerichtet: Rückfall auf Telnet.
        w.prefer = Packet;
        assert_eq!(choose_route(&w, None), Ok(Telnet));
        w.packet = ready_packet.clone();
        assert_eq!(choose_route(&w, None), Ok(Packet));
        // Bevorzugt Telnet und eingerichtet: kein Rückfall.
        w.prefer = Telnet;
        assert_eq!(choose_route(&w, None), Ok(Telnet));
        // Telnet nicht eingerichtet: Packet.
        w.host.clear();
        assert_eq!(choose_route(&w, None), Ok(Packet));
        // Ausdrücklich gewählter Weg: nie Rückfall.
        assert_eq!(choose_route(&w, Some(Telnet)), Err(MSG_WL_NO_HOST.into()));
        w.packet.enabled = false;
        assert_eq!(
            choose_route(&w, Some(Packet)),
            Err(MSG_WL_PACKET_OFF.into())
        );
        // Keiner eingerichtet: Grund des bevorzugten Wegs.
        assert_eq!(choose_route(&w, None), Err(MSG_WL_NO_HOST.into()));
        w.prefer = Packet;
        assert_eq!(choose_route(&w, None), Err(MSG_WL_PACKET_OFF.into()));
        // Winlink aus: nichts.
        w.packet = ready_packet;
        w.enabled = false;
        assert_eq!(choose_route(&w, Some(Packet)), Err(MSG_WL_OFF.into()));
        // Weg aus der Oberfläche.
        assert_eq!(
            serde_json::from_str::<Option<WinlinkRoute>>("\"packet\"").unwrap(),
            Some(Packet)
        );
        assert_eq!(
            serde_json::from_str::<Option<WinlinkRoute>>("null").unwrap(),
            None
        );
        // Weg-Knöpfe im Stand.
        let mut s = packet_settings();
        s.calls[0].winlink.packet.enabled = false;
        let st = status_of(
            &WinlinkShared::default(),
            &s,
            "OE2WAO",
            &WlCreds(None),
            None,
        );
        assert!(st.routes.packet.configured && !st.routes.packet.enabled);
        assert!(!st.routes.telnet.configured && st.routes.telnet.enabled);
        assert_eq!(st.packet_gateway, GW);
    }

    /// Telnet und Packet mit Intervallen, Notfall aus.
    fn gate_settings() -> Settings {
        let mut s = packet_settings();
        let w = &mut s.calls[0].winlink;
        w.host = "127.0.0.1".into();
        w.port = 8772;
        w.interval_min = 5;
        w.packet.interval_min = 10;
        s.advanced.emergency.enabled = false;
        s
    }

    #[test]
    fn gate_closed_blocks_everything() {
        let s = gate_settings();
        let shared = WinlinkShared::default();
        shared.set_started(0);
        let late = 10 * 3_600_000;
        assert!(shared.claim_due(late, &s, &|_| true).is_empty());
        assert!(shared.claim_due_packet(late, &s, &|_| true, &[]).is_empty());
        assert_eq!(shared.next_wait(0, &s), None);
        let eff = s.winlink_effective(&s.calls[0].winlink);
        assert_eq!(choose_route(&eff, None), Err(MSG_WL_OFF.into()));
        let (_d, store) = store();
        assert_eq!(
            queue_in(&s, &store, "OE2WAO", &["OE1ABC".into()], &[], "x", "y", &[]).unwrap_err(),
            MSG_WL_OFF
        );
        let st = status_of(&shared, &s, "OE2WAO", &WlCreds(None), None);
        assert!(!st.enabled && !st.routes.telnet.enabled && !st.routes.packet.enabled);
    }

    #[test]
    fn gate_closed_then_opened_restores() {
        let mut s = gate_settings();
        let before = s.clone();
        let shared = WinlinkShared::default();
        shared.set_started(0);
        let late = 10 * 3_600_000;
        assert!(shared.claim_due(late, &s, &|_| true).is_empty());
        s.advanced.emergency.enabled = true;
        assert_eq!(s.calls, {
            let mut b = before.clone();
            b.advanced.emergency.enabled = true;
            b.calls
        });
        assert_eq!(
            shared.claim_due(late, &s, &|_| true),
            vec!["OE2WAO".to_string()]
        );
        assert_eq!(before.calls[0].winlink, s.calls[0].winlink);
    }

    /// „Konto prüfen“ bei geschlossener Kopplung: abgewiesen, bevor eine
    /// Verbindung aufgebaut wird (Telnet: kein Connect am Listener; Packet:
    /// kein Aufbau am Gateway), auch wenn „Winlink nutzen“ aus ist.
    #[test]
    fn check_refused_when_gate_closed() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut s = gate_settings();
        s.calls[0].winlink.port = port;
        let (_d, store) = store();
        let mail = MailShared::default();
        let restoring = AtomicBool::new(false);
        for enabled in [true, false] {
            s.calls[0].winlink.enabled = enabled;
            for route in [Some(WinlinkRoute::Telnet), Some(WinlinkRoute::Packet), None] {
                let (r, _) = check_route(
                    &mail,
                    &s,
                    &WlCreds(Some(PW)),
                    &store,
                    &NoGateway,
                    route,
                    &restoring,
                );
                assert_eq!(r, Err(MSG_WL_OFF.into()), "{route:?}");
            }
        }
        // Telnet: niemand hat sich verbunden.
        assert_eq!(
            listener.accept().map(|_| ()).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        // Kopplung offen: derselbe Telnet-Weg verbindet (Gegenprobe).
        allow_winlink(&mut s);
        s.calls[0].winlink.enabled = false;
        assert_eq!(
            check_route_of(
                &s,
                &s.winlink_effective(&s.calls[0].winlink),
                Some(WinlinkRoute::Telnet)
            ),
            Ok(WinlinkRoute::Telnet)
        );
    }

    /// „Konto prüfen“ verlangt wie die Oberfläche den eingeschalteten Weg:
    /// Telnet „Telnet nutzen“, Packet „Packet nutzen“; „Winlink nutzen“
    /// darf noch aus sein.
    #[test]
    fn check_needs_route_switch() {
        use WinlinkRoute::*;
        let mut s = gate_settings();
        allow_winlink(&mut s);
        s.calls[0].winlink.enabled = false;
        let w = |s: &Settings| s.winlink_effective(&s.calls[0].winlink);
        assert_eq!(check_route_of(&s, &w(&s), Some(Packet)), Ok(Packet));
        assert_eq!(check_route_of(&s, &w(&s), Some(Telnet)), Ok(Telnet));
        s.calls[0].winlink.packet.enabled = false;
        assert_eq!(
            check_route_of(&s, &w(&s), Some(Packet)),
            Err(MSG_WL_PACKET_OFF.into())
        );
        s.calls[0].winlink.telnet_enabled = false;
        assert_eq!(
            check_route_of(&s, &w(&s), Some(Telnet)),
            Err(MSG_WL_TELNET_OFF.into())
        );
        // Packet ohne Schalter auch nicht über NoGateway erreichbar.
        let (_d, store) = store();
        let (r, _) = check_route(
            &MailShared::default(),
            &s,
            &WlCreds(Some(PW)),
            &store,
            &NoGateway,
            Some(Packet),
            &AtomicBool::new(false),
        );
        assert_eq!(r, Err(MSG_WL_PACKET_OFF.into()));
    }

    #[test]
    fn choose_route_telnet_off() {
        use WinlinkRoute::*;
        let mut w = WinlinkSettings {
            enabled: true,
            host: "h".into(),
            port: 1,
            telnet_enabled: false,
            prefer: Telnet,
            packet: WinlinkPacket {
                enabled: true,
                port: 1,
                gateway: GW.into(),
                via: String::new(),
                interval_min: 0,
            },
            ..WinlinkSettings::default()
        };
        assert_eq!(choose_route(&w, None), Ok(Packet));
        assert_eq!(
            choose_route(&w, Some(Telnet)),
            Err(MSG_WL_TELNET_OFF.into())
        );
        w.packet.enabled = false;
        assert_eq!(choose_route(&w, None), Err(MSG_WL_TELNET_OFF.into()));
    }

    #[test]
    fn telnet_off_no_interval_sync() {
        let mut s = settings(1);
        s.calls[0].winlink.interval_min = 5;
        s.calls[0].winlink.telnet_enabled = false;
        let shared = WinlinkShared::default();
        shared.set_started(0);
        assert!(shared.claim_due(10 * 3_600_000, &s, &|_| true).is_empty());
    }

    #[test]
    fn packet_interval_min_10() {
        let mut s = packet_settings();
        let shared = WinlinkShared::default();
        let t0 = 1_000_000_000_000i64;
        shared.set_started(t0);
        let due = |now: i64, s: &Settings| shared.claim_due_packet(now, s, &|_| true, &[]);
        // Intervall 0: nie.
        assert!(due(t0 + 3_600_000, &s).is_empty());
        assert_eq!(shared.next_wait(t0, &s), None);
        // Ungeprüft 5 eingetragen: wie 10 Minuten.
        s.calls[0].winlink.packet.interval_min = 5;
        assert!(due(t0 + 1_000, &s).is_empty());
        assert!(shared.next_wait(t0 + 1_000, &s).is_some());
        assert_eq!(due(t0 + 20_000, &s), vec!["OE2WAO".to_string()]);
        assert!(due(t0 + 20_000 + 9 * 60_000, &s).is_empty());
        assert_eq!(
            due(t0 + 20_000 + 10 * 60_000, &s),
            vec!["OE2WAO".to_string()]
        );
        // Telnet-Intervall bleibt davon unberührt (Telnet nicht eingerichtet).
        assert!(shared.claim_due(t0 + 3_600_000, &s, &|_| true).is_empty());
        // Schon über Telnet dran: Packet wartet auf die nächste Runde.
        let later = t0 + 2 * 3_600_000;
        assert!(shared
            .claim_due_packet(later, &s, &|_| true, &["OE2WAO".to_string()])
            .is_empty());
        assert_eq!(due(later, &s), vec!["OE2WAO".to_string()]);
        // Packet aus oder ohne Passwort: nie.
        assert!(shared
            .claim_due_packet(later * 2, &s, &|_| false, &[])
            .is_empty());
        s.calls[0].winlink.packet.enabled = false;
        assert!(due(later * 2, &s).is_empty());
    }

    #[test]
    fn diagnostic_log_hides_login_response_packet() {
        use hamterm_app::diagnostics::{logfile::subscriber, LogLevel};
        #[derive(Clone, Default)]
        struct Cap(std::sync::Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Cap {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let cap = Cap::default();
        let (sub, _ctl) = subscriber(cap.clone(), LogLevel::Debug);
        keep_callsites_enabled();
        let _g = tracing::subscriber::set_default(sub);
        let (sim, _) = CmsSim::start();
        sim.add_account("OE2WAO", PW);
        sim.deliver("OE2WAO", incoming("PACKET000002"));
        let (_d, store) = store();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let r = run_route(
            &mail,
            &packet_settings(),
            &WlCreds(Some(PW)),
            &store,
            &gw,
            Some(WinlinkRoute::Packet),
        );
        assert_eq!(r.result.unwrap().error, None);
        let log = String::from_utf8_lossy(&cap.0.lock().unwrap()).into_owned();
        assert!(log.contains("über Packet OE2XZR-11"), "{log}");
        assert!(log.contains("Winlink OE2WAO: < ;PQ:"), "{log}");
        assert!(log.contains("Winlink-Abgleich beendet"), "{log}");
        assert!(!log.contains(PW), "{log}");
        for l in log.lines().filter(|l| l.contains(";PR:")) {
            assert!(l.trim_end().ends_with(";PR: ***"), "{l}");
        }
        assert!(log.lines().any(|l| l.contains(";PR: ***")), "{log}");
    }

    // -------------------------------------------------- W3: Funkmodem

    const MODEM_GW: &str = "OE0RMS";

    /// Tresor-Attrappe: Winlink-Passwort für OE0ABC.
    struct AbcCreds;

    impl Credentials for AbcCreds {
        fn secret(&self, call: &str, _: SecretKind) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(call, "OE0ABC");
            Ok(Some(Zeroizing::new(PW.to_string())))
        }
    }

    /// OE0ABC mit Winlink nur über Funkmodem (Port 3, ARDOP).
    fn modem_settings() -> Settings {
        let mut s = Settings::default();
        allow_winlink(&mut s);
        let port = |json: &str| -> PortSettings { serde_json::from_str(json).unwrap() };
        s.ports = vec![
            port(
                r#"{"id":1,"name":"axudp","kind":{"type":"axudp","remote_host":"127.0.0.1",
                    "remote_port":10093,"local_port":10093}}"#,
            ),
            port(
                r#"{"id":3,"name":"ardop3","kind":{"type":"external_modem","modem":"ardop",
                    "ptt":"none"}}"#,
            ),
        ];
        s.set_single_call("OE0ABC", 0);
        let w = &mut s.calls[0].winlink;
        w.enabled = true;
        w.host.clear();
        w.port = 0;
        w.prefer = WinlinkRoute::Modem;
        w.modem = WinlinkModem {
            enabled: true,
            port: 3,
            gateway: "oe0rms".into(),
            interval_min: 0,
        };
        s
    }

    fn run_modem(
        mail: &MailShared,
        settings: &Settings,
        store: &Store,
        gateway: &dyn PacketConnect,
    ) -> Run {
        run_call("OE0ABC", mail, settings, &AbcCreds, store, gateway, None)
    }

    #[test]
    fn modem_route_syncs_with_winlink_call() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE0ABC", PW);
        let (_d, store) = store();
        let settings = modem_settings();
        // Schwer zu komprimieren, damit mehrere volle Blöcke entstehen.
        let mut x = 1u32;
        let body: String = (0..3000)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                char::from(b' ' + ((x >> 16) % 90) as u8)
            })
            .collect();
        queue_in(
            &settings,
            &store,
            "OE0ABC",
            &["OE0RMS".into()],
            &[],
            "Über Funkmodem",
            &body,
            &[],
        )
        .unwrap();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let r = run_modem(&mail, &settings, &store, &gw);
        let rep = r.result.unwrap();
        assert_eq!(rep.error, None, "{rep:?}");
        assert_eq!(rep.sent, 1);
        let profile = settings.mail_profile_for_port("OE0ABC", PortId(3)).unwrap();
        assert_eq!(
            *gw.connects.lock().unwrap(),
            vec![(
                PortId(3),
                profile,
                MODEM_GW.to_string(),
                Some("OE0ABC".to_string())
            )]
        );
        // Blockgröße des Modems, nicht die von Packet.
        assert!(
            sim.block_sizes().iter().any(|&n| n > 125),
            "{:?}",
            sim.block_sizes()
        );
        let first = r.events.first().unwrap();
        assert_eq!(first.routes.modem.state, RouteState::Running);
        assert_eq!(first.routes.packet.state, RouteState::Idle);
        assert!(r.events.iter().any(|e| e.packet_session == Some(77)));
        let last = r.events.last().unwrap();
        assert_eq!(last.routes.modem.state, RouteState::Active);
        assert!(last.routes.modem.configured && last.routes.modem.enabled);
        assert_eq!(last.modem_gateway, MODEM_GW);
        let json = serde_json::to_value(last).unwrap();
        assert_eq!(json["routes"]["modem"]["state"], "active");
        assert_eq!(json["modem_gateway"], MODEM_GW);
    }

    #[test]
    fn modem_check_over_modem() {
        let (sim, _) = CmsSim::start();
        sim.add_account("OE0ABC", PW);
        let (_d, store) = store();
        let settings = modem_settings();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let events = Mutex::new(Vec::new());
        let emit = |s: WinlinkStatus| events.lock().unwrap().push(s);
        let restoring = AtomicBool::new(false);
        let ctx = WlCtx {
            shared: &mail.winlink,
            settings: &settings,
            call: "OE0ABC",
            creds: &AbcCreds,
            store: &store,
            restoring: &restoring,
            emit: &emit,
            radio: &mail.radio_claims,
            gateway: &gw,
        };
        assert_eq!(check_via(&ctx, None), Ok(()));
        assert_eq!(gw.connects.lock().unwrap()[0].3.as_deref(), Some("OE0ABC"));
        let events = events.into_inner().unwrap();
        assert!(events[0].checking);
        assert_eq!(events[0].routes.modem.state, RouteState::Running);
        assert!(!mail.winlink.any_running());
    }

    #[test]
    fn modem_route_off_in_test_mode() {
        let s = modem_settings();
        let w = s.winlink_effective_in(&s.calls[0].winlink, false);
        assert_eq!(
            choose_route(&w, Some(WinlinkRoute::Modem)),
            Err(MSG_WL_MODEM_OFF.into())
        );
        assert_eq!(w.prefer, WinlinkRoute::Telnet);
        let mut w = w;
        w.prefer = WinlinkRoute::Modem;
        assert_eq!(choose_route(&w, None), Ok(WinlinkRoute::Telnet));
    }

    /// Rückfall ohne Wahl: bevorzugt, dann Telnet, Packet, Modem.
    #[test]
    fn modem_fallback_order() {
        use WinlinkRoute::*;
        let mut w = modem_settings().calls[0].winlink.clone();
        w.packet = WinlinkPacket {
            enabled: true,
            port: 1,
            gateway: GW.into(),
            ..WinlinkPacket::default()
        };
        assert_eq!(choose_route(&w, None), Ok(Modem));
        w.modem.enabled = false;
        // Telnet nicht eingerichtet: Packet.
        assert_eq!(choose_route(&w, None), Ok(Packet));
        w.host = "h".into();
        w.port = 1;
        assert_eq!(choose_route(&w, None), Ok(Telnet));
        w.modem.enabled = true;
        w.prefer = Packet;
        w.packet.enabled = false;
        assert_eq!(choose_route(&w, None), Ok(Telnet));
        w.telnet_enabled = false;
        assert_eq!(choose_route(&w, None), Ok(Modem));
        w.modem.enabled = false;
        assert_eq!(choose_route(&w, None), Err(MSG_WL_PACKET_OFF.into()));
    }

    /// Kein Aufbau, Fehler `want`.
    fn assert_refused(settings: &Settings, want: &str) {
        let (sim, _) = CmsSim::start();
        let (_d, store) = store();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let r = run_modem(&mail, settings, &store, &gw);
        assert_eq!(r.result.unwrap_err(), want);
        assert_eq!(gw.count(), 0);
        assert!(!mail.winlink.any_running());
    }

    #[test]
    fn modem_plan_requires_ext_modem_port() {
        let mut s = modem_settings();
        s.ports[1].kind = s.ports[0].kind.clone();
        assert_refused(&s, MSG_WL_MODEM_OFF);
        // Port, den es nicht gibt.
        let mut s = modem_settings();
        s.calls[0].winlink.modem.port = 9;
        assert_refused(&s, MSG_WL_MODEM_OFF);
    }

    #[test]
    fn modem_plan_requires_call_on_modem() {
        let want = "Winlink über Funkmodem: OE0ABC ist auf Port ardop3 nicht eingerichtet \
                    (SSID in keiner Unterkonfiguration des Ports)";
        // Vorrat ohne SSID 0.
        let mut s = modem_settings();
        for p in &mut s.calls[0].profiles {
            p.ssids = vec![5];
        }
        assert_refused(&s, want);
        // Keine Unterkonfiguration auf dem Port.
        let mut s = modem_settings();
        for p in &mut s.calls[0].profiles {
            p.ports.retain(|&n| n != 3);
        }
        assert_refused(&s, want);
    }

    #[test]
    fn packet_route_rejects_modem_port() {
        let mut s = modem_settings();
        let w = &mut s.calls[0].winlink;
        w.prefer = WinlinkRoute::Packet;
        w.modem.enabled = false;
        w.packet = WinlinkPacket {
            enabled: true,
            port: 3,
            gateway: GW.into(),
            ..WinlinkPacket::default()
        };
        assert_refused(&s, MSG_WL_PACKET_OFF);
        // Nur Modemports: „erster Port“ gibt es nicht.
        s.calls[0].winlink.packet.port = 0;
        s.ports.remove(0);
        assert_refused(&s, MSG_WL_PACKET_OFF);
    }

    /// Port 0 nimmt den ersten Port, der kein externes Modem ist.
    #[test]
    fn packet_port_zero_skips_modem_ports() {
        let mut s = modem_settings();
        s.ports.swap(0, 1);
        let w = &mut s.calls[0].winlink;
        w.packet = WinlinkPacket {
            enabled: true,
            port: 0,
            gateway: GW.into(),
            ..WinlinkPacket::default()
        };
        let plan = packet_plan(&s, "OE0ABC", &s.calls[0].winlink).unwrap();
        assert_eq!(plan.port, PortId(1));
    }

    /// Zwei Unterkonfigurationen auf dem Modemport: Es zählt die, deren
    /// Vorrat die SSID des Winlink-Rufzeichens enthält.
    #[test]
    fn modem_plan_takes_profile_with_the_ssid() {
        let mut s = modem_settings();
        let mut first = s.calls[0].profiles[0].clone();
        first.id = 1;
        first.ssids = vec![1];
        first.ports = vec![3];
        let mut second = first.clone();
        second.id = 2;
        second.ssids = vec![0];
        s.calls[0].profiles = vec![first, second];
        s.station.default_profile = 1;
        let plan = modem_plan(&s, "OE0ABC", &s.calls[0].winlink).unwrap();
        assert_eq!((plan.profile, plan.source.as_str()), (2, "OE0ABC"));
    }

    #[test]
    fn modem_plan_normalises_ssid_zero() {
        let mut s = modem_settings();
        s.calls[0].winlink.call = "OE0ABC-0".into();
        let plan = modem_plan(&s, "OE0ABC", &s.calls[0].winlink).unwrap();
        assert_eq!(plan.source, "OE0ABC");
    }

    /// VARA meldet nur die ersten fünf Rufzeichen an; ARDOP kennt die Grenze
    /// nicht.
    #[test]
    fn modem_plan_vara_checks_only_first_calls() {
        let mut s = modem_settings();
        for p in &mut s.calls[0].profiles {
            p.ssids = (0..=6).collect();
        }
        // Fünftes Rufzeichen geht noch, das sechste nicht.
        let set = |s: &mut Settings, call: &str| s.calls[0].winlink.call = call.into();
        set(&mut s, "OE0ABC-5");
        assert!(modem_plan(&s, "OE0ABC", &s.calls[0].winlink).is_ok());
        let vara = r#"{"id":3,"name":"vara3","kind":{"type":"external_modem",
            "modem":"vara_hf","port":8300,"bandwidth":2300,"ptt":"none"}}"#;
        s.ports[1] = serde_json::from_str(vara).unwrap();
        // Vorrat 0..=6: OE0ABC, -0 entfällt als Doppel, -1 … -4 sind 2. bis 5.
        set(&mut s, "OE0ABC-4");
        assert!(modem_plan(&s, "OE0ABC", &s.calls[0].winlink).is_ok());
        set(&mut s, "OE0ABC-5");
        assert_refused(
            &s,
            "Winlink über Funkmodem: OE0ABC-5 ist auf Port vara3 nicht eingerichtet \
             (das Modem meldet nur die ersten 5 Rufzeichen des Ports an)",
        );
    }

    #[test]
    fn modem_busy_with_radio_claim() {
        let (sim, _) = CmsSim::start();
        let (_d, store) = store();
        let settings = modem_settings();
        let mail = MailShared::default();
        let gw = SimGateway::new(&sim);
        let claim = mail
            .radio_claims
            .claim("OE0ABC", PortId(3), RadioUser::PrBox);
        assert!(claim.is_ok());
        let r = run_modem(&mail, &settings, &store, &gw);
        assert_eq!(
            r.result.unwrap_err(),
            "Port ardop3 ist belegt: PR-Box-Abruf über Funk von OE0ABC läuft – bitte gleich noch einmal versuchen"
        );
        assert_eq!(gw.count(), 0);
        assert!(!mail.winlink.any_running());
    }

    #[test]
    fn modem_abort_reports_aborted() {
        let (sim, _) = CmsSim::start();
        let (_d, store) = store();
        let settings = modem_settings();
        let mail = Arc::new(MailShared::default());
        let m2 = mail.clone();
        let mut gw = SimGateway::new(&sim);
        gw.until_abort = Some(Arc::new(move || {
            winlink_abort_in(&m2.winlink, "OE0ABC");
        }));
        let r = run_modem(&mail, &settings, &store, &gw);
        let rep = r.result.unwrap();
        assert_eq!(rep.error.as_deref(), Some(MSG_WL_ABORTED), "{rep:?}");
        let last = r.events.last().unwrap();
        assert_eq!(last.routes.modem.state, RouteState::Failed);
        assert_eq!(last.routes.modem.detail.as_deref(), Some(MSG_WL_ABORTED));
    }

    #[test]
    fn start_due_order_telnet_packet_modem() {
        use WinlinkRoute::*;
        let mut s = modem_settings();
        let w = &mut s.calls[0].winlink;
        w.host = "127.0.0.1".into();
        w.port = 8772;
        w.interval_min = 10;
        w.packet = WinlinkPacket {
            enabled: true,
            port: 1,
            gateway: GW.into(),
            via: String::new(),
            interval_min: 10,
        };
        w.modem.interval_min = 10;
        let t0 = 1_000_000_000_000i64;
        let now = t0 + 3_600_000;
        let due = |shared: &WinlinkShared, now, s: &Settings| {
            shared
                .claim_round(now, s, &|_| true)
                .into_iter()
                .map(|(_, r)| r)
                .collect::<Vec<_>>()
        };
        let shared = WinlinkShared::default();
        shared.set_started(t0);
        // Alle drei fällig: je Runde nur ein Weg.
        assert_eq!(due(&shared, now, &s), vec![Telnet]);
        assert_eq!(due(&shared, now, &s), vec![Packet]);
        assert_eq!(due(&shared, now, &s), vec![Modem]);
        assert!(due(&shared, now, &s).is_empty());
        // Nur das Funkmodem: eigenes Intervall, mindestens 10 Minuten.
        s.calls[0].winlink.interval_min = 0;
        s.calls[0].winlink.packet.interval_min = 0;
        s.calls[0].winlink.modem.interval_min = 5;
        assert!(due(&shared, now + 9 * 60_000, &s).is_empty());
        assert_eq!(
            shared.next_wait(now + 9 * 60_000, &s),
            Some(Duration::from_secs(60))
        );
        assert_eq!(due(&shared, now + 10 * 60_000, &s), vec![Modem]);
        // Intervall 0 oder Modem aus: nie.
        s.calls[0].winlink.modem.interval_min = 0;
        assert!(due(&shared, now * 2, &s).is_empty());
        assert_eq!(shared.next_wait(now, &s), None);
    }
}
