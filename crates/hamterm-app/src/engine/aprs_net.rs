//! NET (APRS-IS) in der Engine: Client starten und anhalten, Zustand melden.
//!
//! Der Client (`crate::aprs_is`) läuft als eigene Task; seine Ereignisse
//! kommen mit der Generation markiert über den Kanal aus `run()` zurück
//! (`NetMsg`), damit Nachzügler eines beendeten Clients nichts mehr ändern.
//! Neu gestartet wird bei geändertem Rufzeichen und auf Befehl
//! (`AprsNetRelogin`, etwa nach neuem Passcode). Eine geänderte Serverliste
//! (eingeschaltete Server, Reihenfolge) bekommt der laufende Client ohne
//! Neustart (`NetCmd::Servers`); ändern sich nur Umkreis, Zusatzfilter oder
//! Position, bekommt er nur einen neuen Filter. Empfangene Zeilen
//! übernimmt `aprs_net_rx` (in `aprs`); sie erreichen nie MONITOR oder TRACE.
//! Nach jeder bestätigten Anmeldung geht sofort die Positionsbake über NET
//! (`aprs_beacon_login`).

use hamterm_aprs::is;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use super::aprs::position_ok;
use super::state::{Engine, NO_PORT};
use super::{CommandReply, Event};
use crate::aprs_is::{spawn_net, NetCmd, NetConfig, NetEvent, NetHandle, NetTiming};
use crate::vault::SecretKind;

/// Zustand der NET-Verbindung.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AprsNetState {
    /// APRS oder NET ausgeschaltet.
    Off,
    /// Eingeschaltet, aber nicht vollständig eingerichtet (`missing`).
    Missing,
    Connecting,
    Connected,
    /// Kein Server erreichbar; nächster Durchlauf nach `retry_ms`.
    Waiting,
}

/// Zustand der NET-Verbindung für die Anzeige.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AprsNetStatus {
    pub state: AprsNetState,
    /// Server der laufenden bzw. versuchten Verbindung.
    pub addr: Option<String>,
    /// Anmeldung vom Server bestätigt (Senden erlaubt).
    pub verified: bool,
    /// Wartezeit bis zum nächsten Durchlauf (ms), nur bei `Waiting`.
    pub retry_ms: Option<u64>,
    /// Was fehlt (`call`, `server`, `position_or_filter`), nur bei `Missing`.
    pub missing: Vec<String>,
    /// Seit wann die aktuelle Verbindung besteht (Unix-ms), nur bei `Connected`.
    pub since_ms: Option<i64>,
}

impl AprsNetStatus {
    fn new(state: AprsNetState) -> Self {
        Self {
            state,
            addr: None,
            verified: false,
            retry_ms: None,
            missing: Vec::new(),
            since_ms: None,
        }
    }
}

/// Abstand der Leseversuche, solange der Tresor vorübergehend nicht lesbar
/// ist (Programmstart, Schlüssel noch nicht geladen), in Engine-ms.
const PASSCODE_RETRY_MS: u64 = 5_000;
/// Höchstzahl dieser Leseversuche.
const PASSCODE_RETRIES: u32 = 12;

/// Ergebnis des Passcode-Lesens.
enum Passcode {
    /// Hinterlegt und passend.
    Ok(String),
    /// Keiner, unpassend oder dauerhaft nicht lesbar.
    None,
    /// Tresor vorübergehend nicht lesbar: später erneut versuchen.
    Transient,
}

/// Ereignis eines Clients, markiert mit seiner Generation.
pub(super) struct NetMsg {
    pub(super) generation: u64,
    pub(super) event: NetEvent,
}

/// Startet einen Client (im Betrieb `spawn_net`, in Tests ein Ersatz).
pub(super) type NetSpawn = Box<dyn Fn(NetConfig) -> NetHandle + Send>;

/// NET-Teil des APRS-Zustands.
pub(super) struct AprsNetRun {
    pub(super) spawn: NetSpawn,
    /// Kanal zur Engine-Schleife (in `run()` gesetzt); ohne ihn (Tests)
    /// werden die Ereignisse des Clients nicht weitergeleitet.
    pub(super) sink: Option<mpsc::UnboundedSender<NetMsg>>,
    /// Generation des laufenden Clients; steigt bei jedem Anhalten.
    pub(super) generation: u64,
    client: Option<Client>,
    status: AprsNetStatus,
    /// Nächster Leseversuch des Passcodes (Engine-Zeit) und verbleibende
    /// Versuche; nur solange der Tresor vorübergehend nicht lesbar ist.
    retry_at: Option<u64>,
    retries_left: u32,
    /// Bereichsfilter des Kartenausschnitts (Temperaturkarte), zusätzlich zum Filter.
    view: Option<String>,
}

impl Default for AprsNetRun {
    fn default() -> Self {
        Self {
            spawn: Box::new(|cfg| spawn_net(cfg, NetTiming::default())),
            sink: None,
            generation: 0,
            client: None,
            status: AprsNetStatus::new(AprsNetState::Off),
            retry_at: None,
            retries_left: 0,
            view: None,
        }
    }
}

/// Laufender Client.
struct Client {
    /// Verwerfen beendet den Client.
    cmd: mpsc::UnboundedSender<NetCmd>,
    /// Rufzeichen und Serverliste, mit denen er gestartet wurde.
    call: String,
    servers: Vec<String>,
    /// Ein zum Rufzeichen passender Passcode war hinterlegt.
    passcode: bool,
    /// Der Server hat die Anmeldung nicht bestätigt (Filter `r/…`).
    unverified: bool,
    /// Zuletzt an den Client gegebener Filter.
    filter: String,
}

/// Was die Einstellungen verlangen.
enum Plan {
    Off,
    Missing(Vec<String>),
    Run { call: String, servers: Vec<String> },
}

impl Engine {
    /// `Command::AprsNetStatus`.
    pub(super) fn aprs_net_status(&self) -> AprsNetStatus {
        self.aprs.net.status.clone()
    }

    /// NET verbunden und vom Server bestätigt: Senden erlaubt.
    pub(super) fn aprs_net_ready(&self) -> bool {
        let st = &self.aprs.net.status;
        self.aprs.net.client.is_some() && st.state == AprsNetState::Connected && st.verified
    }

    /// Fertige Zeile (mit CRLF) an den Client; ohne Client verworfen.
    pub(super) fn aprs_net_send(&mut self, line: String) {
        if let Some(c) = &self.aprs.net.client {
            let _ = c.cmd.send(NetCmd::Line(line));
        }
    }

    /// Läuft der Ausschnittfilter der Temperaturkarte?
    pub(super) fn aprs_net_view_active(&self) -> bool {
        self.aprs.net.view.is_some()
    }

    /// `Command::AprsNetView`: Ausschnitt `(Süd, West, Nord, Ost)` zusätzlich
    /// empfangen (Temperaturkarte), `None` beendet das. Ein zu großer
    /// Ausschnitt zählt wie `None`.
    pub(super) fn aprs_net_view(
        &mut self,
        area: Option<(f64, f64, f64, f64)>,
    ) -> Result<CommandReply, String> {
        self.aprs.net.view = area.and_then(|(s, w, n, e)| is::area_filter(s, w, n, e));
        self.aprs_net_refilter();
        Ok(CommandReply::None)
    }

    /// `Command::AprsNetRelogin`: Client neu starten (Passcode neu lesen).
    pub(super) fn aprs_net_relogin(&mut self) -> Result<CommandReply, String> {
        self.aprs_net_update(true);
        Ok(CommandReply::None)
    }

    /// Was die Einstellungen verlangen.
    fn aprs_net_plan(&self) -> Plan {
        let a = &self.settings.aprs;
        if !a.enabled || !a.net_enabled {
            return Plan::Off;
        }
        let call = self.aprs_own_call();
        let servers: Vec<String> = a
            .net_servers
            .iter()
            .filter(|s| s.enabled && !s.addr.trim().is_empty())
            .map(|s| s.addr.trim().to_string())
            .collect();
        let mut missing = Vec::new();
        if call.is_none() {
            missing.push("call".to_string());
        }
        if servers.is_empty() {
            missing.push("server".to_string());
        }
        if !position_ok(a) && a.net_filter.trim().is_empty() {
            missing.push("position_or_filter".to_string());
        }
        match call {
            Some(call) if missing.is_empty() => Plan::Run { call, servers },
            _ => Plan::Missing(missing),
        }
    }

    /// Serverfilter: `m/…` mit bestätigtem (bzw. erwartetem) Passcode, sonst
    /// `r/…` um die Position, dahinter die Zusatzfilter. Ohne Position nur
    /// die Zusatzfilter (ohne Anmeldebake hätte `m/…` keinen Bezugspunkt).
    fn aprs_net_filter(&self, verified: bool) -> String {
        let a = &self.settings.aprs;
        let pos = a
            .position()
            .filter(|_| position_ok(a))
            .map(|p| (p.lat, p.lon));
        let base = if pos.is_none() {
            a.net_filter.trim().to_string()
        } else {
            is::filter(a.net_radius_km, verified, pos, &a.net_filter)
        };
        match &self.aprs.net.view {
            Some(v) if base.is_empty() => v.clone(),
            Some(v) => format!("{base} {v}"),
            None => base,
        }
    }

    /// Passcode des Grundrufzeichens aus dem Tresor, nur wenn er passt.
    fn aprs_net_passcode(&mut self, call: &str) -> Passcode {
        let Ok(base) = crate::hmode::sec::normalize_call(call) else {
            return Passcode::None;
        };
        let Some(creds) = self.credentials.as_ref() else {
            return Passcode::None;
        };
        match creds.secret(&base, SecretKind::Aprs) {
            Ok(Some(code)) if hamterm_aprs::passcode::matches(&base, code.as_str()) => {
                Passcode::Ok(code.to_string())
            }
            Ok(_) => Passcode::None,
            Err(e) if crate::vault::is_transient_error(&e) => Passcode::Transient,
            Err(e) => {
                self.debug(
                    NO_PORT,
                    format!("NET: Passcode nicht lesbar ({e}) – Anmeldung ohne Passcode"),
                );
                Passcode::None
            }
        }
    }

    pub(super) fn aprs_net_deadline(&self) -> Option<u64> {
        self.aprs.net.retry_at
    }

    /// Fälliger Leseversuch des Passcodes: passt er jetzt, startet der
    /// Client neu (wie `AprsNetRelogin`); bleibt der Tresor vorübergehend
    /// nicht lesbar, folgt der nächste Versuch bis zur Höchstzahl.
    pub(super) fn aprs_net_tick(&mut self, now: u64) {
        if !self.aprs.net.retry_at.is_some_and(|d| d <= now) {
            return;
        }
        self.aprs.net.retry_at = None;
        let Some(call) = self.aprs.net.client.as_ref().map(|c| c.call.clone()) else {
            return;
        };
        match self.aprs_net_passcode(&call) {
            Passcode::Ok(_) => self.aprs_net_update(true),
            Passcode::Transient if self.aprs.net.retries_left > 0 => {
                self.aprs.net.retries_left -= 1;
                self.aprs.net.retry_at = Some(now + PASSCODE_RETRY_MS);
            }
            Passcode::Transient => self.debug(
                NO_PORT,
                "NET: Passcode weiter nicht lesbar – bleibt ohne Passcode (nur Empfang)",
            ),
            Passcode::None => {}
        }
    }

    /// Client nach den Einstellungen starten, anhalten oder den Filter
    /// anpassen; `restart`: einen laufenden Client in jedem Fall neu starten.
    pub(super) fn aprs_net_update(&mut self, restart: bool) {
        match self.aprs_net_plan() {
            Plan::Off => {
                self.aprs_net_stop();
                self.aprs_net_set(AprsNetStatus::new(AprsNetState::Off));
            }
            Plan::Missing(missing) => {
                self.aprs_net_stop();
                self.aprs_net_set(AprsNetStatus {
                    missing,
                    ..AprsNetStatus::new(AprsNetState::Missing)
                });
            }
            Plan::Run { call, servers } => {
                let running = self.aprs.net.client.as_mut().filter(|c| c.call == call);
                match running {
                    Some(c) if !restart => {
                        // Nur die Serverliste geändert: ohne Neustart weitergeben.
                        if c.servers != servers {
                            let _ = c.cmd.send(NetCmd::Servers(servers.clone()));
                            c.servers = servers;
                        }
                        self.aprs_net_refilter();
                    }
                    _ => self.aprs_net_start(call, servers),
                }
            }
        }
    }

    /// Laufenden Client beenden (Verwerfen des Befehlskanals); seine noch
    /// unterwegs befindlichen Ereignisse zählen nicht mehr.
    fn aprs_net_stop(&mut self) {
        self.aprs.net.client = None;
        self.aprs.net.generation += 1;
        self.aprs.net.retry_at = None;
    }

    fn aprs_net_start(&mut self, call: String, servers: Vec<String>) {
        self.aprs_net_stop();
        let passcode = match self.aprs_net_passcode(&call) {
            Passcode::Ok(code) => Some(code),
            Passcode::None => None,
            Passcode::Transient => {
                self.debug(
                    NO_PORT,
                    "NET: Passwortspeicher noch nicht lesbar – Anmeldung vorerst ohne Passcode",
                );
                self.aprs.net.retry_at = Some(self.now_ms() + PASSCODE_RETRY_MS);
                self.aprs.net.retries_left = PASSCODE_RETRIES - 1;
                None
            }
        };
        let filter = self.aprs_net_filter(passcode.is_some());
        let cfg = NetConfig {
            servers: servers.clone(),
            call: call.clone(),
            passcode: passcode.clone(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            filter: filter.clone(),
        };
        let NetHandle { cmd, mut events } = (self.aprs.net.spawn)(cfg);
        if let Some(sink) = self.aprs.net.sink.clone() {
            let generation = self.aprs.net.generation;
            tokio::spawn(async move {
                while let Some(event) = events.recv().await {
                    if sink.send(NetMsg { generation, event }).is_err() {
                        return;
                    }
                }
            });
        }
        self.aprs.net.client = Some(Client {
            cmd,
            call,
            servers,
            passcode: passcode.is_some(),
            unverified: false,
            filter,
        });
        self.aprs_net_set(AprsNetStatus::new(AprsNetState::Connecting));
    }

    /// Filter neu bestimmen und dem laufenden Client geben, falls anders.
    fn aprs_net_refilter(&mut self) {
        let Some(c) = &self.aprs.net.client else {
            return;
        };
        let filter = self.aprs_net_filter(c.passcode && !c.unverified);
        if let Some(c) = self.aprs.net.client.as_mut() {
            if c.filter != filter {
                let _ = c.cmd.send(NetCmd::Filter(filter.clone()));
                c.filter = filter;
            }
        }
    }

    /// Neuen Zustand übernehmen; gemeldet wird nur eine Änderung.
    fn aprs_net_set(&mut self, status: AprsNetStatus) {
        if self.aprs.net.status != status {
            self.aprs.net.status = status.clone();
            self.emit(Event::AprsNet { status });
        }
    }

    /// Ereignis eines Clients; solche eines alten Clients zählen nicht.
    pub(super) fn aprs_net_msg(&mut self, m: NetMsg) {
        if m.generation != self.aprs.net.generation || self.aprs.net.client.is_none() {
            return;
        }
        match m.event {
            NetEvent::Connecting { addr } => self.aprs_net_set(AprsNetStatus {
                addr: Some(addr),
                ..AprsNetStatus::new(AprsNetState::Connecting)
            }),
            NetEvent::Up { addr, verified } => {
                if let Some(c) = self.aprs.net.client.as_mut() {
                    c.unverified = !verified;
                }
                // Mit Passcode, aber unbestätigt: Umkreis um die Position
                // (`m/…` setzt eine angenommene Bake voraus).
                self.aprs_net_refilter();
                let since_ms = Some(self.aprs_clock());
                self.aprs_net_set(AprsNetStatus {
                    addr: Some(addr),
                    verified,
                    since_ms,
                    ..AprsNetStatus::new(AprsNetState::Connected)
                });
                // Anmeldebake: der Server soll unsere Position kennen.
                if verified {
                    self.aprs_beacon_login();
                }
            }
            NetEvent::Line(line) => self.aprs_net_rx(&line),
            NetEvent::Down { addr, reason } => {
                self.debug(
                    NO_PORT,
                    format!("NET: Verbindung zu {addr} beendet: {reason}"),
                );
                self.aprs_net_set(AprsNetStatus::new(AprsNetState::Connecting));
            }
            NetEvent::Waiting { retry_ms } => self.aprs_net_set(AprsNetStatus {
                retry_ms: Some(retry_ms),
                ..AprsNetStatus::new(AprsNetState::Waiting)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use hamterm_aprs::stations::{Station, Via, NET_PORT};
    use tokio::sync::broadcast;
    use tokio::sync::mpsc::error::TryRecvError;
    use zeroize::Zeroizing;

    use super::super::aprs::testkit::*;
    use super::*;
    use crate::engine::Credentials;
    use crate::store::aprs::AprsFrameRow;

    /// Tresor mit nur dem APRS-Passcode für OE2WAO.
    struct Creds(Option<String>);

    impl Credentials for Creds {
        fn secret(
            &self,
            call: &str,
            kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            assert_eq!(kind, SecretKind::Aprs);
            assert_eq!(call, "OE2WAO", "Passcode des Grundrufzeichens");
            Ok(self.0.clone().map(Zeroizing::new))
        }
    }

    fn code() -> String {
        hamterm_aprs::passcode::compute("OE2WAO").to_string()
    }

    const R_FILTER: &str = "r/47.8017/13.0448/150";
    /// Bündelung der Stationsmeldungen (`aprs::FLUSH_EVERY_MS`).
    const FLUSH_MS: u64 = 500;

    /// Engine aus `testkit::engine` (APRS als OE2WAO-9) mit NET an,
    /// Ersatz-Spawner und Tresor; mit `pos` schon mit Position.
    fn net_engine(
        passcode: bool,
        pos: bool,
    ) -> (Engine, broadcast::Receiver<Event>, Fake, Spawned) {
        let (mut e, ev, fake) = engine();
        e.settings.aprs.net_enabled = true;
        if pos {
            e.settings.aprs.lat = Some(47.8017);
            e.settings.aprs.lon = Some(13.04483);
        }
        e.credentials = Some(Box::new(Creds(passcode.then(code))));
        let spawned = fake_net(&mut e);
        (e, ev, fake, spawned)
    }

    /// Einstellungen ändern wie `ApplySettings`.
    fn change(e: &mut Engine, f: impl FnOnce(&mut crate::aprs_settings::AprsSettings)) {
        let old = e.settings.aprs.clone();
        f(&mut e.settings.aprs);
        e.aprs_settings_changed(&old);
    }

    fn line(s: &str) -> NetEvent {
        NetEvent::Line(s.as_bytes().to_vec())
    }

    fn closed(spawned: &Spawned, i: usize) -> bool {
        let mut s = spawned.lock().unwrap();
        matches!(s[i].1.try_recv(), Err(TryRecvError::Disconnected))
    }

    fn net_status(rx: &mut broadcast::Receiver<Event>) -> Vec<AprsNetStatus> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsNet { status } => Some(status),
                _ => None,
            })
            .collect()
    }

    fn drain(rx: &mut broadcast::Receiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    fn all_stations(rx: &mut broadcast::Receiver<Event>) -> Vec<Station> {
        station_events(rx)
            .into_iter()
            .flat_map(|(s, _)| s)
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn starts_only_when_complete() {
        for (passcode, filter) in [(true, "m/150"), (false, R_FILTER)] {
            let (mut e, mut ev, _fake, spawned) = net_engine(passcode, false);
            e.aprs_start();
            let st = net_status(&mut ev);
            assert_eq!(st.len(), 1);
            assert_eq!(st[0].state, AprsNetState::Missing);
            assert_eq!(st[0].missing, ["position_or_filter"]);
            assert!(spawned.lock().unwrap().is_empty());
            assert_eq!(e.aprs_net_status(), st[0]);

            // Ohne eingeschalteten Server fehlt auch der Server.
            change(&mut e, |a| {
                a.net_servers.iter_mut().for_each(|s| s.enabled = false)
            });
            assert_eq!(
                net_status(&mut ev)[0].missing,
                ["server", "position_or_filter"]
            );
            change(&mut e, |a| {
                a.net_servers.iter_mut().for_each(|s| s.enabled = true)
            });

            change(&mut e, |a| {
                a.lat = Some(47.8017);
                a.lon = Some(13.04483);
            });
            let s = spawned.lock().unwrap();
            assert_eq!(s.len(), 1);
            let cfg = &s[0].0;
            assert_eq!(cfg.filter, filter);
            assert_eq!(cfg.call, "OE2WAO-9");
            assert_eq!(cfg.passcode, passcode.then(code));
            assert_eq!(cfg.version, env!("CARGO_PKG_VERSION"));
            assert_eq!(
                cfg.servers,
                ["aprs.oe2xzr.hamnet.radio:14580", "euro.aprs2.net:14580"]
            );
            drop(s);
            assert_eq!(
                net_status(&mut ev).last().unwrap().state,
                AprsNetState::Connecting
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn only_extra_filter_without_position() {
        for passcode in [true, false] {
            let (mut e, _ev, _fake, spawned) = net_engine(passcode, false);
            e.settings.aprs.net_filter = " p/OE ".into();
            e.aprs_start();
            let s = spawned.lock().unwrap();
            assert_eq!(s[0].0.filter, "p/OE", "ohne Position kein m/ oder r/");
            assert_eq!(s[0].0.passcode, passcode.then(code));
        }
    }

    /// Tresor, der die ersten `transient` Lesungen vorübergehend nicht
    /// lesbar ist, danach den passenden Passcode liefert.
    struct LateCreds {
        transient: u32,
        reads: Arc<Mutex<u32>>,
    }

    impl Credentials for LateCreds {
        fn secret(
            &self,
            _call: &str,
            _kind: SecretKind,
        ) -> Result<Option<Zeroizing<String>>, String> {
            let mut n = self.reads.lock().unwrap();
            *n += 1;
            if *n <= self.transient {
                Err(crate::vault::MSG_TRANSIENT.to_string())
            } else {
                Ok(Some(Zeroizing::new(code())))
            }
        }
    }

    fn late_engine(transient: u32) -> (Engine, Spawned, Arc<Mutex<u32>>) {
        let (mut e, _ev, _fake, spawned) = net_engine(false, true);
        let reads = Arc::new(Mutex::new(0));
        e.credentials = Some(Box::new(LateCreds {
            transient,
            reads: reads.clone(),
        }));
        (e, spawned, reads)
    }

    #[tokio::test(start_paused = true)]
    async fn transient_vault_retries_passcode() {
        let (mut e, spawned, reads) = late_engine(2);
        e.aprs_start();
        {
            let s = spawned.lock().unwrap();
            assert_eq!(s.len(), 1);
            assert_eq!(s[0].0.passcode, None, "vorerst ohne Passcode");
            assert_eq!(s[0].0.filter, R_FILTER);
        }
        assert_eq!(e.next_deadline(), Some(e.now_ms() + PASSCODE_RETRY_MS));
        run_in(&mut e, PASSCODE_RETRY_MS - 1).await;
        assert_eq!(*reads.lock().unwrap(), 1, "nicht vor 5 s");
        run_in(&mut e, 1).await;
        assert_eq!(*reads.lock().unwrap(), 2, "noch vorübergehend");
        assert_eq!(spawned.lock().unwrap().len(), 1);
        run_in(&mut e, PASSCODE_RETRY_MS).await;
        let s = spawned.lock().unwrap();
        assert_eq!(s.len(), 2, "mit Passcode neu gestartet");
        assert_eq!(s[1].0.passcode, Some(code()));
        assert_eq!(s[1].0.filter, "m/150");
        drop(s);
        assert!(closed(&spawned, 0));
        assert_eq!(e.aprs.net.retry_at, None, "keine weiteren Versuche");
    }

    #[tokio::test(start_paused = true)]
    async fn transient_vault_gives_up_after_12_reads() {
        let (mut e, spawned, reads) = late_engine(u32::MAX);
        e.aprs_start();
        for _ in 0..20 {
            run_in(&mut e, PASSCODE_RETRY_MS).await;
        }
        assert_eq!(*reads.lock().unwrap(), 1 + PASSCODE_RETRIES);
        assert_eq!(spawned.lock().unwrap().len(), 1);
        assert_eq!(e.aprs.net.retry_at, None);
    }

    #[tokio::test(start_paused = true)]
    async fn transient_retry_stops_when_net_off() {
        let (mut e, spawned, reads) = late_engine(1);
        e.aprs_start();
        change(&mut e, |a| a.net_enabled = false);
        assert_eq!(e.aprs.net.retry_at, None);
        run_in(&mut e, 2 * PASSCODE_RETRY_MS).await;
        assert_eq!(*reads.lock().unwrap(), 1);
        assert_eq!(spawned.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn wrong_passcode_not_used() {
        let (mut e, _ev, _fake, spawned) = net_engine(false, true);
        e.credentials = Some(Box::new(Creds(Some("12345".into()))));
        e.aprs_start();
        let s = spawned.lock().unwrap();
        assert_eq!(s[0].0.passcode, None);
        assert_eq!(s[0].0.filter, R_FILTER);
    }

    #[tokio::test(start_paused = true)]
    async fn net_line_creates_net_station() {
        let (mut e, mut ev, fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        drain(&mut ev);
        let raw = "OE5XYZ-9>APRS,qAR,OE2XZR-10:!4748.21N/01302.59E>x";
        feed(&mut e, line(raw));
        let got = drain(&mut ev);
        assert!(
            !got.iter().any(|e| matches!(e, Event::Monitor(_))),
            "NET nie im MONITOR"
        );
        run_in(&mut e, FLUSH_MS).await;
        let mut st = all_stations(&mut ev);
        st.extend(
            got.into_iter()
                .filter_map(|e| match e {
                    Event::AprsStations { stations, .. } => Some(stations),
                    _ => None,
                })
                .flatten(),
        );
        assert_eq!(keys(&st), ["OE5XYZ-9"]);
        assert_eq!(st[0].via, Via::Net);
        assert_eq!(st[0].port, NET_PORT);
        assert!(st[0].pos.is_some());
        let f = fake.frames.lock().unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].port, NET_PORT);
        assert_eq!(f[0].raw, raw.as_bytes());
    }

    #[tokio::test(start_paused = true)]
    async fn own_echo_from_net_ignored() {
        let (mut e, mut ev, fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        drain(&mut ev);
        feed(
            &mut e,
            line("OE2WAO-9>APZHMT,TCPIP*,qAC,T2AUSTRIA:!4748.10N/01302.69E-Test"),
        );
        run_in(&mut e, FLUSH_MS).await;
        assert!(station_events(&mut ev).is_empty());
        assert!(e.aprs_stations().is_empty());
        assert!(fake.frames.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn rf_dupe_after_net_still_marks_rf() {
        let (mut e, mut ev, fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        let info = pos_info("48.10");
        feed(
            &mut e,
            line(&format!("OE2ABC>APRS,TCPIP*,qAC,T2AUSTRIA:{info}")),
        );
        assert_eq!(e.aprs.table.get("OE2ABC").unwrap().via, Via::Net);
        drain(&mut ev);
        // Dieselbe Bake Sekunden später über Funk: Duplikat, trotzdem Funk.
        tokio::time::advance(std::time::Duration::from_secs(3)).await;
        rx(&mut e, P1, &aprs_frame("OE2ABC", &[], &info));
        let s = e.aprs.table.get("OE2ABC").unwrap();
        assert_eq!(s.via, Via::Direct);
        assert_eq!(s.port, P1.0);
        assert!(s.last_rf_ms.is_some());
        {
            let f = fake.frames.lock().unwrap();
            assert_eq!(f.len(), 2, "erste Funk-Kopie gespeichert");
            assert_eq!(f[0].port, NET_PORT);
            assert_eq!(f[1].port, P1.0);
        }
        run_in(&mut e, FLUSH_MS).await;
        let st = all_stations(&mut ev);
        assert_eq!(keys(&st), ["OE2ABC"]);
        assert_eq!(st[0].via, Via::Direct);

        // Weitere Digi-Kopien ändern nichts mehr und werden nicht gespeichert.
        rx(&mut e, P1, &aprs_frame("OE2ABC", &["OE2XZR-10*"], &info));
        run_in(&mut e, FLUSH_MS).await;
        assert!(station_events(&mut ev).is_empty());
        let rows = fake.frames.lock().unwrap().clone();
        assert_eq!(rows.len(), 2, "Digi-Kopie nicht gespeichert");

        // Nach einem Neustart steht die Station wieder auf Funk (direkt).
        let (mut e2, mut ev2, fake2) = engine();
        fake2.frames.lock().unwrap().extend(rows);
        e2.aprs_start();
        let st = all_stations(&mut ev2);
        assert_eq!(keys(&st), ["OE2ABC"]);
        assert_eq!(st[0].via, Via::Direct);
        assert_eq!(st[0].port, P1.0);
        assert!(st[0].last_rf_ms.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn rf_dupe_after_net_keeps_digi_of_rf_copy() {
        let (mut e, _ev, _fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        let info = pos_info("48.10");
        feed(
            &mut e,
            line(&format!("OE2ABC>APRS,TCPIP*,qAC,T2AUSTRIA:{info}")),
        );
        // Erste Funk-Kopie kommt schon über den Digi (Duplikat der NET-Zeile).
        rx(
            &mut e,
            P1,
            &aprs_frame("OE2ABC", &["OE2XZR-10*", "WIDE2-1"], &info),
        );
        let s = e.aprs.table.get("OE2ABC").unwrap();
        assert_eq!(
            s.via,
            Via::Digi {
                call: "OE2XZR-10".into()
            }
        );
        assert_eq!(s.path, "OE2XZR-10*,WIDE2-1");
        assert_eq!(s.port, P1.0);
    }

    #[tokio::test(start_paused = true)]
    async fn own_net_echo_keeps_rf_digi_echo() {
        let (mut e, _ev, fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        let info = pos_info("48.10");
        // Eigene Station ist bekannt (eigene Bake).
        let own = hamterm_aprs::parse("OE2WAO-9", "APZHMT", &[], info.as_bytes());
        e.aprs
            .table
            .apply(&own, 1, chrono::Utc::now().timestamp_millis());
        // Ein iGate nahe bei uns bringt die Bake zuerst ins NET …
        feed(
            &mut e,
            line(&format!("OE2WAO-9>APZHMT,qAR,OE2XYZ-10:{info}")),
        );
        // … danach kommt das Digi-Echo über Funk.
        rx(
            &mut e,
            P1,
            &aprs_frame("OE2WAO-9", &["OE2XZR-10*", "WIDE2-1"], &info),
        );
        let st = e.aprs.table.get("OE2WAO-9").unwrap();
        assert_eq!(st.echo_by.as_deref(), Some("OE2XZR-10"));
        assert!(fake.frames.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn replay_reads_net_rows() {
        let (mut e, mut ev, fake) = engine();
        let now = chrono::Utc::now().timestamp_millis();
        fake.frames.lock().unwrap().extend([
            AprsFrameRow {
                ts_ms: now - 60_000,
                port: NET_PORT,
                raw: b"OE5XYZ-9>APRS,qAR,OE2XZR-10:!4748.21N/01302.59E>x".to_vec(),
            },
            AprsFrameRow {
                ts_ms: now - 30_000,
                port: 1,
                raw: aprs_frame("OE2ABC", &[], &pos_info("48.10")).encode(),
            },
        ]);
        e.aprs_start();
        let st = all_stations(&mut ev);
        assert_eq!(keys(&st), ["OE2ABC", "OE5XYZ-9"]);
        assert_eq!(st[0].via, Via::Direct);
        assert_eq!(st[1].via, Via::Net);
        assert_eq!(st[1].port, NET_PORT);
        assert!(st[1].pos.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn relogin_restarts_client() {
        // Anfangs kein Passcode im Tresor: nur Empfang.
        let (mut e, mut ev, _fake, spawned) = net_engine(false, true);
        e.aprs_start();
        assert_eq!(spawned.lock().unwrap()[0].0.passcode, None);
        let old = e.aprs.net.generation;
        feed(
            &mut e,
            NetEvent::Up {
                addr: "a:1".into(),
                verified: false,
            },
        );
        assert_eq!(e.aprs_net_status().state, AprsNetState::Connected);
        // Passcode im Tresor eingetragen, Einstellungen nicht geändert.
        e.credentials = Some(Box::new(Creds(Some(code()))));
        assert_eq!(e.aprs_net_relogin(), Ok(CommandReply::None));
        {
            let s = spawned.lock().unwrap();
            assert_eq!(s.len(), 2);
            assert_eq!(s[1].0.passcode, Some(code()), "Passcode neu gelesen");
            assert_eq!(s[1].0.filter, "m/150");
        }
        assert!(closed(&spawned, 0), "alter Client beendet");
        assert!(!e.aprs_net_ready());
        drain(&mut ev);

        // Nachzügler des alten Clients ändern nichts.
        let late = [
            NetEvent::Up {
                addr: "a:1".into(),
                verified: true,
            },
            line("OE5XYZ-9>APRS,qAR,OE2XZR-10:!4748.21N/01302.59E>x"),
        ];
        for event in late {
            e.aprs_net_msg(NetMsg {
                generation: old,
                event,
            });
        }
        run_in(&mut e, FLUSH_MS).await;
        assert!(drain(&mut ev).is_empty());
        assert!(e.aprs_stations().is_empty());
        assert_eq!(e.aprs_net_status().state, AprsNetState::Connecting);
    }

    #[tokio::test(start_paused = true)]
    async fn filter_change_without_reconnect() {
        let (mut e, _ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        change(&mut e, |a| a.net_radius_km = 80);
        assert_eq!(spawned.lock().unwrap().len(), 1);
        assert_eq!(cmds(&spawned, 0), [NetCmd::Filter("m/80".into())]);
        // Unverändert: nichts.
        change(&mut e, |_| {});
        assert!(cmds(&spawned, 0).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn view_area_keeps_only_weather_from_outside() {
        let (mut e, _ev, _fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        e.aprs_net_view(Some((46.0, 9.0, 50.0, 17.0))).unwrap();
        // Weit weg (Eschenbach, ~230 km): Position fällt weg, Wetter bleibt.
        feed(&mut e, line("DL1AAA-9>APRS,TCPIP*:!4945.00N/01149.00E>x"));
        feed(
            &mut e,
            line("DF4ND-16>APLRG1,TCPIP*:!L5L[AQ2EH_ xG.../...g...t044b10070"),
        );
        // Im Umkreis: bleibt.
        feed(&mut e, line("OE2XYZ-9>APRS,TCPIP*:!4748.21N/01302.59E>x"));
        let mut keys: Vec<String> = e.aprs_stations().into_iter().map(|s| s.key).collect();
        keys.sort();
        assert_eq!(keys, ["DF4ND-16", "OE2XYZ-9"]);
        // Ohne Ausschnittfilter wieder alles.
        e.aprs_net_view(None).unwrap();
        feed(&mut e, line("DL1AAA-9>APRS,TCPIP*:!4945.00N/01149.00E>y"));
        assert!(e.aprs_stations().iter().any(|s| s.key == "DL1AAA-9"));
    }

    #[tokio::test(start_paused = true)]
    async fn view_area_extends_filter() {
        let (mut e, _ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        e.aprs_net_view(Some((46.37, 9.53, 49.02, 17.16))).unwrap();
        assert_eq!(
            cmds(&spawned, 0),
            [NetCmd::Filter("m/150 a/49.1/9.5/46.3/17.2".into())]
        );
        // Zu groß: wie aus.
        e.aprs_net_view(Some((30.0, 0.0, 60.0, 30.0))).unwrap();
        assert_eq!(cmds(&spawned, 0), [NetCmd::Filter("m/150".into())]);
        e.aprs_net_view(None).unwrap();
        assert!(cmds(&spawned, 0).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn server_list_change_without_restart() {
        let (mut e, mut ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        net_up(&mut e, true);
        net_lines(&spawned, 0);
        let st = e.aprs_net_status();
        assert_eq!(st.state, AprsNetState::Connected);
        drain(&mut ev);
        tokio::time::advance(std::time::Duration::from_secs(5)).await;

        // Andere Reihenfolge: kein neuer Client, keine Anmeldebake, nur die Liste.
        change(&mut e, |a| a.net_servers.reverse());
        assert_eq!(spawned.lock().unwrap().len(), 1);
        let rev = ["euro.aprs2.net:14580", "aprs.oe2xzr.hamnet.radio:14580"];
        assert_eq!(
            cmds(&spawned, 0),
            [NetCmd::Servers(rev.map(String::from).to_vec())]
        );
        assert!(!closed(&spawned, 0));
        assert_eq!(e.aprs.net.client.as_ref().unwrap().servers, rev);
        assert_eq!(e.aprs_net_status(), st, "Zustand und `since_ms` bleiben");
        assert!(net_status(&mut ev).is_empty());

        // Server ausgeschaltet: ebenso nur die Liste.
        change(&mut e, |a| a.net_servers[1].enabled = false);
        assert_eq!(
            cmds(&spawned, 0),
            [NetCmd::Servers(vec!["euro.aprs2.net:14580".into()])]
        );
        // Unverändert: nichts.
        change(&mut e, |_| {});
        assert!(cmds(&spawned, 0).is_empty());
        assert_eq!(spawned.lock().unwrap().len(), 1);

        // Anderes Rufzeichen: neuer Client.
        change(&mut e, |a| a.ssid = 7);
        assert_eq!(spawned.lock().unwrap().len(), 2);
        assert!(closed(&spawned, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn since_ms_only_while_connected() {
        let (mut e, _ev, _fake, _spawned) = net_engine(true, true);
        e.aprs_start();
        assert_eq!(e.aprs_net_status().since_ms, None);
        tokio::time::advance(std::time::Duration::from_secs(7)).await;
        let before = e.aprs_clock();
        net_up(&mut e, true);
        let st = e.aprs_net_status();
        assert_eq!(st.since_ms, Some(before));
        tokio::time::advance(std::time::Duration::from_secs(60)).await;
        // Text oder Filter ändern lassen `since_ms` unverändert.
        change(&mut e, |a| a.net_radius_km = 80);
        assert_eq!(e.aprs_net_status().since_ms, Some(before));
        feed(
            &mut e,
            NetEvent::Down {
                addr: "a:1".into(),
                reason: "weg".into(),
            },
        );
        assert_eq!(e.aprs_net_status().since_ms, None);
        // Neue Verbindung: neue Zeit.
        net_up(&mut e, true);
        assert_eq!(e.aprs_net_status().since_ms, Some(e.aprs_clock()));
        assert!(e.aprs_clock() > before);
    }

    #[tokio::test(start_paused = true)]
    async fn unverified_switches_filter() {
        let (mut e, mut ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        drain(&mut ev);
        feed(&mut e, NetEvent::Connecting { addr: "a:1".into() });
        feed(
            &mut e,
            NetEvent::Up {
                addr: "a:1".into(),
                verified: false,
            },
        );
        assert_eq!(cmds(&spawned, 0), [NetCmd::Filter(R_FILTER.into())]);
        let st = net_status(&mut ev);
        let last = st.last().unwrap();
        assert_eq!(last.state, AprsNetState::Connected);
        assert_eq!(last.addr.as_deref(), Some("a:1"));
        assert!(!last.verified);
        assert!(!e.aprs_net_ready());
        // Gleicher Zustand erneut: keine Meldung.
        feed(
            &mut e,
            NetEvent::Up {
                addr: "a:1".into(),
                verified: false,
            },
        );
        assert!(net_status(&mut ev).is_empty());
        assert!(cmds(&spawned, 0).is_empty());
        // Später verifiziert (anderer Server): wieder `m/…`.
        feed(
            &mut e,
            NetEvent::Up {
                addr: "b:2".into(),
                verified: true,
            },
        );
        assert_eq!(
            cmds(&spawned, 0),
            [
                NetCmd::Filter("m/150".into()),
                NetCmd::Line(LOGIN_BEACON.into())
            ]
        );
        assert!(e.aprs_net_ready());
    }

    #[tokio::test(start_paused = true)]
    async fn status_follows_client_events() {
        let (mut e, mut ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        drain(&mut ev);
        feed(&mut e, NetEvent::Waiting { retry_ms: 30_000 });
        let st = net_status(&mut ev);
        assert_eq!(st[0].state, AprsNetState::Waiting);
        assert_eq!(st[0].retry_ms, Some(30_000));
        feed(
            &mut e,
            NetEvent::Up {
                addr: "a:1".into(),
                verified: true,
            },
        );
        e.aprs_net_send("OE2WAO-9>APZHMT,TCPIP*:>x\r\n".into());
        assert_eq!(
            cmds(&spawned, 0),
            [
                NetCmd::Line(LOGIN_BEACON.into()),
                NetCmd::Line("OE2WAO-9>APZHMT,TCPIP*:>x\r\n".into())
            ]
        );
        feed(
            &mut e,
            NetEvent::Down {
                addr: "a:1".into(),
                reason: "getrennt".into(),
            },
        );
        assert!(!e.aprs_net_ready());
        let st = net_status(&mut ev);
        assert_eq!(st.last().unwrap().state, AprsNetState::Connecting);
    }

    #[tokio::test(start_paused = true)]
    async fn disabling_stops_client() {
        let (mut e, mut ev, _fake, spawned) = net_engine(true, true);
        e.aprs_start();
        drain(&mut ev);
        change(&mut e, |a| a.net_enabled = false);
        assert_eq!(net_status(&mut ev), [AprsNetStatus::new(AprsNetState::Off)]);
        assert!(closed(&spawned, 0));
        // APRS aus beendet ebenso.
        change(&mut e, |a| a.net_enabled = true);
        assert_eq!(spawned.lock().unwrap().len(), 2);
        change(&mut e, |a| a.enabled = false);
        assert!(closed(&spawned, 1));
        assert_eq!(e.aprs_net_status().state, AprsNetState::Off);
    }

    const LOGIN_BEACON: &str = "OE2WAO-9>APZHMT,TCPIP*:=4748.10N/01302.69E-\r\n";

    #[tokio::test(start_paused = true)]
    async fn login_beacon_on_verified_up() {
        let (mut e, mut ev, fake, spawned) = net_engine(true, true);
        e.aprs_start();
        let due = e.aprs_beacon_deadline().expect("Bake geplant (nur NET)");
        drain(&mut ev);
        net_up(&mut e, true);
        assert_eq!(net_lines(&spawned, 0), [LOGIN_BEACON]);
        assert_eq!(e.aprs_beacon_deadline(), Some(due), "Funk-Bakenzeit bleibt");
        // Eigene Station als NET-Station, abgelegt als TNC2-Zeile.
        let own = e.aprs.table.get("OE2WAO-9").expect("eigene Station");
        assert_eq!(own.via, Via::Net);
        assert!(own.pos.is_some());
        let f = fake.frames.lock().unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].port, NET_PORT);
        assert_eq!(f[0].raw, LOGIN_BEACON.trim_end().as_bytes());
        drop(f);
        // Neue Anmeldung (anderer Server): wieder eine Anmeldebake.
        feed(
            &mut e,
            NetEvent::Down {
                addr: "a:1".into(),
                reason: "weg".into(),
            },
        );
        net_up(&mut e, true);
        assert_eq!(net_lines(&spawned, 0), [LOGIN_BEACON]);
        assert_eq!(e.aprs_beacon_deadline(), Some(due));
    }

    #[tokio::test(start_paused = true)]
    async fn login_beacon_not_while_restoring() {
        let (mut e, _ev, fake, spawned) = net_engine(true, true);
        e.aprs_start();
        e.set_restoring(true).unwrap();
        net_up(&mut e, true);
        assert!(net_lines(&spawned, 0).is_empty());
        assert!(fake.frames.lock().unwrap().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn no_net_send_when_unverified() {
        let (mut e, _ev, _fake, spawned) = net_engine(false, true);
        e.aprs_start();
        net_up(&mut e, false);
        let due = e.aprs_beacon_deadline().expect("Bake geplant");
        run_to(&mut e, due).await;
        assert!(net_lines(&spawned, 0).is_empty(), "ohne Bestätigung nichts");
        assert!(e.aprs_beacon_now().is_err());
        assert!(net_lines(&spawned, 0).is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn net_beacon_off_still_login_beacon() {
        let (mut e, _ev, _fake, spawned) = net_engine(true, true);
        e.settings.aprs.net_beacon = false;
        e.aprs_start();
        net_up(&mut e, true);
        assert_eq!(net_lines(&spawned, 0), [LOGIN_BEACON]);
        let due = e.aprs_beacon_deadline().unwrap();
        run_to(&mut e, due).await;
        assert!(
            net_lines(&spawned, 0).is_empty(),
            "regelmäßige nur mit Schalter"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn position_change_goes_over_net_even_without_net_beacon() {
        let (mut e, _ev, _fake, spawned) = net_engine(true, true);
        e.settings.aprs.net_beacon = false;
        e.aprs_start();
        net_up(&mut e, true);
        let due = e.aprs_beacon_deadline().unwrap();
        run_to(&mut e, due).await;
        assert_eq!(net_lines(&spawned, 0).len(), 1, "Anmeldebake");
        // Nur Kommentar geändert: weiter nicht über NET.
        run_to(&mut e, due + 180_000).await;
        change(&mut e, |a| a.comment = "neu".into());
        let next = e.aprs_beacon_deadline().unwrap();
        run_to(&mut e, next).await;
        assert!(net_lines(&spawned, 0).is_empty());
        // Position geändert: die folgende Bake geht auch über NET, nur einmal.
        run_to(&mut e, next + 180_000).await;
        change(&mut e, |a| a.lat = Some(47.9));
        let next = e.aprs_beacon_deadline().unwrap();
        run_to(&mut e, next - 1).await;
        assert!(net_lines(&spawned, 0).is_empty(), "nicht sofort");
        run_to(&mut e, next).await;
        let lines = net_lines(&spawned, 0);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].starts_with("OE2WAO-9>APZHMT,TCPIP*:=4754.00N/"),
            "{lines:?}"
        );
        let again = e.aprs_beacon_deadline().unwrap();
        run_to(&mut e, again).await;
        assert!(net_lines(&spawned, 0).is_empty());
    }

    #[test]
    fn via_net_serde_round_trip() {
        let j = serde_json::to_string(&Via::Net).unwrap();
        assert_eq!(j, r#"{"type":"Net"}"#);
        assert_eq!(serde_json::from_str::<Via>(&j).unwrap(), Via::Net);
    }

    #[test]
    fn status_serde_form() {
        let mut s = AprsNetStatus::new(AprsNetState::Waiting);
        s.retry_ms = Some(30_000);
        let j = serde_json::to_string(&Event::AprsNet { status: s.clone() }).unwrap();
        assert_eq!(
            j,
            r#"{"type":"AprsNet","status":{"state":"waiting","addr":null,"verified":false,"retry_ms":30000,"missing":[],"since_ms":null}}"#
        );
        let back: Event = serde_json::from_str(&j).unwrap();
        assert_eq!(back, Event::AprsNet { status: s });
    }
}
