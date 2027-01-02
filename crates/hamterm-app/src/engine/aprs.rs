//! APRS in der Engine: Empfang, Stationstabelle, Ablage und Wiederaufbau.
//!
//! Gelesen werden UI-Frames mit PID F0 von Ports mit „APRS empfangen“, auch
//! solche, die noch über einen Digi laufen sollen (wir hören die Station
//! direkt). Der Dupe-Filter verwirft Digi-Kopien vor allem anderen; nur Neues
//! wird gespeichert und in die Stationstabelle übernommen. Frames mit unserem
//! APRS-Rufzeichen als Absender (Digi-Echo) vermerken nur den Digi bei der
//! eigenen Station. Zeilen aus NET (APRS-IS, `aprs_net`) laufen durch
//! denselben Dupe-Filter und liegen mit `NET_PORT` als TNC2-Zeile in der
//! Ablage; kam eine Bake zuerst über NET, macht die Funk-Kopie die Station
//! trotz Dupe-Filter zur Funkstation. Geänderte Stationen gehen gebündelt
//! (höchstens alle 500 ms) als `Event::AprsStations` an die Oberfläche. Beim Start bzw. beim
//! Einschalten wird die Tabelle aus den gespeicherten Frames neu aufgebaut;
//! stündlich fällt Älteres als die Aufbewahrungsdauer weg.
//!
//! Gesendet wird (Bake in `aprs_beacon`, Nachrichten in `aprs_msg`) nur bei
//! vollständiger Einrichtung (`aprs_setup`): APRS an, Rufzeichen mit SSID aus
//! dem Pool der Unterkonfiguration, Position, mindestens ein Port mit „APRS
//! senden“, der dem Rufzeichen zugeordnet ist (mit NET darf er fehlen, dann
//! geht alles über NET). Eigene Frames und NET-Zeilen gehen direkt in die
//! Stationstabelle (eigene Station), nicht über den Empfang.

use std::collections::BTreeSet;

use hamterm_aprs::geo::distance_km;
use hamterm_aprs::stations::{StationTable, NET_PORT, OBJECT_KEY_PREFIX};
use hamterm_aprs::{dupe::DupeFilter, parse, parse_tnc2_line, Body, MessageKind, Packet, PathHop};
use hamterm_ax25::{Address, Callsign, Control, Digi, Frame};
use hamterm_transport::PortId;

use super::aprs_beacon::AprsBeaconRun;
use super::aprs_bulletin::AprsBulletinRun;
use super::aprs_emergency::AprsEmergencyRun;
use super::aprs_msg::AprsMsgState;
use super::aprs_net::AprsNetRun;
use super::aprs_object::AprsObjectRun;
use super::aprs_query::AprsQueryRun;
use super::state::{Engine, NO_PORT};
use super::Event;
use crate::aprs_settings::{AprsSettings, APRS_KEEP_HOURS};
use crate::aprs_store::AprsStore;
use crate::monitor::MonitorAprs;
use crate::store::aprs::AprsFrameRow;

/// Ziel eigener Frames (Gerätekennung, bei aprs-deviceid eingetragen).
pub const APRS_DEST: &str = "APHMTM";

/// Geänderte Stationen höchstens so oft melden (ms).
const FLUSH_EVERY_MS: u64 = 500;
/// Abstand zwischen zwei Aufräumläufen (ms).
const PURGE_EVERY_MS: u64 = 3_600_000;
/// Aufbewahrung, wenn die Einstellung ungültig ist (Stunden).
const KEEP_HOURS_FALLBACK: u32 = 24;

/// Zustand des APRS-Teils der Engine.
#[derive(Default)]
pub(super) struct AprsState {
    pub(super) table: StationTable,
    dupes: DupeFilter,
    /// Ablage der Frames; ohne sie läuft der Empfang nur im Speicher.
    pub(super) store: Option<Box<dyn AprsStore>>,
    /// Geänderte Schlüssel seit der letzten Meldung.
    pending: BTreeSet<String>,
    /// Nächste Meldung der gesammelten Änderungen (Engine-Zeit).
    flush_at: Option<u64>,
    /// Letzte Meldung (Engine-Zeit).
    last_flush: Option<u64>,
    /// Nächster Aufräumlauf (Engine-Zeit), nur bei eingeschaltetem APRS.
    purge_at: Option<u64>,
    /// Fehler der Ablage schon im Monitor gemeldet (bis zum nächsten Erfolg).
    store_error_noted: bool,
    /// Ungültiger Pfad schon im Monitor gemeldet (bis er wieder gültig ist).
    path_error_noted: bool,
    /// Automatische Bake.
    pub(super) beacon: AprsBeaconRun,
    /// Nachrichten: Warteschlange und Gesprächszustand.
    pub(super) msgs: AprsMsgState,
    /// Eigene Bulletins.
    pub(super) bulletins: AprsBulletinRun,
    /// Eigene Objekte und Items.
    pub(super) objects: AprsObjectRun,
    /// NET (APRS-IS): Client und Zustand.
    pub(super) net: AprsNetRun,
    /// Antworten auf Anfragen: Bremse und geplante Antworten.
    pub(super) queries: AprsQueryRun,
    /// Laufende Notfälle (Notfallwarnung).
    pub(super) emergency: AprsEmergencyRun,
    /// Testuhr: Wanduhr beim ersten Gebrauch minus Engine-Zeit.
    #[cfg(test)]
    clock_base: std::sync::OnceLock<i64>,
}

/// Was zum Senden eingerichtet ist (`Engine::aprs_setup`).
#[derive(Clone, Debug)]
pub(super) struct AprsTx {
    /// Eigenes APRS-Rufzeichen.
    pub(super) from: Callsign,
    /// Ports mit „APRS senden“, die dem Rufzeichen zugeordnet sind; mit
    /// NET auch leer.
    pub(super) ports: Vec<PortId>,
}

/// Aufbewahrung in ms; ungültige Werte (Backup, Handänderung) gelten als 24 h.
fn keep_ms(s: &AprsSettings) -> i64 {
    let h = if APRS_KEEP_HOURS.contains(&s.keep_hours) {
        s.keep_hours
    } else {
        KEEP_HOURS_FALLBACK
    };
    i64::from(h) * 3_600_000
}

pub(super) fn wall_now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Ergebnis von `aprs_rx` für einen übernommenen Frame.
pub(super) struct AprsRx {
    /// Spurpunkt der Position des Frames (für den Monitor-Eintrag).
    pub(super) point: Option<MonitorAprs>,
    /// Zerlegtes Paket, dessen Nachricht der Aufrufer noch verarbeitet
    /// (`aprs_msg_rx`); `None` beim Doppel.
    pub(super) packet: Option<Packet>,
}

/// Schlüssel der Station bzw. des Objekts, dessen Position `pkt` meldet.
fn position_key(pkt: &Packet) -> Option<String> {
    match &pkt.body {
        Body::Object { name, .. } | Body::Item { name, .. } => {
            Some(format!("{OBJECT_KEY_PREFIX}{name}"))
        }
        Body::Position(_) | Body::Weather { pos: Some(_), .. } => Some(pkt.src.clone()),
        _ => None,
    }
}

/// Digipeaterweg eines Frames als APRS-Pfad.
fn path_of(frame: &Frame) -> Vec<PathHop> {
    frame
        .addr
        .digis
        .iter()
        .map(|d| PathHop {
            call: d.call.to_string(),
            repeated: d.repeated,
        })
        .collect()
}

/// UI-Frame mit PID F0 (APRS).
fn is_aprs(frame: &Frame) -> bool {
    matches!(frame.control, Control::UI { .. }) && frame.pid == Some(0xF0)
}

/// Gespeicherte Zeile zerlegen: NET als TNC2-Zeile, sonst als AX.25-Frame.
pub fn decode_aprs_row(row: &AprsFrameRow) -> Option<Packet> {
    if row.port == NET_PORT {
        let (src, dest, path, info) = parse_tnc2_line(&row.raw)?;
        return Some(parse(&src, &dest, &path, &info));
    }
    let frame = Frame::decode(&row.raw).ok()?;
    if !is_aprs(&frame) {
        return None;
    }
    Some(parse(
        &frame.addr.src.to_string(),
        &frame.addr.dest.to_string(),
        &path_of(&frame),
        &frame.info,
    ))
}

/// Gültige Position (endlich, im Wertebereich).
pub(super) fn position_ok(s: &AprsSettings) -> bool {
    s.position().is_some_and(|p| {
        p.lat.is_finite()
            && p.lon.is_finite()
            && (-90.0..=90.0).contains(&p.lat)
            && (-180.0..=180.0).contains(&p.lon)
    })
}

impl Engine {
    /// Uhrzeit (Unix-ms) für Nachrichten, Bake und Dupe-Filter. In Tests
    /// läuft sie mit der (angehaltenen) Engine-Zeit, damit Abläufe über
    /// Minuten ohne Warten prüfbar sind.
    pub(super) fn aprs_clock(&self) -> i64 {
        #[cfg(test)]
        {
            let now = i64::try_from(self.now_ms()).unwrap_or(i64::MAX);
            *self.aprs.clock_base.get_or_init(|| wall_now() - now) + now
        }
        #[cfg(not(test))]
        {
            wall_now()
        }
    }

    /// Uhrzeit (Unix-ms) in Engine-Zeit; Vergangenes gilt als jetzt.
    pub(super) fn aprs_mono(&self, wall_ms: i64) -> u64 {
        let ahead = wall_ms.saturating_sub(self.aprs_clock());
        self.now_ms() + u64::try_from(ahead).unwrap_or(0)
    }

    /// Engine-Zeit als Uhrzeit (Unix-ms).
    pub(super) fn aprs_wall(&self, mono: u64) -> i64 {
        let now = self.now_ms();
        let diff = |a: u64, b: u64| i64::try_from(a - b).unwrap_or(i64::MAX);
        if mono >= now {
            self.aprs_clock().saturating_add(diff(mono, now))
        } else {
            self.aprs_clock().saturating_sub(diff(now, mono))
        }
    }

    /// Prüft die Einrichtung zum Senden; sonst, was fehlt (`call`,
    /// `position`, `tx_port`, `port_not_assigned`; die beiden letzten nur
    /// ohne NET). Ob APRS eingeschaltet ist, prüft der Aufrufer.
    pub(super) fn aprs_setup(&self) -> Result<AprsTx, Vec<String>> {
        let a = &self.settings.aprs;
        let prof = self.settings.profile(a.profile);
        let from = prof.and_then(|(entry, p)| {
            if !p.ssids.contains(&a.ssid) {
                return None;
            }
            let call = Callsign::parse(entry.call.trim()).ok()?;
            Some(Callsign {
                ssid: a.ssid,
                ..call
            })
        });
        let mut what = Vec::new();
        if from.is_none() {
            what.push("call".to_string());
        }
        if !position_ok(a) {
            what.push("position".to_string());
        }
        let mut ports: Vec<PortId> = Vec::new();
        for &id in &a.tx_ports {
            let id = PortId(id);
            // Modemports senden keine AX.25-Frames (die Oberfläche bietet
            // sie nicht an; eine ältere Einstellung kann sie noch nennen).
            if prof.is_some_and(|(_, p)| p.has_port(id))
                && !self.is_modem_port(id)
                && !ports.contains(&id)
            {
                ports.push(id);
            }
        }
        // Mit NET darf der Funk-Sendeport fehlen (Bake und Nachrichten
        // dann nur über NET).
        if !a.net_enabled {
            if a.tx_ports.is_empty() {
                what.push("tx_port".to_string());
            } else if from.is_some() && ports.is_empty() {
                what.push("port_not_assigned".to_string());
            }
        }
        match from {
            Some(from) if what.is_empty() => Ok(AprsTx { from, ports }),
            _ => Err(what),
        }
    }

    /// Vorprüfung für Senden auf Befehl (Bake jetzt, Nachricht): APRS an und
    /// vollständig eingerichtet; sonst die Meldung für die Oberfläche.
    pub(super) fn aprs_ready(&self) -> Result<AprsTx, String> {
        if !self.settings.aprs.enabled {
            return Err("APRS ist ausgeschaltet".into());
        }
        self.aprs_setup()
            .map_err(|what| format!("APRS nicht vollständig eingerichtet ({})", what.join(", ")))
    }

    /// Digipeaterpfad eigener Frames; ein ungültiger Pfad (Backup,
    /// Handänderung) wird nicht benutzt und einmal im Monitor gemeldet.
    fn aprs_digis(&mut self) -> Vec<Digi> {
        let hops = self.settings.aprs.valid_path_hops();
        let digis: Option<Vec<Digi>> = hops.and_then(|h| {
            h.iter()
                .map(|c| {
                    Callsign::parse(c).ok().map(|call| Digi {
                        call,
                        repeated: false,
                    })
                })
                .collect()
        });
        match digis {
            Some(d) => {
                self.aprs.path_error_noted = false;
                d
            }
            None => {
                if !self.aprs.path_error_noted {
                    self.aprs.path_error_noted = true;
                    self.debug(
                        NO_PORT,
                        format!(
                            "APRS-Pfad „{}“ ungültig – gesendet wird ohne Pfad",
                            self.settings.aprs.path
                        ),
                    );
                }
                Vec::new()
            }
        }
    }

    /// Sendet `info` als APRS-UI-Frame auf den bereiten `ports`; liefert die
    /// Ports, auf denen gesendet wurde. Der Frame geht einmal direkt in die
    /// Stationstabelle (eigene Station) und in die Ablage.
    pub(super) fn aprs_transmit(&mut self, tx: &AprsTx, ports: &[PortId], info: &str) -> Vec<u32> {
        if self.restoring {
            return Vec::new();
        }
        let Ok(dest) = Callsign::parse(APRS_DEST) else {
            return Vec::new();
        };
        let frame = Frame {
            addr: Address {
                dest,
                src: tx.from.clone(),
                digis: self.aprs_digis(),
                command: true,
            },
            control: Control::UI { pf: false },
            pid: Some(0xF0),
            info: info.as_bytes().to_vec(),
        };
        let mut sent = Vec::new();
        for &p in ports {
            if self.port_ready(p).is_ok() {
                self.transmit(p, &frame);
                sent.push(p.0);
            }
        }
        if let Some(&port) = sent.first() {
            let now = wall_now();
            let res = match &self.aprs.store {
                Some(st) => st.add_frame(now, port, &frame.encode()),
                None => Ok(()),
            };
            self.aprs_store_result(res);
            let pkt = parse(
                &tx.from.to_string(),
                APRS_DEST,
                &path_of(&frame),
                &frame.info,
            );
            let keys = self.aprs.table.apply(&pkt, port, now);
            self.aprs_changed(keys);
        }
        sent
    }

    /// Sendet `info` als Zeile über NET (nur angemeldet und bestätigt);
    /// `true`, wenn sie hinausging. Die Zeile geht wie bei `aprs_transmit`
    /// direkt in die Stationstabelle (eigene Station) und mit `NET_PORT` in
    /// die Ablage; das Echo des Servers verwirft `aprs_net_rx`.
    pub(super) fn aprs_transmit_net(&mut self, tx: &AprsTx, info: &str) -> bool {
        self.aprs_transmit_net_as(tx, info, true)
    }

    /// Wie `aprs_transmit_net`; `store`: in Tabelle und Ablage übernehmen
    /// (nicht, wenn derselbe Inhalt eben über Funk abgelegt wurde).
    pub(super) fn aprs_transmit_net_as(&mut self, tx: &AprsTx, info: &str, store: bool) -> bool {
        if self.restoring || !self.aprs_net_ready() {
            return false;
        }
        let from = tx.from.to_string();
        let line = hamterm_aprs::is::net_line(&from, APRS_DEST, info);
        self.aprs_net_send(line.clone());
        if store {
            let now = wall_now();
            let raw = line.trim_end_matches(['\r', '\n']);
            let res = match &self.aprs.store {
                Some(st) => st.add_frame(now, NET_PORT, raw.as_bytes()),
                None => Ok(()),
            };
            self.aprs_store_result(res);
            let path = [PathHop {
                call: "TCPIP".into(),
                repeated: true,
            }];
            let pkt = parse(&from, APRS_DEST, &path, info.as_bytes());
            let keys = self.aprs.table.apply(&pkt, NET_PORT, now);
            self.aprs_changed(keys);
        }
        true
    }

    /// Eigenes APRS-Rufzeichen (Rufzeichen der Unterkonfiguration + SSID);
    /// `None`, wenn es sich nicht ermitteln lässt.
    pub(super) fn aprs_own_call(&self) -> Option<String> {
        crate::aprs_settings::own_aprs_call(&self.settings)
    }

    /// Empfangener Frame (aus `on_frame`, vor der Digi-Prüfung): Ablage und
    /// Stationstabelle. `None`, wenn er dort nicht übernommen wurde; die
    /// erste Funk-Kopie eines Berichts aus NET liefert nur den Spurpunkt.
    pub(super) fn aprs_rx(&mut self, port: PortId, frame: &Frame, raw: &[u8]) -> Option<AprsRx> {
        let a = &self.settings.aprs;
        if !a.enabled || !a.rx_ports.contains(&port.0) || !is_aprs(frame) {
            return None;
        }
        let now = wall_now();
        let src = frame.addr.src.to_string();
        if !a.ignored.is_empty() {
            let dest = frame.addr.dest.to_string();
            let pkt = parse(&src, &dest, &path_of(frame), &frame.info);
            if self.aprs_ignored_rx(port.0, &pkt) {
                return None;
            }
        }
        let clock = self.aprs_clock();
        if self.aprs.dupes.seen(&src, &frame.info, clock) {
            // Dieselbe Bake kam zuvor über NET: die Station gilt trotzdem als
            // über Funk gehört. Diese erste Funk-Kopie wird gespeichert, damit
            // der Neuaufbau nach einem Neustart sie ebenfalls als Funk zeigt.
            // Weitere Digi-Kopien ändern nichts mehr.
            let net_first = self.aprs.table.get(&src).is_some_and(|s| {
                s.last_net_ms
                    .is_some_and(|n| s.last_rf_ms.is_none_or(|r| n > r))
            });
            if net_first {
                let res = match &self.aprs.store {
                    Some(st) => st.add_frame(now, port.0, raw),
                    None => Ok(()),
                };
                self.aprs_store_result(res);
                let pkt = parse(
                    &src,
                    &frame.addr.dest.to_string(),
                    &path_of(frame),
                    &frame.info,
                );
                if let Some(key) = self.aprs.table.note_rf(&src, &pkt, port.0, now) {
                    self.aprs_changed([key]);
                }
                // Über NET kam sie vielleicht von außerhalb des Umkreises.
                self.aprs_emergency_rx(port.0, &pkt);
                let point = position_key(&pkt).and_then(|key| {
                    let ms = self.aprs.table.last_point_ms(&key)?;
                    Some(MonitorAprs { key, ms })
                });
                return Some(AprsRx {
                    point,
                    packet: None,
                });
            }
            return None;
        }
        if self.aprs_own_call().as_deref() == Some(src.as_str()) {
            let digi = frame.addr.digis.iter().rev().find(|d| d.repeated);
            if let Some(d) = digi {
                let digi = d.call.to_string();
                if let Some(key) = self.aprs.table.note_echo(&src, &digi, now) {
                    self.aprs_changed([key]);
                }
            }
            return None;
        }
        let res = match &self.aprs.store {
            Some(st) => st.add_frame(now, port.0, raw),
            None => Ok(()),
        };
        self.aprs_store_result(res);
        let pkt = parse(
            &src,
            &frame.addr.dest.to_string(),
            &path_of(frame),
            &frame.info,
        );
        let (keys, point) = self.aprs.table.apply_with_point(&pkt, port.0, now);
        self.aprs_changed(keys);
        self.aprs_emergency_rx(port.0, &pkt);
        Some(AprsRx {
            point: point.map(|(key, ms)| MonitorAprs { key, ms }),
            packet: Some(pkt),
        })
    }

    /// Wird der Absender ignoriert? Die eigene Station nie.
    pub(super) fn aprs_ignores(&self, src: &str) -> bool {
        self.settings.aprs.ignores(src) && self.aprs_own_call().as_deref() != Some(src)
    }

    /// Paket eines ignorierten Absenders (`true`): weder Ablage noch Tabelle,
    /// Nachricht, Antwort oder Notfall. Nur Bestätigungen zählen, sonst liefe
    /// eine schon abgeschickte Nachricht an ihn weiter.
    fn aprs_ignored_rx(&mut self, port: u32, pkt: &Packet) -> bool {
        if !self.aprs_ignores(&pkt.src) {
            return false;
        }
        if let Body::Message(m) = &pkt.body {
            if matches!(m.kind, MessageKind::Ack { .. } | MessageKind::Rej { .. }) {
                self.aprs_msg_rx(port, pkt);
            }
        }
        true
    }

    /// Über NET empfangene Zeile (`SRC>DEST,PFAD:info`): eigene Zeilen
    /// (Echo) verworfen, Dupe-Filter wie Funk, sonst Ablage mit `NET_PORT`,
    /// Stationstabelle und Nachrichten (ack über NET).
    pub(super) fn aprs_net_rx(&mut self, line: &[u8]) {
        let Some((src, dest, path, info)) = parse_tnc2_line(line) else {
            return;
        };
        // Eigene Zeilen vor dem Dupe-Filter verwerfen: sonst gälte das
        // spätere Digi-Echo über Funk als Duplikat und „erreicht über“
        // bliebe stehen.
        if self.aprs_own_call().as_deref() == Some(src.as_str()) {
            return;
        }
        let pkt = parse(&src, &dest, &path, &info);
        if self.aprs_ignored_rx(NET_PORT, &pkt) {
            return;
        }
        let clock = self.aprs_clock();
        if self.aprs.dupes.seen(&src, &info, clock) {
            return;
        }
        if self.aprs_net_view_active() && !self.aprs_view_keeps(&pkt) {
            return;
        }
        let now = wall_now();
        let res = match &self.aprs.store {
            Some(st) => st.add_frame(now, NET_PORT, line),
            None => Ok(()),
        };
        self.aprs_store_result(res);
        let keys = self.aprs.table.apply(&pkt, NET_PORT, now);
        self.aprs_changed(keys);
        self.aprs_emergency_rx(NET_PORT, &pkt);
        self.aprs_msg_rx(NET_PORT, &pkt);
    }

    /// Bei laufendem Ausschnittfilter (Temperaturkarte) liefert NET alle
    /// Stationen des Gebiets; übernommen werden davon nur Wetterberichte,
    /// Nachrichten, schon bekannte Stationen und Positionen im eingestellten
    /// Umkreis. So füllt sich die Karte nicht mit Stationen, die nur der
    /// Zusatzfilter brachte.
    fn aprs_view_keeps(&self, pkt: &Packet) -> bool {
        let (key, pos) = match &pkt.body {
            Body::Message(_) | Body::Weather { .. } => return true,
            Body::Object {
                weather: Some(_), ..
            }
            | Body::Item {
                weather: Some(_), ..
            } => return true,
            Body::Object { name, report, .. } | Body::Item { name, report, .. } => {
                (format!("{OBJECT_KEY_PREFIX}{name}"), Some(report.pos))
            }
            Body::Position(r) => (pkt.src.clone(), Some(r.pos)),
            Body::Status { .. } | Body::Other { .. } => (pkt.src.clone(), None),
        };
        if self.aprs.table.get(&key).is_some() {
            return true;
        }
        let a = &self.settings.aprs;
        match (pos, a.position().filter(|_| position_ok(a))) {
            (Some(p), Some(own)) => distance_km(own, p) <= f64::from(a.net_radius_km),
            _ => false,
        }
    }

    /// Ergebnis eines Zugriffs auf die Ablage: Fehler einmal im Monitor
    /// melden (bis wieder ein Zugriff gelingt), der Empfang läuft weiter.
    pub(super) fn aprs_store_result<T>(&mut self, res: Result<T, String>) -> Option<T> {
        match res {
            Ok(v) => {
                self.aprs.store_error_noted = false;
                Some(v)
            }
            Err(e) => {
                if !self.aprs.store_error_noted {
                    self.aprs.store_error_noted = true;
                    self.debug(NO_PORT, format!("APRS-Ablage: {e}"));
                }
                None
            }
        }
    }

    /// Geänderte Stationen vormerken; gemeldet wird sofort, wenn die letzte
    /// Meldung lange genug her ist, sonst zur nächsten Frist.
    fn aprs_changed(&mut self, keys: impl IntoIterator<Item = String>) {
        self.aprs.pending.extend(keys);
        if self.aprs.pending.is_empty() || self.aprs.flush_at.is_some() {
            return;
        }
        let now = self.now_ms();
        let due = self
            .aprs
            .last_flush
            .map_or(now, |l| (l + FLUSH_EVERY_MS).max(now));
        if due <= now {
            self.aprs_flush(now);
        } else {
            self.aprs.flush_at = Some(due);
        }
    }

    /// Gesammelte Änderungen als ein `AprsStations` melden.
    fn aprs_flush(&mut self, now: u64) {
        self.aprs.flush_at = None;
        if self.aprs.pending.is_empty() {
            return;
        }
        self.aprs.last_flush = Some(now);
        let mut stations = Vec::new();
        let mut removed = Vec::new();
        for key in std::mem::take(&mut self.aprs.pending) {
            match self.aprs.table.get(&key) {
                Some(s) => stations.push(s.clone()),
                None => removed.push(key),
            }
        }
        self.emit(Event::AprsStations { stations, removed });
    }

    pub(super) fn aprs_deadline(&self) -> Option<u64> {
        [
            self.aprs.flush_at,
            self.aprs.purge_at,
            self.aprs_beacon_deadline(),
            self.aprs_msgs_deadline(),
            self.aprs_bulletins_deadline(),
            self.aprs_objects_deadline(),
            self.aprs_net_deadline(),
            self.aprs_queries_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(super) fn aprs_tick(&mut self, now: u64) {
        self.aprs_beacon_tick(now);
        self.aprs_msgs_tick(now);
        self.aprs_bulletins_tick(now);
        self.aprs_objects_tick(now);
        self.aprs_net_tick(now);
        self.aprs_queries_tick(now);
        if self.aprs.flush_at.is_some_and(|d| d <= now) {
            self.aprs_flush(now);
        }
        if self.aprs.purge_at.is_some_and(|d| d <= now) {
            self.aprs.purge_at = Some(now + PURGE_EVERY_MS);
            self.aprs_purge();
        }
    }

    /// Älteres als die Aufbewahrungsdauer aus Ablage und Tabelle entfernen.
    fn aprs_purge(&mut self) {
        let before = wall_now() - keep_ms(&self.settings.aprs);
        let res = match &self.aprs.store {
            Some(st) => st.purge_frames(before).map(|_| ()),
            None => Ok(()),
        };
        self.aprs_store_result(res);
        let removed = self.aprs.table.purge(before);
        self.aprs_changed(removed);
        self.aprs_bulletins_purge();
        self.aprs_objects_purge();
    }

    /// Programmstart: bei eingeschaltetem APRS die Tabelle aus der Ablage
    /// aufbauen, das stündliche Aufräumen planen, offene Nachrichten laden
    /// und die Bake starten (der Bakenstatus geht immer hinaus).
    pub(super) fn aprs_start(&mut self) {
        if self.settings.aprs.enabled {
            self.aprs_enable();
        }
        self.aprs_msgs_reload();
        self.aprs_bulletins_reload();
        self.aprs_objects_reload();
        self.aprs_beacon_update();
        self.aprs_net_update(false);
    }

    /// Neue Einstellungen (`ApplySettings`): Einschalten baut die Tabelle neu
    /// auf, Ausschalten beendet das Aufräumen und verwirft vorgemerkte
    /// Meldungen, eine andere Aufbewahrung räumt sofort auf. Bake und
    /// Warteschlange folgen dem Schalter und dem Rufzeichen.
    pub(super) fn aprs_settings_changed(&mut self, old: &AprsSettings) {
        let new = &self.settings.aprs;
        match (old.enabled, new.enabled) {
            (false, true) => self.aprs_enable(),
            (true, false) => {
                self.aprs.emergency = AprsEmergencyRun::default();
                self.aprs.purge_at = None;
                self.aprs.pending.clear();
                self.aprs.flush_at = None;
            }
            (true, true) => {
                let purge = keep_ms(old) != keep_ms(new);
                if old.ignored != new.ignored {
                    self.aprs_ignored_changed(old);
                }
                if purge {
                    self.aprs_purge();
                }
            }
            _ => {}
        }
        self.aprs_msgs_reload();
        self.aprs_bulletins_reload();
        self.aprs_objects_reload();
        self.aprs_beacon_settings(old);
        self.aprs_net_update(false);
    }

    /// Andere Ignorierliste: Ignorierte sofort entfernen. Ist ein Eintrag
    /// weggefallen, kommt dessen Station aus der Ablage zurück.
    fn aprs_ignored_changed(&mut self, old: &AprsSettings) {
        let new = self.settings.aprs.clone();
        let own = self.aprs_own_call();
        let removed =
            (self.aprs.table).remove_senders(|src| new.ignores(src) && own.as_deref() != Some(src));
        self.aprs_changed(removed);
        self.aprs_emergency_drop_ignored();
        if old.ignored.iter().any(|e| !new.ignored.contains(e)) {
            // Der Wiederaufbau verwirft vorgemerkte Meldungen.
            self.aprs_flush(self.now_ms());
            self.aprs_replay();
        }
    }

    fn aprs_enable(&mut self) {
        self.aprs.purge_at = Some(self.now_ms() + PURGE_EVERY_MS);
        self.aprs_replay();
    }

    /// Tabelle aus den gespeicherten Frames neu aufbauen (ohne Nachrichtenpfad,
    /// ohne ack) und das Ergebnis als ein `AprsStations` melden. Ohne Ablage
    /// oder bei einem Lesefehler bleibt die bisherige Tabelle.
    fn aprs_replay(&mut self) {
        let since = wall_now() - keep_ms(&self.settings.aprs);
        let Some(rows) = self.aprs.store.as_ref().map(|st| st.frames_since(since)) else {
            return;
        };
        let Some(rows) = self.aprs_store_result(rows) else {
            return;
        };
        let old = std::mem::take(&mut self.aprs.table);
        let mut table = StationTable::new();
        for row in rows {
            let Some(pkt) = decode_aprs_row(&row) else {
                continue;
            };
            if self.aprs_ignores(&pkt.src) {
                continue;
            }
            table.apply(&pkt, row.port, row.ts_ms);
        }
        let removed: Vec<String> = old
            .all()
            .filter(|s| table.get(&s.key).is_none())
            .map(|s| s.key.clone())
            .collect();
        let stations: Vec<_> = table.all().cloned().collect();
        self.aprs.table = table;
        self.aprs.pending.clear();
        self.aprs.flush_at = None;
        self.aprs.last_flush = Some(self.now_ms());
        self.emit(Event::AprsStations { stations, removed });
    }

    /// `Command::AprsReload`: die Ablage wurde ersetzt (Einspielen). Bei
    /// eingeschaltetem APRS die Tabelle neu aufbauen; die Warteschlange immer
    /// neu laden, auch bei gleichem Rufzeichen, damit keine veralteten
    /// Nachrichten hinausgehen oder eingespielte Zeilen überschreiben.
    pub(super) fn aprs_reload(&mut self) -> Result<super::CommandReply, String> {
        if self.settings.aprs.enabled {
            self.aprs_replay();
        }
        self.aprs_msgs_load(true);
        self.aprs_beacon_update();
        Ok(super::CommandReply::None)
    }

    /// `Command::AprsStations`: alle bekannten Stationen.
    pub(super) fn aprs_stations(&self) -> Vec<hamterm_aprs::stations::Station> {
        self.aprs.table.all().cloned().collect()
    }

    /// `Command::AprsTrackFrames`: (ms, Rohframe) je Spurpunkt.
    pub(super) fn aprs_track_frames(&self, key: &str) -> Vec<(i64, String)> {
        self.aprs.table.track_frames(key)
    }
}

#[cfg(test)]
pub(super) mod testkit {
    //! Bausteine für die APRS-Tests der Engine (Empfang, Bake, Nachrichten).

    use std::sync::{Arc, Mutex};

    use hamterm_aprs::stations::Station;
    use hamterm_ax25::{Address, Digi, LinkParams};
    use tokio::sync::{broadcast, mpsc};

    use super::super::aprs_net::NetMsg;
    use super::super::state::Port;
    use super::*;
    use crate::aprs_is::{NetCmd, NetConfig, NetEvent, NetHandle};
    use crate::engine::{OwnBulletin, OwnObject};
    use crate::settings::{PortKind, PortSettings, Settings};
    use crate::store::aprs::{AprsFrameRow, AprsMsgRow, AprsRoute};

    pub const P1: PortId = PortId(1);
    pub const P2: PortId = PortId(2);

    /// Ablage im Speicher; Inhalte gemeinsam mit dem Test.
    #[derive(Clone, Default)]
    pub struct Fake {
        pub frames: Arc<Mutex<Vec<AprsFrameRow>>>,
        pub purged: Arc<Mutex<Vec<i64>>>,
        pub msgs: Arc<Mutex<Vec<AprsMsgRow>>>,
        /// `msgs` liefert einen Lesefehler.
        pub fail_msgs: Arc<Mutex<bool>>,
        /// Umschalter: (eigenes Rufzeichen, Gegenstation, Weg).
        pub routes: Arc<Mutex<Vec<(String, String, AprsRoute)>>>,
        /// Eigene Bulletins.
        pub own: Arc<Mutex<Vec<OwnBulletin>>>,
        /// Eigene Objekte.
        pub objects: Arc<Mutex<Vec<OwnObject>>>,
    }

    impl AprsStore for Fake {
        fn add_frame(&self, ts_ms: i64, port: u32, raw: &[u8]) -> Result<(), String> {
            self.frames.lock().unwrap().push(AprsFrameRow {
                ts_ms,
                port,
                raw: raw.to_vec(),
            });
            Ok(())
        }
        fn frames_since(&self, since_ms: i64) -> Result<Vec<AprsFrameRow>, String> {
            let f = self.frames.lock().unwrap();
            Ok(f.iter().filter(|r| r.ts_ms >= since_ms).cloned().collect())
        }
        fn purge_frames(&self, before_ms: i64) -> Result<usize, String> {
            self.purged.lock().unwrap().push(before_ms);
            let mut f = self.frames.lock().unwrap();
            let n = f.len();
            f.retain(|r| r.ts_ms >= before_ms);
            Ok(n - f.len())
        }
        fn msg_insert(&self, m: &AprsMsgRow) -> Result<i64, String> {
            let mut v = self.msgs.lock().unwrap();
            let id = v.iter().map(|r| r.id).max().unwrap_or(0) + 1;
            v.push(AprsMsgRow { id, ..m.clone() });
            Ok(id)
        }
        fn msg_update(&self, m: &AprsMsgRow) -> Result<(), String> {
            let mut v = self.msgs.lock().unwrap();
            match v.iter_mut().find(|r| r.id == m.id) {
                Some(r) => {
                    *r = m.clone();
                    Ok(())
                }
                None => Err(format!("Nachricht {} fehlt", m.id)),
            }
        }
        fn msgs(&self, own_call: &str) -> Result<Vec<AprsMsgRow>, String> {
            if *self.fail_msgs.lock().unwrap() {
                return Err("Lesefehler".into());
            }
            let v = self.msgs.lock().unwrap();
            Ok(v.iter()
                .filter(|r| r.own_call == own_call)
                .cloned()
                .collect())
        }
        fn bulletin_heard(
            &self,
            own_call: &str,
            peer: &str,
            text: &str,
            since_ms: i64,
            now_ms: i64,
            port: u32,
        ) -> Result<Option<AprsMsgRow>, String> {
            let mut v = self.msgs.lock().unwrap();
            Ok(v.iter_mut()
                .find(|r| {
                    r.bulletin
                        && r.own_call == own_call
                        && r.peer == peer
                        && r.text == text
                        && r.done_ms.unwrap_or(r.created_ms) >= since_ms
                })
                .map(|r| {
                    r.done_ms = Some(now_ms);
                    if r.port == hamterm_aprs::stations::NET_PORT {
                        r.port = port;
                    }
                    r.clone()
                }))
        }
        fn msg_seen_in(
            &self,
            own_call: &str,
            peer: &str,
            number: Option<&str>,
            text: &str,
            since_ms: i64,
        ) -> Result<bool, String> {
            let v = self.msgs.lock().unwrap();
            Ok(v.iter().any(|r| {
                r.own_call == own_call
                    && r.peer == peer
                    && !r.outgoing
                    && r.number.as_deref() == number
                    && r.text == text
                    && r.created_ms >= since_ms
            }))
        }
        fn delete_peer(&self, own_call: &str, peer: &str) -> Result<(), String> {
            self.msgs
                .lock()
                .unwrap()
                .retain(|r| !(r.own_call == own_call && r.peer == peer));
            let peer = peer.to_ascii_uppercase();
            self.routes
                .lock()
                .unwrap()
                .retain(|r| !(r.0 == own_call && r.1 == peer));
            Ok(())
        }
        fn own_bulletins(&self, own_call: &str) -> Result<Vec<OwnBulletin>, String> {
            let v = self.own.lock().unwrap();
            Ok(v.iter()
                .filter(|b| b.own_call == own_call)
                .cloned()
                .collect())
        }
        fn own_bulletin_save(&self, b: &OwnBulletin) -> Result<i64, String> {
            let mut v = self.own.lock().unwrap();
            if let Some(x) = v.iter_mut().find(|x| x.id == b.id) {
                *x = b.clone();
                return Ok(b.id);
            }
            let id = v.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            v.push(OwnBulletin { id, ..b.clone() });
            Ok(id)
        }
        fn own_bulletin_delete(&self, id: i64) -> Result<(), String> {
            self.own.lock().unwrap().retain(|b| b.id != id);
            Ok(())
        }
        fn own_objects(&self, own_call: &str) -> Result<Vec<OwnObject>, String> {
            let v = self.objects.lock().unwrap();
            Ok(v.iter()
                .filter(|o| o.own_call == own_call)
                .cloned()
                .collect())
        }
        fn own_object_save(&self, o: &OwnObject) -> Result<i64, String> {
            let mut v = self.objects.lock().unwrap();
            if let Some(x) = v.iter_mut().find(|x| x.id == o.id) {
                *x = o.clone();
                return Ok(o.id);
            }
            let id = v.iter().map(|x| x.id).max().unwrap_or(0) + 1;
            v.push(OwnObject { id, ..o.clone() });
            Ok(id)
        }
        fn own_object_delete(&self, id: i64) -> Result<(), String> {
            self.objects.lock().unwrap().retain(|o| o.id != id);
            Ok(())
        }
        fn routes(&self, own_call: &str) -> Result<Vec<(String, AprsRoute)>, String> {
            let v = self.routes.lock().unwrap();
            Ok(v.iter()
                .filter(|r| r.0 == own_call)
                .map(|r| (r.1.clone(), r.2))
                .collect())
        }
        fn set_route(&self, own_call: &str, peer: &str, route: AprsRoute) -> Result<(), String> {
            let mut v = self.routes.lock().unwrap();
            v.retain(|r| !(r.0 == own_call && r.1 == peer));
            if route != AprsRoute::Auto {
                v.push((own_call.into(), peer.into(), route));
            }
            Ok(())
        }
    }

    /// Port ohne Socket; gesendete Frames landen im zurückgegebenen Empfänger.
    pub fn port_wire(id: PortId) -> (Port, mpsc::Receiver<Vec<u8>>) {
        let (tx, wire) = mpsc::channel(256);
        let port = Port {
            cfg: PortSettings {
                id,
                name: format!("Funk {}", id.0),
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
            tx: crate::engine::state::PortTx::Frames(tx),
            live: None,
            generation: 1,
            forwarder: tokio::spawn(async {}),
            up: true,
            failed: false,
            last_error: None,
            reconnecting: None,
        };
        (port, wire)
    }

    /// Engine für OE2WAO (APRS als OE2WAO-9) mit APRS-Empfang auf Port 1.
    pub fn engine() -> (Engine, broadcast::Receiver<Event>, Fake) {
        let mut s = Settings::default();
        s.set_single_call_on("OE2WAO", 1, P1);
        s.aprs.enabled = true;
        s.aprs.profile = s.calls[0].profiles[0].id;
        s.aprs.ssid = 9;
        s.aprs.rx_ports = vec![P1.0];
        let (tx, events) = broadcast::channel(4096);
        let mut e = Engine::new(s, tx, None, None);
        e.ports.insert(P1, port_wire(P1).0);
        e.ports.insert(P2, port_wire(P2).0);
        let fake = Fake::default();
        e.aprs.store = Some(Box::new(fake.clone()));
        (e, events, fake)
    }

    /// Vollständig eingerichtete Engine: APRS als OE2WAO auf Port 1
    /// (empfangen und senden), Position 47°48,10' N 13°02,69' O, Pfad
    /// WIDE2-1, Kommentar „hamterm“. Port 2 ist dem Rufzeichen zugeordnet,
    /// aber ohne APRS. Gestartet ist noch nichts (`aprs_start` fehlt).
    pub struct Tx {
        pub e: Engine,
        pub ev: broadcast::Receiver<Event>,
        pub fake: Fake,
        pub wire1: mpsc::Receiver<Vec<u8>>,
        pub wire2: mpsc::Receiver<Vec<u8>>,
    }

    pub fn tx_engine() -> Tx {
        let mut s = Settings::default();
        s.set_single_call_on("OE2WAO", 0, P1);
        for p in &mut s.calls[0].profiles {
            p.ports.push(P2.0);
        }
        let a = &mut s.aprs;
        a.enabled = true;
        a.profile = s.calls[0].profiles[0].id;
        a.ssid = 0;
        a.lat = Some(47.8017);
        a.lon = Some(13.04483);
        a.comment = "hamterm".into();
        a.path = "WIDE2-1".into();
        a.rx_ports = vec![P1.0, P2.0];
        a.tx_ports = vec![P1.0];
        let (tx, ev) = broadcast::channel(4096);
        let mut e = Engine::new(s, tx, None, None);
        let (p1, wire1) = port_wire(P1);
        let (p2, wire2) = port_wire(P2);
        e.ports.insert(P1, p1);
        e.ports.insert(P2, p2);
        let fake = Fake::default();
        e.aprs.store = Some(Box::new(fake.clone()));
        Tx {
            e,
            ev,
            fake,
            wire1,
            wire2,
        }
    }

    pub fn call(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    /// APRS-Frame `src>APRS,digis:info`; `*` am Digi = wiederholt.
    pub fn aprs_frame(src: &str, digis: &[&str], info: &str) -> Frame {
        Frame {
            addr: Address {
                dest: call("APRS"),
                src: call(src),
                digis: digis
                    .iter()
                    .map(|d| Digi {
                        call: call(d.trim_end_matches('*')),
                        repeated: d.ends_with('*'),
                    })
                    .collect(),
                command: true,
            },
            control: Control::UI { pf: false },
            pid: Some(0xF0),
            info: info.as_bytes().to_vec(),
        }
    }

    pub fn pos_info(lat_min: &str) -> String {
        format!("!47{lat_min}N/01302.69E-Test")
    }

    /// Engine-Zeit bis `at` vorstellen und `tick` laufen lassen.
    pub async fn run_to(e: &mut Engine, at: u64) {
        let now = e.now_ms();
        if at > now {
            tokio::time::advance(std::time::Duration::from_millis(at - now)).await;
        }
        e.tick();
    }

    /// Wie `run_to`, `ms` ab jetzt.
    pub async fn run_in(e: &mut Engine, ms: u64) {
        let at = e.now_ms() + ms;
        run_to(e, at).await;
    }

    pub fn rx(e: &mut Engine, port: PortId, f: &Frame) {
        e.on_frame(port, f.encode());
    }

    /// Ignorierliste setzen wie aus den Einstellungen.
    pub fn ignore(e: &mut Engine, calls: &[&str]) {
        let old = e.settings.aprs.clone();
        e.settings.aprs.ignored = calls.iter().map(|c| c.to_string()).collect();
        e.aprs_settings_changed(&old);
    }

    /// Gesendete Frames im TNC2-Format.
    pub fn sent(wire: &mut mpsc::Receiver<Vec<u8>>) -> Vec<String> {
        std::iter::from_fn(|| wire.try_recv().ok())
            .map(|r| {
                let f = Frame::decode(&r).unwrap();
                assert_eq!(f.control, Control::UI { pf: false });
                assert_eq!(f.pid, Some(0xF0));
                hamterm_aprs::tnc2(
                    &f.addr.src.to_string(),
                    &f.addr.dest.to_string(),
                    &path_of(&f),
                    &f.info,
                )
            })
            .collect()
    }

    pub fn station_events(rx: &mut broadcast::Receiver<Event>) -> Vec<(Vec<Station>, Vec<String>)> {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|e| match e {
                Event::AprsStations { stations, removed } => Some((stations, removed)),
                _ => None,
            })
            .collect()
    }

    pub fn keys(st: &[Station]) -> Vec<&str> {
        st.iter().map(|s| s.key.as_str()).collect()
    }

    /// Gestartete NET-Clients: Einstellungen und Empfänger der Befehle.
    pub type Spawned = Arc<Mutex<Vec<(NetConfig, mpsc::UnboundedReceiver<NetCmd>)>>>;

    /// Ersetzt den NET-Client durch einen Ersatz, der nur aufzeichnet.
    pub fn fake_net(e: &mut Engine) -> Spawned {
        let spawned = Spawned::default();
        let rec = spawned.clone();
        e.aprs.net.spawn = Box::new(move |cfg| {
            let (cmd, rx) = mpsc::unbounded_channel();
            let (_ev_tx, events) = mpsc::unbounded_channel();
            rec.lock().unwrap().push((cfg, rx));
            NetHandle { cmd, events }
        });
        spawned
    }

    /// Ereignis des laufenden NET-Clients.
    pub fn feed(e: &mut Engine, event: NetEvent) {
        let generation = e.aprs.net.generation;
        e.aprs_net_msg(NetMsg { generation, event });
    }

    /// Verbunden und angemeldet (`verified`).
    pub fn net_up(e: &mut Engine, verified: bool) {
        feed(
            e,
            NetEvent::Up {
                addr: "a:1".into(),
                verified,
            },
        );
    }

    /// Bisher an Client `i` gegebene Befehle.
    pub fn cmds(spawned: &Spawned, i: usize) -> Vec<NetCmd> {
        let mut s = spawned.lock().unwrap();
        std::iter::from_fn(|| s[i].1.try_recv().ok()).collect()
    }

    /// Nur die gesendeten Zeilen an Client `i`.
    pub fn net_lines(spawned: &Spawned, i: usize) -> Vec<String> {
        cmds(spawned, i)
            .into_iter()
            .filter_map(|c| match c {
                NetCmd::Line(l) => Some(l),
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use hamterm_aprs::stations::Via;

    use super::testkit::*;
    use super::*;
    use crate::monitor::Dir;
    use crate::store::aprs::AprsFrameRow;

    #[tokio::test(start_paused = true)]
    async fn ignoring_hides_station_and_objects_until_removed() {
        let mut t = tx_engine();
        let obj = ";TREFFEN  *251200z4748.10N/01302.69E-Info";
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE0AAA-7", &[], &pos_info("48.10")),
        );
        rx(&mut t.e, P1, &aprs_frame("OE0AAA", &[], obj));
        rx(&mut t.e, P1, &aprs_frame("OE0BBB", &[], &pos_info("48.20")));
        run_in(&mut t.e, 1000).await;
        station_events(&mut t.ev);
        let known = |e: &Engine| {
            e.aprs_stations()
                .iter()
                .map(|s| s.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(known(&t.e), ["OE0AAA-7", "OE0BBB", "obj:TREFFEN"]);

        ignore(&mut t.e, &["OE0AAA"]);
        assert_eq!(known(&t.e), ["OE0BBB"]);
        run_in(&mut t.e, 1000).await;
        let gone: Vec<String> = station_events(&mut t.ev)
            .into_iter()
            .flat_map(|e| e.1)
            .collect();
        assert_eq!(gone, ["OE0AAA-7", "obj:TREFFEN"]);

        // Neues kommt weder in die Tabelle noch in die Ablage, auch nicht beim
        // Neuaufbau und nicht als Fremdpaket eines Gateways.
        let stored = t.fake.frames.lock().unwrap().len();
        rx(
            &mut t.e,
            P1,
            &aprs_frame("OE0AAA-9", &[], &pos_info("48.30")),
        );
        let inner = format!("}}OE0AAA-5>APRS,TCPIP,OE0XBB*:{}", pos_info("48.40"));
        rx(&mut t.e, P1, &aprs_frame("OE0XBB", &[], &inner));
        t.e.aprs_net_rx(b"OE0AAA-6>APRS,TCPIP*:!4748.10N/01302.69E-Test");
        t.e.aprs_reload().unwrap();
        assert_eq!(known(&t.e), ["OE0BBB"]);
        assert_eq!(t.fake.frames.lock().unwrap().len(), stored);

        // Eintrag entfernt: das davor Gehörte ist wieder da.
        ignore(&mut t.e, &[]);
        assert_eq!(known(&t.e), ["OE0AAA-7", "OE0BBB", "obj:TREFFEN"]);
    }

    #[tokio::test(start_paused = true)]
    async fn own_station_is_never_ignored() {
        let mut t = tx_engine();
        ignore(&mut t.e, &["OE2WAO"]);
        assert!(!t.e.aprs_ignores("OE2WAO"));
        assert!(t.e.aprs_ignores("OE2WAO-9"));
    }

    #[tokio::test(start_paused = true)]
    async fn rx_position_creates_station_event() {
        let (mut e, mut ev, fake) = engine();
        rx(&mut e, P1, &aprs_frame("OE2ABC", &[], &pos_info("48.10")));
        let got = station_events(&mut ev);
        assert_eq!(got.len(), 1, "erste Änderung sofort");
        assert_eq!(keys(&got[0].0), ["OE2ABC"]);
        assert!(got[0].0[0].pos.is_some());
        assert_eq!(got[0].0[0].port, 1);
        assert_eq!(fake.frames.lock().unwrap().len(), 1);

        // Weitere Änderungen innerhalb von 500 ms gehen gebündelt hinaus.
        rx(&mut e, P1, &aprs_frame("OE2XYZ", &[], &pos_info("48.20")));
        rx(&mut e, P1, &aprs_frame("OE2DEF", &[], ">Status"));
        assert!(station_events(&mut ev).is_empty());
        let due = e.next_deadline().unwrap();
        assert!(due <= e.now_ms() + FLUSH_EVERY_MS);
        tokio::time::advance(Duration::from_millis(FLUSH_EVERY_MS)).await;
        e.tick();
        let got = station_events(&mut ev);
        assert_eq!(got.len(), 1);
        assert_eq!(keys(&got[0].0), ["OE2DEF", "OE2XYZ"]);
        assert!(got[0].1.is_empty());
        assert_eq!(e.aprs_stations().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn rx_ignored_when_disabled_or_port_not_in_rx_ports() {
        let (mut e, mut ev, fake) = engine();
        // Port 2 ohne „APRS empfangen“.
        rx(&mut e, P2, &aprs_frame("OE2ABC", &[], &pos_info("48.10")));
        // Kein UI-Frame bzw. andere PID.
        let mut f = aprs_frame("OE2ABC", &[], &pos_info("48.11"));
        f.pid = Some(0xCF);
        rx(&mut e, P1, &f);
        f.pid = Some(0xF0);
        f.control = Control::I {
            ns: 0,
            nr: 0,
            p: false,
        };
        rx(&mut e, P1, &f);
        // APRS aus.
        e.settings.aprs.enabled = false;
        rx(&mut e, P1, &aprs_frame("OE2ABC", &[], &pos_info("48.12")));
        assert!(station_events(&mut ev).is_empty());
        assert!(fake.frames.lock().unwrap().is_empty());
        assert!(e.aprs_stations().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn rx_digi_copy_dropped_and_not_stored() {
        let (mut e, mut ev, fake) = engine();
        let info = pos_info("48.10");
        rx(&mut e, P1, &aprs_frame("OE2ABC", &["WIDE2-2"], &info));
        tokio::time::advance(Duration::from_secs(5)).await;
        rx(
            &mut e,
            P1,
            &aprs_frame("OE2ABC", &["OE2XZR-10*", "WIDE2-1"], &info),
        );
        assert_eq!(fake.frames.lock().unwrap().len(), 1);
        assert_eq!(station_events(&mut ev).len(), 1);
        let st = &e.aprs_stations()[0];
        assert_eq!(st.raw.len(), 1);
        assert_eq!(st.path, "WIDE2-2");
    }

    #[tokio::test(start_paused = true)]
    async fn rx_frame_with_unrepeated_digi_still_parsed() {
        let (mut e, mut ev, fake) = engine();
        rx(
            &mut e,
            P1,
            &aprs_frame("OE2ABC", &["WIDE2-1"], &pos_info("48.10")),
        );
        let got = station_events(&mut ev);
        assert_eq!(keys(&got[0].0), ["OE2ABC"]);
        assert_eq!(got[0].0[0].via, Via::Direct);
        assert_eq!(got[0].0[0].path, "WIDE2-1");
        assert_eq!(fake.frames.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn own_echo_noted_not_station_message() {
        let (mut e, mut ev, fake) = engine();
        // Eigene Station ist bekannt (später über die Sendefunktion).
        let own = parse("OE2WAO-9", "APHMTM", &[], pos_info("48.10").as_bytes());
        e.aprs.table.apply(&own, 1, wall_now());
        // Echo der eigenen Bake und eine eigene Nachricht über einen Digi.
        let echo = aprs_frame("OE2WAO-9", &["OE2XZR-10*", "WIDE2*"], &pos_info("48.10"));
        rx(&mut e, P1, &echo);
        let st = e.aprs.table.get("OE2WAO-9").unwrap();
        assert_eq!(
            st.echo_by.as_deref(),
            Some("WIDE2"),
            "letzter wiederholter Hop"
        );
        let msg = aprs_frame("OE2WAO-9", &["OE2XZR-10*"], ":OE2ABC   :Hallo{1");
        rx(&mut e, P1, &msg);
        assert!(fake.frames.lock().unwrap().is_empty(), "nichts gespeichert");
        let st = e.aprs.table.get("OE2WAO-9").unwrap();
        assert_eq!(st.echo_by.as_deref(), Some("OE2XZR-10"));
        assert_eq!(st.raw.len(), 1, "nicht als Paket übernommen");
        assert_eq!(e.aprs_stations().len(), 1);
        let got = station_events(&mut ev);
        assert_eq!(keys(&got[0].0), ["OE2WAO-9"]);

        // Andere SSID desselben Rufzeichens ist eine fremde Station.
        rx(&mut e, P1, &aprs_frame("OE2WAO-1", &[], &pos_info("48.10")));
        assert_eq!(fake.frames.lock().unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn replay_on_start_rebuilds_table() {
        let (mut e, mut ev, fake) = engine();
        let now = wall_now();
        let row = |ago_h: i64, src: &str, info: &str| AprsFrameRow {
            ts_ms: now - ago_h * 3_600_000,
            port: 1,
            raw: aprs_frame(src, &["OE2XZR-10*"], info).encode(),
        };
        fake.frames.lock().unwrap().extend([
            row(30, "OLD", &pos_info("48.10")),
            row(3, "OE2ABC", &pos_info("48.10")),
            row(2, "OE2ABC", &pos_info("48.20")),
            row(1, "OE2XYZ", ":OE2WAO-9 :Hallo{1"),
            AprsFrameRow {
                ts_ms: now,
                port: 1,
                raw: vec![1, 2, 3],
            },
        ]);
        e.aprs_start();
        let got = station_events(&mut ev);
        assert_eq!(got.len(), 1, "ein gebündeltes Ereignis");
        assert_eq!(keys(&got[0].0), ["OE2ABC", "OE2XYZ"]);
        let abc = e.aprs.table.get("OE2ABC").unwrap();
        assert_eq!(abc.track.len(), 2);
        assert_eq!(abc.last_ms, now - 2 * 3_600_000);
        let frames = e.aprs_track_frames("OE2ABC");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].0, now - 3 * 3_600_000);
        assert!(frames[0].1.starts_with("OE2ABC>APRS"), "{}", frames[0].1);
        assert!(frames[1].1.contains("4748.20N"), "{}", frames[1].1);
        // Gesendet wird beim Wiederaufbau nichts (kein ack).
        assert!(e.next_deadline().is_some_and(|d| d > e.now_ms() + 1000));

        // Ausschalten und wieder ein: neu aufgebaut, nicht verdoppelt.
        let old = e.settings.aprs.clone();
        e.settings.aprs.enabled = false;
        e.aprs_settings_changed(&old);
        assert_eq!(e.next_deadline(), None);
        let old = e.settings.aprs.clone();
        e.settings.aprs.enabled = true;
        e.aprs_settings_changed(&old);
        let got = station_events(&mut ev);
        assert_eq!(got.len(), 1);
        assert_eq!(e.aprs.table.get("OE2ABC").unwrap().track.len(), 2);
    }

    /// Verweis des einzigen empfangenen Monitor-Eintrags.
    fn monitored(ev: &mut tokio::sync::broadcast::Receiver<Event>) -> Option<MonitorAprs> {
        let got: Vec<_> = std::iter::from_fn(|| ev.try_recv().ok())
            .filter_map(|e| match e {
                Event::Monitor(m) if m.dir == Dir::Rx => Some(m.aprs),
                _ => None,
            })
            .collect();
        assert_eq!(got.len(), 1, "ein Monitor-Eintrag");
        got.into_iter().next().unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn monitor_entry_of_unchanged_position_refers_to_existing_point() {
        let (mut e, mut ev, _fake) = engine();
        let beacon = aprs_frame("OE2ABC", &[], &pos_info("48.10"));
        rx(&mut e, P1, &beacon);
        let first = monitored(&mut ev).expect("erster Punkt");
        // Nach Ablauf des Dupe-Filters dieselbe Bake noch einmal.
        tokio::time::advance(Duration::from_secs(120)).await;
        rx(&mut e, P1, &beacon);
        assert_eq!(monitored(&mut ev), Some(first));
        assert_eq!(e.aprs.table.get("OE2ABC").unwrap().track.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn monitor_entry_of_first_rf_copy_after_net() {
        let (mut e, mut ev, _fake) = engine();
        let info = pos_info("48.10");
        e.aprs_net_rx(format!("OE2ABC>APRS,TCPIP*:{info}").as_bytes());
        let ms = e.aprs.table.get("OE2ABC").unwrap().track[0].ms;
        let f = aprs_frame("OE2ABC", &[], &info);
        rx(&mut e, P1, &f);
        let got = monitored(&mut ev).expect("Verweis auf den NET-Punkt");
        assert_eq!((got.key.as_str(), got.ms), ("OE2ABC", ms));
        // Weitere Funk-Kopien bleiben Doppel.
        rx(&mut e, P1, &f);
        assert_eq!(monitored(&mut ev), None);
    }

    #[tokio::test(start_paused = true)]
    async fn monitor_entry_points_to_track_point() {
        let (mut e, mut ev, _fake) = engine();
        let beacon = aprs_frame("OE2ABC", &[], &pos_info("48.10"));
        rx(&mut e, P1, &beacon);
        let got = monitored(&mut ev).expect("Verweis auf den Spurpunkt");
        assert_eq!(got.key, "OE2ABC");
        let last = e.aprs.table.get("OE2ABC").unwrap().track.last().unwrap().ms;
        assert_eq!(got.ms, last);
        // Doppel.
        rx(&mut e, P1, &beacon);
        assert_eq!(monitored(&mut ev), None);
        // Ohne Position.
        rx(&mut e, P1, &aprs_frame("OE2ABC", &[], ">Status"));
        assert_eq!(monitored(&mut ev), None);
        // APRS aus.
        e.settings.aprs.enabled = false;
        rx(&mut e, P1, &aprs_frame("OE2XYZ", &[], &pos_info("48.20")));
        assert_eq!(monitored(&mut ev), None);
    }

    #[tokio::test(start_paused = true)]
    async fn purge_hourly_and_on_shorter_keep() {
        let (mut e, mut ev, fake) = engine();
        // Ungültige Aufbewahrung gilt als 24 h.
        e.settings.aprs.keep_hours = 5;
        let now = wall_now();
        fake.frames.lock().unwrap().push(AprsFrameRow {
            ts_ms: now - 10 * 3_600_000,
            port: 1,
            raw: aprs_frame("OE2ABC", &[], &pos_info("48.10")).encode(),
        });
        e.aprs_start();
        assert_eq!(keys(&station_events(&mut ev)[0].0), ["OE2ABC"]);

        tokio::time::advance(Duration::from_millis(PURGE_EVERY_MS)).await;
        e.tick();
        let cut = fake.purged.lock().unwrap()[0];
        assert!((cut - (wall_now() - 24 * 3_600_000)).abs() < 5_000);
        assert!(e.aprs.table.get("OE2ABC").is_some());

        // Kürzere Aufbewahrung räumt sofort auf.
        let old = e.settings.aprs.clone();
        e.settings.aprs.keep_hours = 6;
        e.aprs_settings_changed(&old);
        assert!(e.aprs.table.get("OE2ABC").is_none());
        assert!(fake.frames.lock().unwrap().is_empty());
        let got = station_events(&mut ev);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1, ["OE2ABC"]);
    }

    /// Abnahme: 50 000 Positionsframes in unter 3 s (Release-Lauf:
    /// `cargo test --release -p hamterm-app replay_50k -- --ignored`).
    #[tokio::test(start_paused = true)]
    #[ignore]
    async fn replay_50k_frames_budget() {
        let (mut e, mut ev, fake) = engine();
        let now = wall_now();
        {
            let mut f = fake.frames.lock().unwrap();
            for i in 0..50_000i64 {
                let src = format!("OE{}ABC-{}", i % 10, i % 16);
                let info = format!("!47{:02}.{:02}N/01302.69E-Test {i}", 10 + i % 40, i % 60);
                f.push(AprsFrameRow {
                    ts_ms: now - 86_000_000 + i * 1_000,
                    port: 1,
                    raw: aprs_frame(&src, &["OE2XZR-10*", "WIDE2-1"], &info).encode(),
                });
            }
        }
        let t = std::time::Instant::now();
        e.aprs_start();
        let took = t.elapsed();
        assert_eq!(station_events(&mut ev).len(), 1);
        assert_eq!(e.aprs_stations().len(), 80);
        eprintln!("Wiederaufbau 50 000 Frames: {took:?}");
        assert!(took < Duration::from_secs(3), "{took:?}");
    }
}
