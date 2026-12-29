//! Verbindungsprotokoll: ein Eintrag je Sitzung; Besuche (über die
//! Gegenstelle erreichte Stationen) in einer eigenen Tabelle.

use std::collections::{HashMap, HashSet};

use hamterm_aprs::{EmergencyKind, Position};
use hamterm_ax25::Callsign;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Row};
use serde::{Deserialize, Serialize};

use super::stations::normalize;
use super::{map_err, Store};
use crate::engine::{AprsEmergency, BulletinSent, ObjectSent};

/// `last_ms` = letzte bekannte Zeit der Sitzung (Grundlage für das Ende
/// bei Programmende).
pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    started_ms INTEGER NOT NULL,
    connected_ms INTEGER,
    ended_ms INTEGER,
    last_ms INTEGER NOT NULL,
    local TEXT NOT NULL,
    remote TEXT NOT NULL,
    via TEXT NOT NULL DEFAULT '',
    incoming INTEGER NOT NULL,
    port_id INTEGER NOT NULL,
    port_name TEXT NOT NULL DEFAULT '',
    rx_bytes INTEGER NOT NULL DEFAULT 0,
    tx_bytes INTEGER NOT NULL DEFAULT 0,
    end_reason TEXT
);
CREATE INDEX IF NOT EXISTS log_started ON log (started_ms);
CREATE INDEX IF NOT EXISTS log_remote ON log (remote);
CREATE TABLE IF NOT EXISTS log_visits (
    log_id INTEGER NOT NULL,
    call TEXT NOT NULL,
    at_ms INTEGER NOT NULL,
    PRIMARY KEY (log_id, call)
);
CREATE INDEX IF NOT EXISTS log_visits_call ON log_visits (call);";

/// Später ergänzte Spalten (0.10.0): Text und Position eines APRS-Notfalls.
pub(super) const LATE_COLUMNS: &[(&str, &str)] = &[
    ("note", "TEXT NOT NULL DEFAULT ''"),
    ("lat", "REAL"),
    ("lon", "REAL"),
];

/// Standard für `LogFilter.limit == 0`.
const DEFAULT_LIMIT: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndReason {
    Local,
    Remote,
    Timeout,
    Refused,
    /// Eingehender Verbindungswunsch von uns abgewiesen.
    Rejected,
    Aborted,
    Shutdown,
    /// Keine Verbindung: Notfallmeldung über APRS empfangen.
    Emergency,
    /// Keine Verbindung: Probealarm über APRS empfangen.
    TestAlarm,
    /// Keine Verbindung: eigenes APRS-Bulletin gesendet.
    Bulletin,
    /// Keine Verbindung: eigenes APRS-Objekt gesetzt oder geändert.
    Object,
    /// Keine Verbindung: eigenes APRS-Objekt gelöscht.
    ObjectRemoved,
    /// Unbekannter Wert in der Datenbank (beschädigt o. Ä.): beendet, Grund
    /// unbekannt – nie „läuft“.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewLogEntry {
    pub started_ms: i64,
    pub local: String,
    pub remote: String,
    pub via: Vec<String>,
    pub incoming: bool,
    pub port_id: u32,
    pub port_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: i64,
    pub started_ms: i64,
    pub connected_ms: Option<i64>,
    pub ended_ms: Option<i64>,
    pub local: String,
    pub remote: String,
    pub via: Vec<String>,
    pub visits: Vec<String>,
    pub incoming: bool,
    pub port_id: u32,
    pub port_name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    /// `None` = Sitzung läuft noch.
    pub end: Option<EndReason>,
    /// Text einer Notfallmeldung bzw. eines Bulletins, sonst leer.
    #[serde(default)]
    pub note: String,
    /// Position einer Notfallmeldung.
    #[serde(default)]
    pub pos: Option<Position>,
}

/// Alle Felder dürfen in JSON fehlen (Standardwerte).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct LogFilter {
    pub call: String,
    /// Eigenes Grundrufzeichen (`local`, beliebige SSID); leer = alle.
    pub own_call: String,
    /// `Some(true)` = nur eingehende, `Some(false)` = nur ausgehende.
    pub direction: Option<bool>,
    pub since_ms: Option<i64>,
    /// 0 = Standard (500).
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ContactStats {
    pub last_ms: Option<i64>,
    pub count: u32,
}

impl EndReason {
    fn as_str(self) -> &'static str {
        match self {
            EndReason::Local => "Local",
            EndReason::Remote => "Remote",
            EndReason::Timeout => "Timeout",
            EndReason::Refused => "Refused",
            EndReason::Rejected => "Rejected",
            EndReason::Aborted => "Aborted",
            EndReason::Shutdown => "Shutdown",
            EndReason::Emergency => "Emergency",
            EndReason::TestAlarm => "TestAlarm",
            EndReason::Bulletin => "Bulletin",
            EndReason::Object => "Object",
            EndReason::ObjectRemoved => "ObjectRemoved",
            EndReason::Unknown => "Unknown",
        }
    }

    fn parse(s: &str) -> EndReason {
        match s {
            "Local" => EndReason::Local,
            "Remote" => EndReason::Remote,
            "Timeout" => EndReason::Timeout,
            "Refused" => EndReason::Refused,
            "Rejected" => EndReason::Rejected,
            "Aborted" => EndReason::Aborted,
            "Shutdown" => EndReason::Shutdown,
            "Emergency" => EndReason::Emergency,
            "TestAlarm" => EndReason::TestAlarm,
            "Bulletin" => EndReason::Bulletin,
            "Object" => EndReason::Object,
            "ObjectRemoved" => EndReason::ObjectRemoved,
            other => {
                tracing::warn!("Logbuch: unbekannter Beendigungsgrund {other:?}");
                EndReason::Unknown
            }
        }
    }
}

/// Rufzeichen fürs Protokoll: normalisiert, ungültige unverändert (getrimmt,
/// groß) – ein Protokolleintrag darf daran nicht scheitern.
fn log_call(call: &str) -> String {
    normalize(call).unwrap_or_else(|_| call.trim().to_ascii_uppercase())
}

/// Welche Rufzeichen einem gesuchten Rufzeichen zugeordnet sind
/// (Zuordnungsregel des Stationsverzeichnisses).
enum CallMatch {
    /// Genau dieses Rufzeichen (Eintrag mit SSID oder kein Eintrag).
    Exact(String),
    /// Eintrag ohne SSID: alle SSIDs von `base` außer denen mit eigenem Eintrag.
    Base { base: String, except: Vec<String> },
}

impl CallMatch {
    /// Rufzeichen ohne SSID – für die Vorauswahl in SQL.
    fn base(&self) -> &str {
        match self {
            CallMatch::Exact(c) => c.split('-').next().unwrap_or(c),
            CallMatch::Base { base, .. } => base,
        }
    }

    fn matches(&self, call: &str) -> bool {
        match self {
            CallMatch::Exact(c) => c == call,
            CallMatch::Base { base, except } => {
                Callsign::parse(call).is_ok_and(|p| p.call == *base)
                    && !except.iter().any(|e| e == call)
            }
        }
    }
}

/// SQL-Bedingung „Rufzeichenspalte `col` hat die Basis ?“ (mit beliebiger SSID).
fn base_cond(col: &str) -> String {
    format!("({col} = ? OR {col} LIKE ? || '-%')")
}

/// SQL-Bedingung „Rufzeichenspalte `col` ist genau ?“.
fn exact_cond(col: &str) -> String {
    format!("{col} = ?")
}

/// SQL-Bedingung „Rufzeichenspalte `col` enthält ?“.
fn part_cond(col: &str) -> String {
    format!("instr({col}, ?) > 0")
}

const COLS: &str = "id, started_ms, connected_ms, ended_ms, local, remote, via, incoming, \
                    port_id, port_name, rx_bytes, tx_bytes, end_reason, note, lat, lon";

fn from_row(r: &Row) -> rusqlite::Result<LogEntry> {
    let via: String = r.get(6)?;
    let end: Option<String> = r.get(12)?;
    let rx: i64 = r.get(10)?;
    let tx: i64 = r.get(11)?;
    Ok(LogEntry {
        id: r.get(0)?,
        started_ms: r.get(1)?,
        connected_ms: r.get(2)?,
        ended_ms: r.get(3)?,
        local: r.get(4)?,
        remote: r.get(5)?,
        via: via.split_whitespace().map(String::from).collect(),
        visits: Vec::new(),
        incoming: r.get(7)?,
        port_id: r.get(8)?,
        port_name: r.get(9)?,
        rx_bytes: rx.max(0) as u64,
        tx_bytes: tx.max(0) as u64,
        end: end.as_deref().map(EndReason::parse),
        note: r.get(13)?,
        pos: match (r.get(14)?, r.get(15)?) {
            (Some(lat), Some(lon)) => Some(Position { lat, lon }),
            _ => None,
        },
    })
}

fn bytes(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

impl Store {
    pub fn log_open(&self, e: &NewLogEntry) -> Result<i64, String> {
        let via: Vec<String> = e.via.iter().map(|v| log_call(v)).collect();
        self.conn
            .execute(
                "INSERT INTO log (started_ms, last_ms, local, remote, via, incoming, port_id, port_name)
                 VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    e.started_ms,
                    log_call(&e.local),
                    log_call(&e.remote),
                    via.join(" "),
                    e.incoming,
                    e.port_id,
                    e.port_name
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Abgewiesener Verbindungswunsch: sofort abgeschlossener Eintrag
    /// (Ende = Beginn, nie verbunden, keine Bytes).
    pub fn log_rejected(&self, e: &NewLogEntry) -> Result<i64, String> {
        let via: Vec<String> = e.via.iter().map(|v| log_call(v)).collect();
        self.conn
            .execute(
                "INSERT INTO log (started_ms, last_ms, ended_ms, end_reason, local, remote, via, incoming, port_id, port_name)
                 VALUES (?1, ?1, ?1, ?8, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    e.started_ms,
                    log_call(&e.local),
                    log_call(&e.remote),
                    via.join(" "),
                    e.incoming,
                    e.port_id,
                    e.port_name,
                    EndReason::Rejected.as_str()
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Empfangene Notfallmeldung: abgeschlossener Eintrag ohne Verbindung.
    /// Bei Objekten steht der Objektname als Gegenstelle, der Absender im Text.
    pub fn log_emergency(&self, a: &AprsEmergency) -> Result<i64, String> {
        let end = match a.kind {
            EmergencyKind::Emergency => EndReason::Emergency,
            EmergencyKind::Test => EndReason::TestAlarm,
        };
        let note = if a.name == a.from {
            a.text.clone()
        } else {
            format!("{} ({})", a.text, a.from).trim().to_string()
        };
        self.conn
            .execute(
                "INSERT INTO log (started_ms, last_ms, ended_ms, end_reason, local, remote, via,
                     incoming, port_id, port_name, note, lat, lon)
                 VALUES (?1, ?1, ?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, ?8, ?9, ?10)",
                params![
                    a.time_ms,
                    end.as_str(),
                    log_call(&a.local),
                    log_call(&a.name),
                    a.via.as_deref().map(log_call).unwrap_or_default(),
                    a.port,
                    a.port_name,
                    note,
                    a.pos.map(|p| p.lat),
                    a.pos.map(|p| p.lon),
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Eigenes APRS-Bulletin: abgeschlossener Eintrag ohne Verbindung.
    pub fn log_bulletin(&self, b: &BulletinSent) -> Result<i64, String> {
        self.conn
            .execute(
                "INSERT INTO log (started_ms, last_ms, ended_ms, end_reason, local, remote, via,
                     incoming, port_id, port_name, note)
                 VALUES (?1, ?1, ?1, ?2, ?3, ?4, '', 0, ?5, ?6, ?7)",
                params![
                    b.time_ms,
                    EndReason::Bulletin.as_str(),
                    log_call(&b.local),
                    b.addr,
                    b.port,
                    b.port_name,
                    b.text,
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Eigenes APRS-Objekt gesetzt, geändert oder gelöscht: abgeschlossener
    /// Eintrag ohne Verbindung, mit Position.
    pub fn log_object(&self, o: &ObjectSent) -> Result<i64, String> {
        let end = if o.removed {
            EndReason::ObjectRemoved
        } else {
            EndReason::Object
        };
        self.conn
            .execute(
                "INSERT INTO log (started_ms, last_ms, ended_ms, end_reason, local, remote, via,
                     incoming, port_id, port_name, note, lat, lon)
                 VALUES (?1, ?1, ?1, ?2, ?3, ?4, '', 0, ?5, ?6, ?7, ?8, ?9)",
                params![
                    o.time_ms,
                    end.as_str(),
                    log_call(&o.local),
                    o.name,
                    o.port,
                    o.port_name,
                    o.text,
                    o.pos.lat,
                    o.pos.lon,
                ],
            )
            .map_err(map_err)?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Führt ein UPDATE auf genau einen Eintrag aus; fehlt er, ist das ein Fehler.
    fn update_one(
        conn: &rusqlite::Connection,
        sql: &str,
        p: impl rusqlite::Params,
    ) -> Result<(), String> {
        match conn.execute(sql, p).map_err(map_err)? {
            0 => Err("Protokolleintrag nicht gefunden".into()),
            _ => Ok(()),
        }
    }

    pub fn log_connected(&self, id: i64, at_ms: i64) -> Result<(), String> {
        Self::update_one(
            &self.conn,
            "UPDATE log SET connected_ms = ?2, last_ms = MAX(last_ms, ?2) WHERE id = ?1",
            params![id, at_ms],
        )
    }

    /// Je Sitzung und Rufzeichen höchstens ein Besuch (der erste zählt).
    pub fn log_visit(&self, id: i64, call: &str, at_ms: i64) -> Result<(), String> {
        let tx = self.write_tx()?;
        Self::update_one(
            &tx,
            "UPDATE log SET last_ms = MAX(last_ms, ?2) WHERE id = ?1",
            params![id, at_ms],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO log_visits (log_id, call, at_ms) VALUES (?1, ?2, ?3)",
            params![id, log_call(call), at_ms],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)
    }

    pub fn log_progress(&self, id: i64, last_ms: i64, rx: u64, tx: u64) -> Result<(), String> {
        Self::update_one(
            &self.conn,
            "UPDATE log SET last_ms = MAX(last_ms, ?2), rx_bytes = ?3, tx_bytes = ?4 WHERE id = ?1",
            params![id, last_ms, bytes(rx), bytes(tx)],
        )
    }

    /// Nur die Bytes setzen (auch bei beendeten Einträgen: die Engine meldet
    /// die letzten Zähler erst nach dem Trennen).
    pub fn log_bytes(&self, id: i64, rx: u64, tx: u64) -> Result<(), String> {
        Self::update_one(
            &self.conn,
            "UPDATE log SET rx_bytes = ?2, tx_bytes = ?3 WHERE id = ?1",
            params![id, bytes(rx), bytes(tx)],
        )
    }

    pub fn log_close(
        &self,
        id: i64,
        ended_ms: i64,
        end: EndReason,
        rx: u64,
        tx: u64,
    ) -> Result<(), String> {
        Self::update_one(
            &self.conn,
            "UPDATE log SET ended_ms = ?2, last_ms = MAX(last_ms, ?2), end_reason = ?3,
                 rx_bytes = ?4, tx_bytes = ?5 WHERE id = ?1",
            params![id, ended_ms, end.as_str(), bytes(rx), bytes(tx)],
        )
    }

    /// Schließt alle offenen Einträge (nach Absturz/Programmende) mit
    /// `Shutdown`; Ende = letzte bekannte Zeit der Sitzung.
    pub fn close_dangling(&self) -> Result<usize, String> {
        self.conn
            .execute(
                "UPDATE log SET end_reason = ?1, ended_ms = last_ms WHERE end_reason IS NULL",
                [EndReason::Shutdown.as_str()],
            )
            .map_err(map_err)
    }

    /// Besuche (Digis/Knoten) der Einträge `ids`, je Eintrag in Reihenfolge.
    fn visits_of(&self, ids: &[i64]) -> Result<HashMap<i64, Vec<String>>, String> {
        let mut out: HashMap<i64, Vec<String>> = HashMap::new();
        if ids.is_empty() {
            return Ok(out);
        }
        let marks = vec!["?"; ids.len()].join(",");
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT log_id, call FROM log_visits WHERE log_id IN ({marks}) \
                 ORDER BY log_id, at_ms, rowid"
            ))
            .map_err(map_err)?;
        let rows = stmt
            .query_map(params_from_iter(ids), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(map_err)?;
        for r in rows {
            let (id, call) = r.map_err(map_err)?;
            out.entry(id).or_default().push(call);
        }
        Ok(out)
    }

    /// Laufende Sitzungen oben, sonst neueste zuerst.
    ///
    /// Rufzeichensuche in Gegenstelle oder Besuchen: ein Rufzeichen mit SSID
    /// genau, sonst Teiltreffer – ohne SSID also alle SSIDs (wie die Zählung
    /// der Info-Spalte, unabhängig von Kontakteinträgen je SSID).
    pub fn query_log(&self, f: &LogFilter) -> Result<Vec<LogEntry>, String> {
        let limit = match f.limit {
            0 => DEFAULT_LIMIT,
            n => n as usize,
        };
        let mut sql = format!("SELECT {COLS} FROM log WHERE 1 = 1");
        let mut args: Vec<Value> = Vec::new();
        if let Some(inc) = f.direction {
            sql.push_str(" AND incoming = ?");
            args.push(Value::Integer(inc.into()));
        }
        if let Some(since) = f.since_ms {
            sql.push_str(" AND started_ms >= ?");
            args.push(Value::Integer(since));
        }
        // Eigenes Rufzeichen: Grundrufzeichen, alle SSIDs (`local` ist groß
        // gespeichert). Nur ein gültiges Rufzeichen (keine LIKE-Platzhalter wie
        // `%`/`_`); ungültig → keine Treffer.
        if !f.own_call.trim().is_empty() {
            let Ok(own) = super::logins::own_base(&f.own_call) else {
                return Ok(Vec::new());
            };
            sql.push_str(&format!(" AND {}", base_cond("local")));
            args.push(Value::Text(own.clone()));
            args.push(Value::Text(own));
        }
        // Gültige Rufzeichen normalisiert (`OE2XZR-0` → `OE2XZR`), sonst nur groß.
        let needle = log_call(&f.call);
        if !needle.is_empty() {
            // Ohne SSID (auch Teile wie „xzr“): Teiltreffer, umfasst alle SSIDs.
            let cond: fn(&str) -> String = match Callsign::parse(&needle) {
                Ok(p) if p.ssid != 0 => exact_cond,
                _ => part_cond,
            };
            sql.push_str(&format!(
                " AND ({} OR EXISTS (SELECT 1 FROM log_visits v WHERE v.log_id = log.id AND {}))",
                cond("remote"),
                cond("v.call")
            ));
            args.push(Value::Text(needle.clone()));
            args.push(Value::Text(needle));
        }
        sql.push_str(" ORDER BY (end_reason IS NULL) DESC, started_ms DESC, id DESC LIMIT ?");
        args.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));

        let mut stmt = self.conn.prepare(&sql).map_err(map_err)?;
        let mut out = stmt
            .query_map(params_from_iter(args), from_row)
            .map_err(map_err)?
            .collect::<rusqlite::Result<Vec<LogEntry>>>()
            .map_err(map_err)?;
        let ids: Vec<i64> = out.iter().map(|e| e.id).collect();
        let mut visits = self.visits_of(&ids)?;
        for e in &mut out {
            e.visits = visits.remove(&e.id).unwrap_or_default();
        }
        Ok(out)
    }

    /// Zuordnung für Zählung und letzte Verbindung: Hat das Rufzeichen einen
    /// eigenen Eintrag mit SSID, zählt nur genau dieses; sonst alle SSIDs des
    /// Rufzeichens außer denen mit eigenem Eintrag (mit oder ohne Eintrag ohne SSID).
    fn contact_match(&self, call: &str) -> Result<CallMatch, String> {
        let norm = log_call(call);
        let Ok(p) = Callsign::parse(&norm) else {
            return Ok(CallMatch::Exact(norm));
        };
        if p.ssid != 0 && self.station(&norm)?.is_some() {
            return Ok(CallMatch::Exact(norm));
        }
        let mut stmt = self
            .conn
            .prepare("SELECT call FROM stations WHERE call LIKE ?1 || '-%'")
            .map_err(map_err)?;
        let except = stmt
            .query_map([&p.call], |r| r.get(0))
            .map_err(map_err)?
            .collect::<rusqlite::Result<Vec<String>>>()
            .map_err(map_err)?;
        Ok(CallMatch::Base {
            base: p.call,
            except,
        })
    }

    /// Verbundene Sitzungen, in denen das Rufzeichen (mit beliebiger SSID)
    /// Gegenstelle oder Besuch war (je Sitzung einmal); `last_ms` nur aus beendeten.
    /// Je Rufzeichen: alle SSIDs zusammen (Anzahl in der Info-Spalte, `%last_conn%`).
    pub fn contact_stats(&self, call: &str) -> Result<ContactStats, String> {
        let norm = log_call(call);
        let base = norm.split('-').next().unwrap_or(&norm).to_string();
        self.stats_matching(&base, None)
    }

    /// Letzte Verbindung je Verzeichniseintrag (Datum in der Info-Spalte):
    /// eine SSID mit eigenem Eintrag nur für sich, alle übrigen SSIDs gemeinsam.
    pub fn entry_last_ms(&self, call: &str) -> Result<Option<i64>, String> {
        let m = self.contact_match(call)?;
        let base = m.base().to_string();
        Ok(self.stats_matching(&base, Some(&m))?.last_ms)
    }

    /// Zählung über alle Sitzungen mit Rufzeichen der Basis `base`, optional
    /// eingeschränkt auf die von `m` zugeordneten.
    fn stats_matching(&self, base: &str, m: Option<&CallMatch>) -> Result<ContactStats, String> {
        let sql = format!(
            "SELECT id, remote, connected_ms, end_reason IS NOT NULL FROM log
             WHERE connected_ms IS NOT NULL AND {}
             UNION ALL
             SELECT l.id, v.call, v.at_ms, l.end_reason IS NOT NULL
             FROM log_visits v JOIN log l ON l.id = v.log_id
             WHERE l.connected_ms IS NOT NULL AND {}",
            base_cond("remote"),
            base_cond("v.call")
        );
        let mut stmt = self.conn.prepare(&sql).map_err(map_err)?;
        let rows = stmt
            .query_map(params![base, base, base, base], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            })
            .map_err(map_err)?;
        let mut sessions = HashSet::new();
        let mut last_ms = None;
        for r in rows {
            let (id, c, reached, ended) = r.map_err(map_err)?;
            if m.is_some_and(|m| !m.matches(&c)) {
                continue;
            }
            sessions.insert(id);
            if ended {
                last_ms = last_ms.max(Some(reached));
            }
        }
        Ok(ContactStats {
            last_ms,
            count: sessions.len() as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Station, StationKind};

    fn entry(remote: &str, started_ms: i64, incoming: bool) -> NewLogEntry {
        NewLogEntry {
            started_ms,
            local: "OE2WAO".into(),
            remote: remote.into(),
            via: vec![],
            incoming,
            port_id: 1,
            port_name: "HAMNET".into(),
        }
    }

    fn station(call: &str) -> Station {
        Station {
            call: call.into(),
            kind: StationKind::User,
            name: String::new(),
            qth: String::new(),
            locator: String::new(),
            email: String::new(),
            website: String::new(),
            notes: String::new(),
            preferred_port: None,
            ..Default::default()
        }
    }

    /// Verbundene und mit `Local` beendete Sitzung.
    fn session(db: &Store, remote: &str, t: i64, visits: &[&str]) -> i64 {
        let id = db.log_open(&entry(remote, t, false)).unwrap();
        db.log_connected(id, t + 10).unwrap();
        for (i, v) in visits.iter().enumerate() {
            db.log_visit(id, v, t + 20 + i as i64).unwrap();
        }
        db.log_close(id, t + 100, EndReason::Local, 0, 0).unwrap();
        id
    }

    fn all(db: &Store) -> Vec<LogEntry> {
        db.query_log(&LogFilter::default()).unwrap()
    }

    #[test]
    fn open_connect_visit_close_roundtrip() {
        let db = Store::open_memory().unwrap();
        let mut e = entry("oe2xzr", 1000, false);
        e.via = vec!["OE2XGR".into()];
        let id = db.log_open(&e).unwrap();
        db.log_connected(id, 1200).unwrap();
        db.log_visit(id, "OE2XZR-8", 1500).unwrap();
        db.log_visit(id, "oe5dxl", 1600).unwrap();
        db.log_visit(id, "OE2XZR-8", 1700).unwrap();
        db.log_close(id, 2000, EndReason::Local, 120, 40).unwrap();
        let log = all(&db);
        assert_eq!(log.len(), 1);
        let l = &log[0];
        assert_eq!(l.id, id);
        assert_eq!(l.remote, "OE2XZR");
        assert_eq!(l.via, vec!["OE2XGR".to_string()]);
        assert_eq!(l.visits, vec!["OE2XZR-8".to_string(), "OE5DXL".to_string()]);
        assert_eq!(l.started_ms, 1000);
        assert_eq!(l.connected_ms, Some(1200));
        assert_eq!(l.ended_ms, Some(2000));
        assert_eq!((l.rx_bytes, l.tx_bytes), (120, 40));
        assert_eq!(l.end, Some(EndReason::Local));
        assert!(!l.incoming);
        assert_eq!((l.port_id, l.port_name.as_str()), (1, "HAMNET"));
        assert!(db.log_close(id + 99, 1, EndReason::Local, 0, 0).is_err());
    }

    fn emergency(kind: EmergencyKind) -> AprsEmergency {
        AprsEmergency {
            key: "OE0BBB-9".into(),
            name: "OE0BBB-9".into(),
            from: "OE0BBB-9".into(),
            kind,
            sign: hamterm_aprs::EmergencySign::MicE,
            text: "Fuss gebrochen".into(),
            pos: Some(Position {
                lat: 47.85,
                lon: 13.16,
            }),
            symbol: None,
            port: 1,
            port_name: "Funk".into(),
            via: Some("OE0XBB-10".into()),
            local: "OE2WAO".into(),
            time_ms: 5000,
            first: true,
        }
    }

    #[test]
    fn emergency_is_a_closed_entry_but_no_contact() {
        let db = Store::open_memory().unwrap();
        db.log_emergency(&emergency(EmergencyKind::Emergency))
            .unwrap();
        let mut obj = emergency(EmergencyKind::Test);
        obj.name = "Unfall A1".into();
        obj.pos = None;
        obj.time_ms = 4000;
        db.log_emergency(&obj).unwrap();
        assert_eq!(db.close_dangling().unwrap(), 0);
        let log = all(&db);
        let l = &log[0];
        assert_eq!(l.end, Some(EndReason::Emergency));
        assert_eq!((l.started_ms, l.ended_ms), (5000, Some(5000)));
        assert_eq!(l.connected_ms, None);
        assert_eq!(
            (l.local.as_str(), l.remote.as_str()),
            ("OE2WAO", "OE0BBB-9")
        );
        assert_eq!(l.via, ["OE0XBB-10"]);
        assert_eq!(l.note, "Fuss gebrochen");
        assert_eq!(l.pos.unwrap().lat, 47.85);
        assert!(l.incoming);
        assert_eq!(log[1].end, Some(EndReason::TestAlarm));
        assert_eq!(log[1].note, "Fuss gebrochen (OE0BBB-9)");
        assert_eq!(log[1].pos, None);
        // Zählt nicht als Verbindung (Info-Spalte, zuletzt gerufen).
        assert_eq!(db.contact_stats("OE0BBB-9").unwrap().count, 0);
        let out = LogFilter {
            direction: Some(false),
            ..LogFilter::default()
        };
        assert!(db.query_log(&out).unwrap().is_empty());
    }

    #[test]
    fn own_bulletin_is_a_closed_outgoing_entry() {
        let db = Store::open_memory().unwrap();
        db.log_bulletin(&BulletinSent {
            local: "OE2WAO".into(),
            addr: "BLN0FRA".into(),
            text: "BLN0FRA: Runde".into(),
            port: 1,
            port_name: "Funk + NET".into(),
            time_ms: 5000,
        })
        .unwrap();
        assert_eq!(db.close_dangling().unwrap(), 0);
        let l = &all(&db)[0];
        assert_eq!(l.end, Some(EndReason::Bulletin));
        assert_eq!(
            (l.remote.as_str(), l.note.as_str()),
            ("BLN0FRA", "BLN0FRA: Runde")
        );
        assert!(!l.incoming && l.connected_ms.is_none());
    }

    #[test]
    fn own_object_is_logged_with_its_position() {
        let db = Store::open_memory().unwrap();
        let mut o = ObjectSent {
            local: "OE2WAO".into(),
            name: "SAMMELPL".into(),
            text: "hier".into(),
            pos: hamterm_aprs::Position {
                lat: 47.8,
                lon: 13.0,
            },
            removed: false,
            port: 1,
            port_name: "Funk".into(),
            time_ms: 5000,
        };
        db.log_object(&o).unwrap();
        (o.removed, o.time_ms) = (true, 6000);
        db.log_object(&o).unwrap();
        let log = all(&db);
        let ends: Vec<_> = log.iter().map(|l| l.end.unwrap()).collect();
        assert!(ends.contains(&EndReason::Object) && ends.contains(&EndReason::ObjectRemoved));
        assert_eq!(
            (log[0].remote.as_str(), log[0].note.as_str()),
            ("SAMMELPL", "hier")
        );
        assert!(!log[0].incoming && log[0].pos.unwrap().lat == 47.8);
    }

    #[test]
    fn older_log_table_gets_the_new_columns() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let db = Store::open(&p).unwrap();
            session(&db, "OE2XZR", 1000, &[]);
            db.conn
                .execute_batch(
                    "ALTER TABLE log DROP COLUMN note; ALTER TABLE log DROP COLUMN lat;
                     ALTER TABLE log DROP COLUMN lon;",
                )
                .unwrap();
        }
        let db = Store::open(&p).unwrap();
        assert_eq!(all(&db)[0].note, "");
        db.log_emergency(&emergency(EmergencyKind::Emergency))
            .unwrap();
        assert_eq!(all(&db).len(), 2);
    }

    #[test]
    fn log_bytes_updates_closed_entry_only_bytes() {
        let db = Store::open_memory().unwrap();
        let id = session(&db, "OE2XZR", 1000, &[]);
        db.log_bytes(id, 300, 20).unwrap();
        let l = &all(&db)[0];
        assert_eq!((l.rx_bytes, l.tx_bytes), (300, 20));
        assert_eq!(l.ended_ms, Some(1100));
        assert_eq!(l.end, Some(EndReason::Local));
        assert!(db.log_bytes(id + 99, 1, 1).is_err());
    }

    #[test]
    fn contact_stats_counts_remote_and_visits() {
        let db = Store::open_memory().unwrap();
        // A: Gegenstelle OE2XZR, Besuch OE2XZR-8 bei 1020
        session(&db, "OE2XZR", 1000, &["OE2XZR-8"]);
        // B: nur OE2XZR
        session(&db, "OE2XZR", 3000, &[]);
        // C: nie verbunden
        let c = db.log_open(&entry("OE2XZR-8", 5000, false)).unwrap();
        db.log_close(c, 5100, EndReason::Refused, 0, 0).unwrap();

        let s = db.contact_stats("OE2XZR").unwrap();
        assert_eq!(s.count, 2);
        assert_eq!(s.last_ms, Some(3010));
        // je Rufzeichen: mit oder ohne SSID dasselbe Ergebnis
        let s8 = db.contact_stats("oe2xzr-8").unwrap();
        assert_eq!(
            s8,
            ContactStats {
                last_ms: Some(3010),
                count: 2
            }
        );
        assert_eq!(
            db.contact_stats("OE1ABC").unwrap(),
            ContactStats {
                last_ms: None,
                count: 0
            }
        );
    }

    #[test]
    fn running_session_not_last_but_counted() {
        let db = Store::open_memory().unwrap();
        session(&db, "OE5DXL", 1000, &[]);
        let id = db.log_open(&entry("OE5DXL", 9000, false)).unwrap();
        db.log_connected(id, 9010).unwrap();
        let s = db.contact_stats("OE5DXL").unwrap();
        assert_eq!(
            s,
            ContactStats {
                last_ms: Some(1010),
                count: 2
            }
        );
    }

    #[test]
    fn contact_stats_per_callsign_over_all_ssids() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE5DXL"), None).unwrap();
        db.save_station(&station("OE5DXL-7"), None).unwrap();
        session(&db, "OE5DXL-1", 1000, &[]);
        session(&db, "OE2XZR", 2000, &["OE5DXL-2"]);
        session(&db, "OE5DXL-7", 3000, &[]);
        for c in ["OE5DXL", "OE5DXL-3", "OE5DXL-7"] {
            let s = db.contact_stats(c).unwrap();
            assert_eq!((s.count, s.last_ms), (3, Some(3010)), "{c}");
        }
        // Datum je Eintrag: OE5DXL-7 nur für sich, die übrigen SSIDs gemeinsam.
        assert_eq!(db.entry_last_ms("OE5DXL-7").unwrap(), Some(3010));
        for c in ["OE5DXL", "OE5DXL-3"] {
            assert_eq!(db.entry_last_ms(c).unwrap(), Some(2020), "{c}");
        }

        // Logbuchsuche: ohne SSID alle SSIDs (wie die Zählung), mit SSID genau diese.
        let f = |call: &str| LogFilter {
            call: call.into(),
            ..Default::default()
        };
        assert_eq!(db.query_log(&f("oe5dxl")).unwrap().len(), 3);
        let seven = db.query_log(&f("OE5DXL-7")).unwrap();
        assert_eq!(seven.len(), 1);
        assert_eq!(seven[0].remote, "OE5DXL-7");
    }

    #[test]
    fn contact_stats_same_for_all_ssids_with_entries() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE2XZR"), None).unwrap();
        db.save_station(&station("OE2XZR-8"), None).unwrap();
        session(&db, "OE2XZR", 1000, &[]);
        session(&db, "OE2XZR-8", 2000, &[]);
        session(&db, "OE2XZR-1", 3000, &[]);
        let r = db.log_open(&entry("OE2XZR-8", 9000, true)).unwrap();
        db.log_close(r, 9001, EndReason::Rejected, 0, 0).unwrap();
        let want = ContactStats {
            last_ms: Some(3010),
            count: 3,
        };
        for c in ["OE2XZR-8", "OE2XZR", "oe2xzr-3"] {
            assert_eq!(db.contact_stats(c).unwrap(), want, "{c}");
        }
        // Datum je Eintrag; die abgewiesene Sitzung zählt nicht.
        assert_eq!(db.entry_last_ms("oe2xzr-8").unwrap(), Some(2010));
        assert_eq!(db.entry_last_ms("OE2XZR").unwrap(), Some(3010));
    }

    #[test]
    fn entry_last_ms_two_ssid_entries_without_base_entry() {
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE1ABC-1"), None).unwrap();
        db.save_station(&station("OE1ABC-2"), None).unwrap();
        session(&db, "OE1ABC-1", 1000, &[]);
        session(&db, "OE1ABC-2", 5000, &[]);
        session(&db, "OE1ABC-9", 7000, &[]);
        let last = |c: &str| db.entry_last_ms(c).unwrap();
        assert_eq!(last("OE1ABC-1"), Some(1010));
        assert_eq!(last("OE1ABC-2"), Some(5010));
        // Ohne eigenen Eintrag: alle übrigen SSIDs des Rufzeichens.
        assert_eq!(last("OE1ABC-4"), Some(7010));
        // Anzahl bleibt je Rufzeichen.
        assert_eq!(db.contact_stats("OE1ABC-1").unwrap().count, 3);
    }

    #[test]
    fn entry_last_ms_unknown_call_over_all_ssids() {
        let db = Store::open_memory().unwrap();
        session(&db, "DL1XYZ-1", 1000, &[]);
        session(&db, "DL1XYZ", 2000, &[]);
        assert_eq!(db.entry_last_ms("DL1XYZ-5").unwrap(), Some(2010));
    }

    #[test]
    fn filter_direction_since_and_partial_call() {
        let db = Store::open_memory().unwrap();
        session(&db, "OE2XZR", 1000, &[]);
        session(&db, "OE5DXL", 2000, &["OE2XZR-8"]);
        let inc = db.log_open(&entry("OE1ABC", 3000, true)).unwrap();
        db.log_connected(inc, 3010).unwrap();
        db.log_close(inc, 3100, EndReason::Remote, 0, 0).unwrap();
        // laufende Sitzung, älter als alle anderen
        let run = db.log_open(&entry("OE9XYZ", 500, false)).unwrap();

        let log = all(&db);
        assert_eq!(log.len(), 4);
        assert_eq!(log[0].id, run, "laufende oben");
        assert_eq!(
            log[1..].iter().map(|l| l.started_ms).collect::<Vec<_>>(),
            vec![3000, 2000, 1000],
            "neueste zuerst"
        );

        let q = |f: LogFilter| db.query_log(&f).unwrap();
        let incoming = q(LogFilter {
            direction: Some(true),
            ..Default::default()
        });
        assert_eq!(incoming.len(), 1);
        assert_eq!(incoming[0].remote, "OE1ABC");
        assert_eq!(
            q(LogFilter {
                direction: Some(false),
                ..Default::default()
            })
            .len(),
            3
        );
        let since = q(LogFilter {
            since_ms: Some(2000),
            ..Default::default()
        });
        assert_eq!(since.len(), 2);
        // Teiltreffer in Gegenstelle oder Besuch
        let xzr = q(LogFilter {
            call: "xzr".into(),
            ..Default::default()
        });
        assert_eq!(
            xzr.iter().map(|l| l.remote.as_str()).collect::<Vec<_>>(),
            vec!["OE5DXL", "OE2XZR"]
        );
        // ohne Eintrag: Teiltreffer, auch bei vollem Rufzeichen
        assert_eq!(
            q(LogFilter {
                call: "OE2XZR".into(),
                ..Default::default()
            })
            .len(),
            2
        );
        assert_eq!(
            q(LogFilter {
                limit: 2,
                ..Default::default()
            })
            .len(),
            2
        );
    }

    #[test]
    fn search_without_ssid_finds_ssids_with_own_entries() {
        // Offener Punkt Phase 2a: „OE2XZR“ (Digi-Eintrag) fand keine direkten
        // Sitzungen mit OE2XZR-8 (eigener Mailbox-Eintrag).
        let db = Store::open_memory().unwrap();
        db.save_station(&station("OE2XZR"), None).unwrap();
        db.save_station(&station("OE2XZR-8"), None).unwrap();
        session(&db, "OE2XZR-8", 1000, &[]);
        session(&db, "OE5DXL", 2000, &["OE2XZR"]);
        session(&db, "OE2XZR-1", 3000, &[]);
        session(&db, "OE1ABC", 4000, &[]);
        let q = |c: &str, limit: u32| {
            db.query_log(&LogFilter {
                call: c.into(),
                limit,
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|l| l.remote)
            .collect::<Vec<_>>()
        };
        assert_eq!(q("OE2XZR", 0), vec!["OE2XZR-1", "OE5DXL", "OE2XZR-8"]);
        assert_eq!(q("oe2xzr-8", 0), vec!["OE2XZR-8"]);
        // Mit SSID genau: OE2XZR-1 trifft nicht OE2XZR-15 o. Ä.
        session(&db, "OE2XZR-15", 5000, &[]);
        assert_eq!(q("OE2XZR-1", 0), vec!["OE2XZR-1"]);
        // Die Höchstzahl gilt nach dem Filter.
        assert_eq!(q("OE2XZR", 2), vec!["OE2XZR-15", "OE2XZR-1"]);
    }

    #[test]
    fn partial_search_normalizes_valid_callsign() {
        let db = Store::open_memory().unwrap();
        session(&db, "OE2XZR", 1000, &[]);
        session(&db, "OE5DXL", 2000, &["OE2XZR"]);
        session(&db, "OE1ABC", 3000, &[]);
        let r = db
            .query_log(&LogFilter {
                call: " oe2xzr-0 ".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            r.iter().map(|l| l.remote.as_str()).collect::<Vec<_>>(),
            vec!["OE5DXL", "OE2XZR"]
        );
    }

    #[test]
    fn close_dangling_marks_shutdown() {
        let db = Store::open_memory().unwrap();
        let a = db.log_open(&entry("OE2XZR", 1000, false)).unwrap();
        db.log_connected(a, 2000).unwrap();
        db.log_progress(a, 5000, 10, 20).unwrap();
        let b = db.log_open(&entry("OE5DXL", 1100, false)).unwrap();
        db.log_connected(b, 1300).unwrap();
        let c = db.log_open(&entry("OE1ABC", 1200, false)).unwrap();
        let done = session(&db, "OE3ABC", 100, &[]);

        assert_eq!(db.close_dangling().unwrap(), 3);
        assert_eq!(db.close_dangling().unwrap(), 0);
        let log = all(&db);
        let get = |id: i64| log.iter().find(|l| l.id == id).unwrap();
        assert_eq!(get(a).end, Some(EndReason::Shutdown));
        assert_eq!(get(a).ended_ms, Some(5000));
        assert_eq!((get(a).rx_bytes, get(a).tx_bytes), (10, 20));
        assert_eq!(get(b).ended_ms, Some(1300));
        assert_eq!(get(c).ended_ms, Some(1200));
        assert_eq!(get(c).end, Some(EndReason::Shutdown));
        assert_eq!(get(done).end, Some(EndReason::Local));
    }

    #[test]
    fn unknown_end_reason_is_ended_not_running() {
        let db = Store::open_memory().unwrap();
        let id = session(&db, "OE2XZR", 1000, &[]);
        db.conn
            .execute("UPDATE log SET end_reason = 'Kaputt' WHERE id = ?1", [id])
            .unwrap();
        assert_eq!(all(&db)[0].end, Some(EndReason::Unknown));
    }

    #[test]
    fn rejected_entry_is_closed_and_queryable() {
        let db = Store::open_memory().unwrap();
        let id = db.log_rejected(&entry("oe9abc", 4000, true)).unwrap();
        let log = db
            .query_log(&LogFilter {
                call: "OE9ABC".into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(log.len(), 1);
        let l = &log[0];
        assert_eq!(l.id, id);
        assert_eq!(l.end, Some(EndReason::Rejected));
        assert!(l.incoming);
        assert_eq!(l.connected_ms, None);
        assert_eq!(l.ended_ms, Some(l.started_ms));
        assert_eq!((l.rx_bytes, l.tx_bytes), (0, 0));
    }

    #[test]
    fn rejected_does_not_count_as_contact() {
        let db = Store::open_memory().unwrap();
        session(&db, "OE9ABC", 1000, &[]);
        db.log_rejected(&entry("OE9ABC", 9000, true)).unwrap();
        let s = db.contact_stats("OE9ABC").unwrap();
        assert_eq!(
            s,
            ContactStats {
                last_ms: Some(1010),
                count: 1
            }
        );
    }

    #[test]
    fn close_dangling_leaves_rejected() {
        let db = Store::open_memory().unwrap();
        db.log_rejected(&entry("OE9ABC", 4000, true)).unwrap();
        assert_eq!(db.close_dangling().unwrap(), 0);
        let l = &all(&db)[0];
        assert_eq!(l.end, Some(EndReason::Rejected));
        assert_eq!(l.ended_ms, Some(4000));
    }

    impl Store {
        /// Schreibt in die Prüftabelle, ohne eigene Transaktion.
        fn probe_write(&self, call: &str) {
            self.conn
                .execute("INSERT INTO probe (x) VALUES (?1)", [call])
                .unwrap();
        }
    }

    #[test]
    fn two_connections_write_same_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let journal = Store::open(&p).unwrap();
        let ui = Store::open(&p).unwrap();
        let id = journal.log_open(&entry("OE2XZR", 1000, false)).unwrap();
        ui.save_station(&station("OE2XZR"), None).unwrap();
        journal.log_connected(id, 1100).unwrap();
        journal.log_visit(id, "OE2XZR-8", 1200).unwrap();
        ui.save_station(&station("OE5DXL"), None).unwrap();
        journal.log_close(id, 1300, EndReason::Local, 1, 2).unwrap();
        assert_eq!(ui.query_log(&LogFilter::default()).unwrap().len(), 1);
        assert_eq!(journal.list_stations("", None).unwrap().len(), 2);
    }

    /// Offener Punkt Phase 2a: Warum `write_tx` IMMEDIATE sein muss. Eine
    /// zweite Verbindung schreibt gerade; eine gewöhnliche (DEFERRED)
    /// Transaktion, die vorher gelesen hat, scheitert danach beim Schreiben
    /// sofort (veralteter Stand, WAL). `write_tx` wartet dagegen auf die
    /// Sperre und schreibt danach.
    #[test]
    fn write_tx_waits_where_deferred_transaction_fails() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        let ui = Store::open(&p).unwrap();
        let other = Store::open(&p).unwrap();
        ui.conn
            .execute_batch("CREATE TABLE probe (x TEXT)")
            .unwrap();

        // Gegenprobe ohne IMMEDIATE.
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        other.probe_write("OE1AAA");
        ui.conn.execute_batch("BEGIN DEFERRED").unwrap();
        let _: i64 = ui
            .conn
            .query_row("SELECT count(*) FROM probe", [], |r| r.get(0))
            .unwrap();
        other.conn.execute_batch("COMMIT").unwrap();
        let err = ui
            .conn
            .execute("INSERT INTO probe (x) VALUES ('OE1BBB')", [])
            .unwrap_err();
        assert!(
            err.to_string().contains("locked") || err.to_string().contains("busy"),
            "{err}"
        );
        ui.conn.execute_batch("ROLLBACK").unwrap();

        // Mit write_tx (über save_station): wartet, bis die andere fertig ist.
        other.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        other.probe_write("OE1CCC");
        let t = std::thread::spawn(move || ui.save_station(&station("OE1DDD"), None).map(|_| ()));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!t.is_finished(), "write_tx hätte warten müssen");
        other.conn.execute_batch("COMMIT").unwrap();
        t.join().unwrap().unwrap();
        assert_eq!(other.list_stations("", None).unwrap().len(), 1);
    }

    #[test]
    fn log_filter_by_own_call_matches_all_ssids() {
        let db = Store::open_memory().unwrap();
        for (local, t) in [("OE2WAO", 1000), ("OE2WAO-7", 2000), ("OE2XKL", 3000)] {
            let mut e = entry("OE2XZR", t, false);
            e.local = local.into();
            db.log_open(&e).unwrap();
        }
        // Kein Treffer bei anderem Rufzeichen mit gleichem Anfang.
        let mut e = entry("OE2XZR", 4000, false);
        e.local = "OE2WAOX".into();
        db.log_open(&e).unwrap();
        let q = |own: &str| {
            db.query_log(&LogFilter {
                own_call: own.into(),
                ..Default::default()
            })
            .unwrap()
            .into_iter()
            .map(|e| e.local)
            .collect::<Vec<_>>()
        };
        assert_eq!(q("OE2WAO"), ["OE2WAO-7", "OE2WAO"]);
        assert_eq!(q("oe2wao"), ["OE2WAO-7", "OE2WAO"]);
        assert_eq!(q("OE2XKL"), ["OE2XKL"]);
        assert_eq!(q("").len(), 4);
        // LIKE-Platzhalter erweitern den Treffer nicht: ungültig → leer.
        assert!(q("%").is_empty());
        assert!(q("OE2WA_").is_empty());
        assert!(q("OE2WA%").is_empty());
        assert!(q("OE2WAO-7").len() == 2);
    }

    #[test]
    fn log_filter_fields_may_be_omitted() {
        let f: LogFilter = serde_json::from_str("{}").unwrap();
        assert_eq!(
            (
                f.call.as_str(),
                f.own_call.as_str(),
                f.direction,
                f.since_ms,
                f.limit
            ),
            ("", "", None, None, 0)
        );
        let f: LogFilter = serde_json::from_str(r#"{"call":"OE2XZR-8"}"#).unwrap();
        assert_eq!((f.call.as_str(), f.limit), ("OE2XZR-8", 0));
    }
}
