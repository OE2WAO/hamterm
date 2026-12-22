//! Stationsverzeichnis.

use hamterm_ax25::Callsign;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{map_err, Store};
use crate::login::LoginMethod;
use crate::peer::{PeerInfo, FIELDS};
use crate::{locator, weburl};

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS stations (
    call TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL DEFAULT '',
    qth TEXT NOT NULL DEFAULT '',
    locator TEXT NOT NULL DEFAULT '',
    email TEXT NOT NULL DEFAULT '',
    website TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    preferred_port INTEGER,
    login_user TEXT NOT NULL DEFAULT '',
    login_method TEXT NOT NULL DEFAULT 'none',
    login_auto INTEGER NOT NULL DEFAULT 1,
    path TEXT NOT NULL DEFAULT ''
);";

/// Spalten, die Schema-Version 2 ergänzt (Name, Definition für `ALTER TABLE`).
pub(super) const LOGIN_COLUMNS: &[(&str, &str)] = &[
    ("login_user", "TEXT NOT NULL DEFAULT ''"),
    ("login_method", "TEXT NOT NULL DEFAULT 'none'"),
    ("login_auto", "INTEGER NOT NULL DEFAULT 1"),
];

/// Spalten, die nach Schema-Version 3 ohne Anhebung dazukamen (Name,
/// Definition für `ALTER TABLE`): Pfad (0.8.3).
pub(super) const LATE_COLUMNS: &[(&str, &str)] = &[("path", "TEXT NOT NULL DEFAULT ''")];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StationKind {
    User,
    Mailbox,
    Digi,
}

impl StationKind {
    fn as_str(self) -> &'static str {
        match self {
            StationKind::User => "user",
            StationKind::Mailbox => "mailbox",
            StationKind::Digi => "digi",
        }
    }

    fn parse(s: &str) -> StationKind {
        match s {
            "mailbox" => StationKind::Mailbox,
            "digi" => StationKind::Digi,
            "user" => StationKind::User,
            other => {
                tracing::warn!("Kontakte: unbekannter Typ {other:?}, gilt als Benutzer");
                StationKind::User
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Station {
    pub call: String,
    pub kind: StationKind,
    pub name: String,
    pub qth: String,
    pub locator: String,
    pub email: String,
    pub website: String,
    pub notes: String,
    pub preferred_port: Option<u32>,
    /// Alte Anmeldefelder (vor mehreren Rufzeichen), nur noch gelesen und von
    /// der Übernahme geleert; `save_station` schreibt sie nie. Anmeldedaten
    /// liegen je eigenem Rufzeichen in `station_logins`.
    #[serde(default)]
    pub login_user: String,
    #[serde(default)]
    pub login_method: LoginMethod,
    /// Anmeldeabfragen automatisch beantworten.
    #[serde(default = "default_true")]
    pub login_auto: bool,
    /// Pfad zu dieser Station (Digipeater, Knoten; siehe [`crate::route`]),
    /// einheitlich geschrieben; leer = direkt.
    #[serde(default)]
    pub path: String,
}

fn default_true() -> bool {
    true
}

impl Default for Station {
    fn default() -> Station {
        Station {
            call: String::new(),
            kind: StationKind::User,
            name: String::new(),
            qth: String::new(),
            locator: String::new(),
            email: String::new(),
            website: String::new(),
            notes: String::new(),
            preferred_port: None,
            login_user: String::new(),
            login_method: LoginMethod::None,
            login_auto: true,
            path: String::new(),
        }
    }
}

const COLS: &str = "call, kind, name, qth, locator, email, website, notes, preferred_port, login_user, login_method, login_auto, path";

fn from_row(r: &Row) -> rusqlite::Result<Station> {
    let kind: String = r.get(1)?;
    let method: String = r.get(10)?;
    Ok(Station {
        call: r.get(0)?,
        kind: StationKind::parse(&kind),
        name: r.get(2)?,
        qth: r.get(3)?,
        locator: r.get(4)?,
        email: r.get(5)?,
        website: r.get(6)?,
        notes: r.get(7)?,
        preferred_port: r.get(8)?,
        login_user: r.get(9)?,
        login_method: LoginMethod::parse(&method),
        login_auto: r.get::<_, i64>(11)? != 0,
        path: r.get(12)?,
    })
}

/// Rufzeichen normalisieren (Großbuchstaben, `-0` entfällt).
pub(super) fn normalize(call: &str) -> Result<String, String> {
    Callsign::parse(call.trim())
        .map(|c| c.to_string())
        .map_err(|_| format!("Ungültiges Rufzeichen: {call}"))
}

fn validate(s: &Station) -> Result<Station, String> {
    let mut s = s.clone();
    s.call = normalize(&s.call)?;
    // Wie die Oberfläche: auch bei anderen Aufrufern (Übernahme, Sicherung) getrimmt.
    s.name = s.name.trim().to_string();
    s.qth = s.qth.trim().to_string();
    s.notes = s.notes.trim().to_string();
    s.locator = s.locator.trim().to_string();
    s.email = s.email.trim().to_string();
    s.website = s.website.trim().to_string();
    // Anmeldedaten liegen je eigenem Rufzeichen in `station_logins`; die
    // alten Felder werden nie geschrieben (siehe `save_station`).
    s.login_user = String::new();
    s.login_method = LoginMethod::None;
    s.login_auto = true;
    if !s.locator.is_empty() && !locator::valid(&s.locator) {
        return Err("Ungültiger Locator".into());
    }
    if !s.email.is_empty() && !s.email.contains('@') {
        return Err("Ungültige E-Mail-Adresse".into());
    }
    if !s.website.is_empty() {
        weburl::validate_url(&s.website)?;
    }
    s.path = crate::route::normalize_path(&s.path, &s.call)?;
    Ok(s)
}

/// Ergebnis einer Übernahme von Stationsdaten (`changed` = JSON-Schlüssel in `FIELDS`-Reihenfolge).
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MergeOutcome {
    pub call: String,
    pub created: bool,
    pub changed: Vec<String>,
}

/// Prüft einen (getrimmten) empfangenen Wert wie `validate`; ungültige werden übersprungen.
fn peer_value_ok(key: &str, v: &str) -> bool {
    match key {
        "locator" => locator::valid(v),
        "email" => v.contains('@'),
        "website" => weburl::validate_url(v).is_ok(),
        _ => true,
    }
}

/// Bereitet einen empfangenen Wert für die Übernahme auf; `None` = überspringen.
/// Einzeilige Felder mit Steuerzeichen werden verworfen. Die Bemerkung darf
/// Zeilenumbrüche enthalten (vereinheitlicht auf `\n`), andere Steuerzeichen
/// werden entfernt; enthält sie eine Zeile, die wie eine hamterm-Steuerzeile
/// beginnt, wird sie ganz verworfen (sonst könnte sie beim Weitergeben als
/// Steuerzeile wirken). Der Locator wird in Großbuchstaben gespeichert.
fn peer_value(key: &str, raw: &str) -> Option<String> {
    let v = if key == "note" {
        let unified = raw.replace("\r\n", "\n").replace('\r', "\n");
        let cleaned: String = unified
            .chars()
            .filter(|&c| c == '\n' || !c.is_control())
            .collect();
        if cleaned
            .lines()
            .any(|l| l.trim_start().starts_with("[hamterm"))
        {
            return None;
        }
        cleaned
    } else {
        if raw.chars().any(char::is_control) {
            return None;
        }
        raw.to_string()
    };
    let v = v.trim();
    let v = if key == "locator" {
        v.to_ascii_uppercase()
    } else {
        v.to_string()
    };
    (!v.is_empty() && peer_value_ok(key, &v)).then_some(v)
}

impl Store {
    /// Speichert eine Station. Mit `old_call` wird der alte Eintrag ersetzt
    /// (Umbenennung); ohne ist ein vorhandenes Rufzeichen ein Fehler.
    pub fn save_station(&self, s: &Station, old_call: Option<&str>) -> Result<Station, String> {
        let s = validate(s)?;
        let old = old_call.map(normalize).transpose()?;
        let tx = self.write_tx()?;
        let exists = |c: &str| -> Result<bool, String> {
            tx.query_row("SELECT 1 FROM stations WHERE call = ?1", [c], |_| Ok(()))
                .optional()
                .map(|o| o.is_some())
                .map_err(map_err)
        };
        match &old {
            Some(o) if *o == s.call => {}
            Some(o) => {
                if exists(&s.call)? {
                    return Err(format!("Rufzeichen {} ist bereits vorhanden", s.call));
                }
                // Umbenennen statt Löschen: noch nicht übernommene alte
                // Anmeldefelder bleiben erhalten.
                tx.execute(
                    "UPDATE stations SET call = ?1 WHERE call = ?2",
                    [&s.call, o],
                )
                .map_err(map_err)?;
                // Anmeldedaten ziehen mit (Reste unter dem neuen Rufzeichen
                // aus einem früheren Löschen werden ersetzt).
                tx.execute("DELETE FROM station_logins WHERE call = ?1", [&s.call])
                    .map_err(map_err)?;
                tx.execute(
                    "UPDATE station_logins SET call = ?1 WHERE call = ?2",
                    [&s.call, o],
                )
                .map_err(map_err)?;
            }
            None => {
                if exists(&s.call)? {
                    return Err(format!("Rufzeichen {} ist bereits vorhanden", s.call));
                }
            }
        }
        // Die alten Anmeldefelder (`login_*`) schreibt nur noch die Übernahme:
        // neue Einträge bekommen die Vorgaben, vorhandene behalten ihre Werte
        // bis zur Übernahme (`Store::migrate_logins_to`).
        tx.execute(
            "INSERT INTO stations (call, kind, name, qth, locator, email, website, notes, preferred_port, path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (call) DO UPDATE SET kind = excluded.kind, name = excluded.name,
                 qth = excluded.qth, locator = excluded.locator, email = excluded.email,
                 website = excluded.website, notes = excluded.notes,
                 preferred_port = excluded.preferred_port, path = excluded.path",
            params![
                s.call,
                s.kind.as_str(),
                s.name,
                s.qth,
                s.locator,
                s.email,
                s.website,
                s.notes,
                s.preferred_port,
                s.path,
            ],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(s)
    }

    /// Löscht eine Station samt ihren Anmeldedaten (`station_logins`).
    pub fn delete_station(&self, call: &str) -> Result<(), String> {
        let call = normalize(call)?;
        let tx = self.write_tx()?;
        tx.execute("DELETE FROM stations WHERE call = ?1", [&call])
            .map_err(map_err)?;
        tx.execute("DELETE FROM station_logins WHERE call = ?1", [&call])
            .map_err(map_err)?;
        tx.commit().map_err(map_err)
    }

    /// Genauer Treffer (nach Normalisierung).
    pub fn station(&self, call: &str) -> Result<Option<Station>, String> {
        let Ok(call) = normalize(call) else {
            return Ok(None);
        };
        self.conn
            .query_row(
                &format!("SELECT {COLS} FROM stations WHERE call = ?1"),
                [call],
                from_row,
            )
            .optional()
            .map_err(map_err)
    }

    /// Zuordnungsregel: genauer Eintrag (mit SSID), sonst der Eintrag ohne
    /// SSID. Ein Eintrag mit SSID gilt nie für andere Rufzeichen.
    pub fn find_station(&self, call: &str) -> Result<Option<Station>, String> {
        let Ok(parsed) = Callsign::parse(call.trim()) else {
            return Ok(None);
        };
        if let Some(s) = self.station(&parsed.to_string())? {
            return Ok(Some(s));
        }
        if parsed.ssid != 0 {
            return self.station(&parsed.call);
        }
        Ok(None)
    }

    /// Übernimmt empfangene Stationsdaten: nur nicht-leere, gültige und
    /// abweichende Werte; vorhandene Werte werden nie gelöscht. Ohne passenden
    /// Eintrag wird bei neuen Daten ein Eintrag ohne SSID (Typ User) angelegt.
    pub fn merge_peer_info(&self, call: &str, info: &PeerInfo) -> Result<MergeOutcome, String> {
        let parsed =
            Callsign::parse(call.trim()).map_err(|_| format!("Ungültiges Rufzeichen: {call}"))?;
        let existing = self.find_station(call)?;
        if let Some(e) = &existing {
            let what = match e.kind {
                StationKind::User => None,
                StationKind::Digi => Some("Digi"),
                StationKind::Mailbox => Some("Mailbox"),
            };
            if let Some(what) = what {
                return Err(format!(
                    "Eintrag {} ist ein {what}-Eintrag; Stationsdaten werden nur für Benutzer übernommen",
                    e.call
                ));
            }
        }
        // Die Anmeldefelder eines vorhandenen Eintrags bleiben unberührt (Klon);
        // ein neuer Eintrag hat die Vorgaben.
        let mut s = existing.clone().unwrap_or_else(|| Station {
            call: parsed.call.clone(),
            ..Station::default()
        });
        let mut changed = Vec::new();
        for key in FIELDS {
            let Some(v) = info.fields.get(key).and_then(|raw| peer_value(key, raw)) else {
                continue;
            };
            let slot = match key {
                "name" => &mut s.name,
                "qth" => &mut s.qth,
                "locator" => &mut s.locator,
                "email" => &mut s.email,
                "website" => &mut s.website,
                // Eigene Notizen haben Vorrang: die Bemerkung füllt nur ein leeres Feld.
                "note" if s.notes.trim().is_empty() => &mut s.notes,
                _ => continue,
            };
            let same = if key == "locator" {
                slot.eq_ignore_ascii_case(&v)
            } else {
                *slot == v
            };
            if !same {
                *slot = v;
                changed.push(key.to_string());
            }
        }
        if changed.is_empty() {
            let call = existing.map_or(parsed.call, |e| e.call);
            return Ok(MergeOutcome {
                call,
                created: false,
                changed,
            });
        }
        let created = existing.is_none();
        let old = existing.map(|e| e.call);
        let saved = self.save_station(&s, old.as_deref())?;
        Ok(MergeOutcome {
            call: saved.call,
            created,
            changed,
        })
    }

    /// Sortiert nach Rufzeichen; Suche in Rufzeichen, Name und QTH.
    pub fn list_stations(
        &self,
        query: &str,
        kind: Option<StationKind>,
    ) -> Result<Vec<Station>, String> {
        let q = query.trim().to_lowercase();
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT {COLS} FROM stations ORDER BY call"))
            .map_err(map_err)?;
        let rows = stmt.query_map([], from_row).map_err(map_err)?;
        let mut out = Vec::new();
        for r in rows {
            let s = r.map_err(map_err)?;
            if kind.is_some_and(|k| k != s.kind) {
                continue;
            }
            if !q.is_empty()
                && ![&s.call, &s.name, &s.qth]
                    .iter()
                    .any(|f| f.to_lowercase().contains(&q))
            {
                continue;
            }
            out.push(s);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::LoginMethod;

    fn st(call: &str, kind: StationKind) -> Station {
        Station {
            call: call.into(),
            kind,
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

    fn info(pairs: &[(&str, &str)]) -> PeerInfo {
        PeerInfo {
            fields: pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }
    }

    #[test]
    fn save_trims_name_qth_and_notes() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE5DXL", StationKind::User);
        s.name = "  Rudi ".into();
        s.qth = "	Linz ".into();
        s.notes = "
 Zeile 1
 Zeile 2 
"
        .into();
        let saved = db.save_station(&s, None).unwrap();
        assert_eq!(saved.name, "Rudi");
        assert_eq!(saved.qth, "Linz");
        // Innen bleibt der Text unverändert, nur Anfang und Ende fallen weg.
        assert_eq!(
            saved.notes,
            "Zeile 1
 Zeile 2"
        );
        assert_eq!(db.station("OE5DXL").unwrap().unwrap(), saved);
    }

    #[test]
    fn merge_fills_empty_and_updates_changed() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE5DXL", StationKind::User);
        s.name = "Rudi".into();
        s.locator = "JN78".into();
        db.save_station(&s, None).unwrap();
        let out = db
            .merge_peer_info(
                "OE5DXL",
                &info(&[("name", "Rudolf"), ("qth", "Linz"), ("locator", "JN78")]),
            )
            .unwrap();
        assert!(!out.created);
        assert_eq!(out.changed, ["name", "qth"]);
        let got = db.station("OE5DXL").unwrap().unwrap();
        assert_eq!((got.name.as_str(), got.qth.as_str()), ("Rudolf", "Linz"));
        assert_eq!(got.locator, "JN78");
    }

    #[test]
    fn merge_never_clears() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE5DXL", StationKind::User);
        s.email = "a@b.at".into();
        db.save_station(&s, None).unwrap();
        for i in [info(&[]), info(&[("email", "  ")])] {
            let out = db.merge_peer_info("OE5DXL", &i).unwrap();
            assert!(out.changed.is_empty());
            assert_eq!(db.station("OE5DXL").unwrap().unwrap().email, "a@b.at");
        }
    }

    #[test]
    fn merge_uses_assignment_rule() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        db.save_station(&st("OE5DXL-7", StationKind::User), None)
            .unwrap();
        let out = db
            .merge_peer_info("OE5DXL-7", &info(&[("name", "Sieben")]))
            .unwrap();
        assert_eq!(out.call, "OE5DXL-7");
        assert_eq!(db.station("OE5DXL-7").unwrap().unwrap().name, "Sieben");
        assert_eq!(db.station("OE5DXL").unwrap().unwrap().name, "");
        let out = db
            .merge_peer_info("OE5DXL-3", &info(&[("name", "Basis")]))
            .unwrap();
        assert_eq!(out.call, "OE5DXL");
        assert_eq!(db.station("OE5DXL").unwrap().unwrap().name, "Basis");
    }

    #[test]
    fn merge_creates_base_entry() {
        let db = Store::open_memory().unwrap();
        let out = db
            .merge_peer_info("DL1ABC-8", &info(&[("name", "Anna")]))
            .unwrap();
        assert!(out.created);
        assert_eq!(out.call, "DL1ABC");
        assert_eq!(out.changed, ["name"]);
        let got = db.station("DL1ABC").unwrap().unwrap();
        assert_eq!(got.kind, StationKind::User);
        assert_eq!(got.name, "Anna");
        assert!(db.station("DL1ABC-8").unwrap().is_none());
    }

    #[test]
    fn merge_skips_invalid_values() {
        let db = Store::open_memory().unwrap();
        let out = db
            .merge_peer_info(
                "OE1ABC",
                &info(&[
                    ("name", "Ok"),
                    ("locator", "XX"),
                    ("website", "ftp://x"),
                    ("email", "kein"),
                ]),
            )
            .unwrap();
        assert_eq!(out.changed, ["name"]);
        let got = db.station("OE1ABC").unwrap().unwrap();
        assert_eq!(got.name, "Ok");
        assert!(got.locator.is_empty() && got.website.is_empty() && got.email.is_empty());
    }

    #[test]
    fn merge_note_goes_to_notes() {
        let db = Store::open_memory().unwrap();
        let out = db
            .merge_peer_info("OE1ABC", &info(&[("note", " Hallo ")]))
            .unwrap();
        assert_eq!(out.changed, ["note"]);
        assert_eq!(db.station("OE1ABC").unwrap().unwrap().notes, "Hallo");
    }

    #[test]
    fn merge_note_keeps_own_notes() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE1ABC", StationKind::User);
        s.notes = "Meine Notiz".into();
        db.save_station(&s, None).unwrap();
        let out = db
            .merge_peer_info("OE1ABC", &info(&[("note", "Fremd"), ("name", "Max")]))
            .unwrap();
        assert_eq!(out.changed, ["name"]);
        assert_eq!(db.station("OE1ABC").unwrap().unwrap().notes, "Meine Notiz");
        // Nur Leerraum gilt als leer und wird gefüllt.
        let mut s = st("OE1XYZ", StationKind::User);
        s.notes = "  \n ".into();
        db.save_station(&s, None).unwrap();
        let out = db
            .merge_peer_info("OE1XYZ", &info(&[("note", "Fremd")]))
            .unwrap();
        assert_eq!(out.changed, ["note"]);
        assert_eq!(db.station("OE1XYZ").unwrap().unwrap().notes, "Fremd");
    }

    #[test]
    fn merge_skips_single_line_values_with_control_chars() {
        let db = Store::open_memory().unwrap();
        let out = db
            .merge_peer_info(
                "OE1ABC",
                &info(&[
                    ("name", "Max\rMuster"),
                    ("qth", "Linz\n"),
                    ("locator", "JN67\tNT"),
                    ("email", "a@b.at\u{7}"),
                    ("website", "https://x.at\u{1b}[2J"),
                    ("note", "ok"),
                ]),
            )
            .unwrap();
        assert_eq!(out.changed, ["note"]);
        let got = db.station("OE1ABC").unwrap().unwrap();
        assert!(got.name.is_empty() && got.qth.is_empty() && got.locator.is_empty());
        assert!(got.email.is_empty() && got.website.is_empty());
    }

    #[test]
    fn merge_note_line_breaks_and_control_chars() {
        let db = Store::open_memory().unwrap();
        db.merge_peer_info(
            "OE1ABC",
            &info(&[("note", "Zeile 1\r\nZeile 2\rZeile 3\u{1b}[31m\u{7}\tEnde")]),
        )
        .unwrap();
        assert_eq!(
            db.station("OE1ABC").unwrap().unwrap().notes,
            "Zeile 1\nZeile 2\nZeile 3[31mEnde"
        );
    }

    #[test]
    fn merge_note_with_control_line_is_skipped() {
        let db = Store::open_memory().unwrap();
        for note in [
            "Hallo\n[hamterm:info?]",
            "  [hamterm-0.1.1]\nText",
            "x\r  [hamterm:info T {}]",
        ] {
            let out = db
                .merge_peer_info("OE1ABC", &info(&[("note", note)]))
                .unwrap();
            assert!(out.changed.is_empty(), "{note:?}");
        }
        assert!(db.station("OE1ABC").unwrap().is_none());
        // Mitten in der Zeile ist es harmlos.
        let out = db
            .merge_peer_info("OE1ABC", &info(&[("note", "siehe [hamterm-0.1.1]")]))
            .unwrap();
        assert_eq!(out.changed, ["note"]);
    }

    #[test]
    fn merge_refuses_digi_and_mailbox_entries() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE2XZR", StationKind::Mailbox), None)
            .unwrap();
        db.save_station(&st("OE5XBL", StationKind::Digi), None)
            .unwrap();
        let err = db
            .merge_peer_info("OE2XZR-8", &info(&[("name", "X")]))
            .unwrap_err();
        assert!(err.contains("OE2XZR") && err.contains("Mailbox"), "{err}");
        let err = db
            .merge_peer_info("OE5XBL", &info(&[("name", "X")]))
            .unwrap_err();
        assert!(
            err.contains("Digi") && err.contains("nur für Benutzer"),
            "{err}"
        );
        assert_eq!(db.station("OE2XZR").unwrap().unwrap().name, "");
        assert_eq!(db.station("OE5XBL").unwrap().unwrap().name, "");
    }

    #[test]
    fn merge_locator_case_insensitive_and_uppercased() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE1ABC", StationKind::User);
        s.locator = "JN67NT".into();
        db.save_station(&s, None).unwrap();
        let out = db
            .merge_peer_info("OE1ABC", &info(&[("locator", "jn67nt")]))
            .unwrap();
        assert!(out.changed.is_empty());
        assert_eq!(db.station("OE1ABC").unwrap().unwrap().locator, "JN67NT");
        db.merge_peer_info("OE1XYZ", &info(&[("locator", "jn78sh")]))
            .unwrap();
        assert_eq!(db.station("OE1XYZ").unwrap().unwrap().locator, "JN78SH");
    }

    #[test]
    fn merge_trims_values() {
        let db = Store::open_memory().unwrap();
        db.merge_peer_info(
            "OE1ABC",
            &info(&[("name", "  Max "), ("locator", " JN67 ")]),
        )
        .unwrap();
        let got = db.station("OE1ABC").unwrap().unwrap();
        assert_eq!((got.name.as_str(), got.locator.as_str()), ("Max", "JN67"));
    }

    #[test]
    fn merge_nothing_new_creates_nothing() {
        let db = Store::open_memory().unwrap();
        let out = db.merge_peer_info("OE1ABC", &info(&[])).unwrap();
        assert!(!out.created && out.changed.is_empty());
        assert!(db.station("OE1ABC").unwrap().is_none());
        let out = db
            .merge_peer_info("OE1ABC", &info(&[("locator", "XX")]))
            .unwrap();
        assert!(!out.created && out.changed.is_empty());
        assert!(db.list_stations("", None).unwrap().is_empty());
    }

    #[test]
    fn save_and_find_exact_and_base() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("oe5dxl", StationKind::User), None)
            .unwrap();
        db.save_station(&st("OE2XZR-8", StationKind::Mailbox), None)
            .unwrap();
        assert_eq!(db.find_station("OE5DXL-7").unwrap().unwrap().call, "OE5DXL");
        assert_eq!(
            db.find_station("OE2XZR-8").unwrap().unwrap().kind,
            StationKind::Mailbox
        );
        assert!(db.find_station("OE2XZR").unwrap().is_none());
        assert_eq!(db.station("oe5dxl-0").unwrap().unwrap().call, "OE5DXL");
    }

    #[test]
    fn exact_entry_wins_over_base() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        db.save_station(&st("OE5DXL-7", StationKind::Digi), None)
            .unwrap();
        assert_eq!(
            db.find_station("OE5DXL-7").unwrap().unwrap().call,
            "OE5DXL-7"
        );
        assert_eq!(db.find_station("OE5DXL-1").unwrap().unwrap().call, "OE5DXL");
    }

    #[test]
    fn validation() {
        let db = Store::open_memory().unwrap();
        assert!(db.save_station(&st("!!", StationKind::User), None).is_err());
        let mut s = st("OE1ABC", StationKind::User);
        s.locator = "XX".into();
        assert!(db.save_station(&s, None).is_err());
        s.locator = String::new();
        s.website = "ftp://x".into();
        assert!(db.save_station(&s, None).is_err());
        s.website = String::new();
        s.email = "abc".into();
        assert!(db.save_station(&s, None).is_err());
        s.email = "a@b.at".into();
        s.locator = "JN67".into();
        s.website = "https://example.org".into();
        db.save_station(&s, None).unwrap();
        assert!(db.save_station(&s, None).is_err());
        db.save_station(&st("OE1XYZ", StationKind::User), None)
            .unwrap();
        // Umbenennung auf ein vorhandenes Rufzeichen scheitert
        assert!(db
            .save_station(&st("OE1ABC", StationKind::User), Some("OE1XYZ"))
            .is_err());
        assert_eq!(db.list_stations("", None).unwrap().len(), 2);
    }

    #[test]
    fn rename_keeps_single_entry() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        db.save_station(&st("OE5DXL-1", StationKind::User), Some("OE5DXL"))
            .unwrap();
        let all = db.list_stations("", None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].call, "OE5DXL-1");
    }

    #[test]
    fn rename_to_same_call_updates_entry() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        let mut s = st("oe5dxl-0", StationKind::Digi);
        s.name = "Neu".into();
        let saved = db.save_station(&s, Some("OE5DXL")).unwrap();
        assert_eq!(saved.call, "OE5DXL");
        let all = db.list_stations("", None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(
            (all[0].kind, all[0].name.as_str()),
            (StationKind::Digi, "Neu")
        );
    }

    #[test]
    fn list_filters_and_searches() {
        let db = Store::open_memory().unwrap();
        let mut a = st("OE5DXL", StationKind::User);
        a.name = "Franz".into();
        a.qth = "Linz".into();
        db.save_station(&a, None).unwrap();
        db.save_station(&st("OE2XZR-8", StationKind::Mailbox), None)
            .unwrap();
        assert_eq!(db.list_stations("oe5", None).unwrap().len(), 1);
        assert_eq!(db.list_stations("FRANZ", None).unwrap().len(), 1);
        assert_eq!(db.list_stations("linz", None).unwrap().len(), 1);
        assert_eq!(db.list_stations("", None).unwrap()[0].call, "OE2XZR-8");
        let m = db.list_stations("", Some(StationKind::Mailbox)).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].call, "OE2XZR-8");
        db.delete_station("oe5dxl").unwrap();
        assert!(db.station("OE5DXL").unwrap().is_none());
    }

    #[test]
    fn newer_schema_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        let before = std::fs::read(&p).unwrap();
        let err = Store::open(&p).err().unwrap();
        assert!(err.contains("neueren"));
        assert_eq!(std::fs::read(&p).unwrap(), before);
    }

    #[test]
    fn v1_without_log_tables_is_repaired() {
        // Entwicklungsstand: Version 1, aber nur die Stationstabelle.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE stations (
                    call TEXT PRIMARY KEY NOT NULL,
                    kind TEXT NOT NULL,
                    name TEXT NOT NULL DEFAULT '',
                    qth TEXT NOT NULL DEFAULT '',
                    locator TEXT NOT NULL DEFAULT '',
                    email TEXT NOT NULL DEFAULT '',
                    website TEXT NOT NULL DEFAULT '',
                    notes TEXT NOT NULL DEFAULT '',
                    preferred_port INTEGER
                );
                INSERT INTO stations (call, kind) VALUES ('OE2XZR', 'User');",
            )
            .unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
        }
        let db = Store::open(&p).unwrap();
        for t in ["log", "log_visits"] {
            let n: i64 = db
                .conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [t],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "Tabelle {t} fehlt");
        }
        assert!(db.station("OE2XZR").unwrap().is_some(), "Daten bleiben");
        let id = db
            .log_open(&crate::store::NewLogEntry {
                started_ms: 1000,
                local: "OE2WAO".into(),
                remote: "OE2XZR".into(),
                via: vec![],
                incoming: false,
                port_id: 1,
                port_name: "HAMNET".into(),
            })
            .unwrap();
        assert!(id > 0);
        let v: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, crate::store::SCHEMA_VERSION);
    }

    #[test]
    fn migrates_v1_to_v2_keeps_rows() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let c = rusqlite::Connection::open(&p).unwrap();
            c.execute_batch(
                "CREATE TABLE stations (
                    call TEXT PRIMARY KEY NOT NULL,
                    kind TEXT NOT NULL,
                    name TEXT NOT NULL DEFAULT '',
                    qth TEXT NOT NULL DEFAULT '',
                    locator TEXT NOT NULL DEFAULT '',
                    email TEXT NOT NULL DEFAULT '',
                    website TEXT NOT NULL DEFAULT '',
                    notes TEXT NOT NULL DEFAULT '',
                    preferred_port INTEGER
                );
                CREATE TABLE log (id INTEGER PRIMARY KEY);
                CREATE TABLE log_visits (id INTEGER PRIMARY KEY);
                INSERT INTO stations (call, kind, name) VALUES ('OE2XZR-8', 'mailbox', 'Box');
                INSERT INTO stations (call, kind) VALUES ('OE5DXL', 'user');",
            )
            .unwrap();
            c.pragma_update(None, "user_version", 1).unwrap();
        }
        let db = Store::open(&p).unwrap();
        let v: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, crate::store::SCHEMA_VERSION);
        assert_eq!(db.list_stations("", None).unwrap().len(), 2);
        let s = db.station("OE2XZR-8").unwrap().unwrap();
        assert_eq!(s.name, "Box");
        assert_eq!(s.kind, StationKind::Mailbox);
        assert_eq!(s.login_user, "");
        assert_eq!(s.login_method, LoginMethod::None);
        assert!(s.login_auto);
        // Erneutes Öffnen ändert nichts und scheitert nicht.
        drop(db);
        assert_eq!(
            Store::open(&p)
                .unwrap()
                .list_stations("", None)
                .unwrap()
                .len(),
            2
        );
    }

    /// Version 3 ohne Spalte `path` (bis 0.8.2): Spalte kommt dazu, Daten bleiben.
    #[test]
    fn v3_without_path_gets_column_and_keeps_rows() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        {
            let db = Store::open(&p).unwrap();
            let mut s = st("OE2XZR-8", StationKind::Mailbox);
            s.name = "Box".into();
            s.preferred_port = Some(3);
            db.save_station(&s, None).unwrap();
            db.conn
                .execute_batch("ALTER TABLE stations DROP COLUMN path;")
                .unwrap();
        }
        let db = Store::open(&p).unwrap();
        let s = db.station("OE2XZR-8").unwrap().unwrap();
        assert_eq!(
            (s.name.as_str(), s.preferred_port, s.path.as_str()),
            ("Box", Some(3), "")
        );
        let mut s2 = s.clone();
        s2.path = "v db0abc oe2xzr".into();
        db.save_station(&s2, Some("OE2XZR-8")).unwrap();
        drop(db);
        let db = Store::open(&p).unwrap();
        assert_eq!(
            db.station("OE2XZR-8").unwrap().unwrap().path,
            "V DB0ABC, OE2XZR"
        );
    }

    #[test]
    fn path_is_checked_and_normalized_on_save() {
        let db = Store::open_memory().unwrap();
        let mut s = st("OE2XZR-8", StationKind::Mailbox);
        s.path = " oe2xgr,v db0xyz  oe2xzr ".into();
        let saved = db.save_station(&s, None).unwrap();
        assert_eq!(saved.path, "OE2XGR, V DB0XYZ, OE2XZR");
        assert_eq!(db.station("OE2XZR-8").unwrap().unwrap(), saved);
        s.path = "OE2XGR, V".into();
        assert_eq!(
            db.save_station(&s, Some("OE2XZR-8")).unwrap_err(),
            "Rufzeichen nach V fehlt"
        );
        assert_eq!(
            db.station("OE2XZR-8").unwrap().unwrap().path,
            "OE2XGR, V DB0XYZ, OE2XZR",
            "ungültiger Pfad ändert nichts"
        );
        s.path = "   ".into();
        assert_eq!(db.save_station(&s, Some("OE2XZR-8")).unwrap().path, "");
    }

    #[test]
    fn fresh_database_has_login_columns() {
        let db = Store::open_memory().unwrap();
        let v: i64 = db
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, crate::store::SCHEMA_VERSION);
        let mut s = st("OE2XZR-8", StationKind::Mailbox);
        s.login_method = LoginMethod::Password;
        db.save_station(&s, None).unwrap();
    }

    /// Alte Anmeldefelder setzen (nur noch über eine alte Datenbank möglich).
    fn set_legacy_login(db: &Store, call: &str) {
        db.conn
            .execute(
                "UPDATE stations SET login_user = 'rudi', login_method = 'password',
                     login_auto = 0 WHERE call = ?1",
                [call],
            )
            .unwrap();
    }

    #[test]
    fn legacy_login_fields_are_read() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE2XZR", StationKind::Digi), None)
            .unwrap();
        set_legacy_login(&db, "OE2XZR");
        let got = db.station("OE2XZR").unwrap().unwrap();
        assert_eq!(got.login_user, "rudi");
        assert_eq!(got.login_method, LoginMethod::Password);
        assert!(!got.login_auto);
        assert_eq!(db.list_stations("", None).unwrap()[0], got);
    }

    #[test]
    fn merge_keeps_login_fields() {
        let db = Store::open_memory().unwrap();
        db.save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        set_legacy_login(&db, "OE5DXL");
        let out = db
            .merge_peer_info("OE5DXL", &info(&[("name", "Rudolf")]))
            .unwrap();
        assert_eq!(out.changed, ["name"]);
        let got = db.station("OE5DXL").unwrap().unwrap();
        assert_eq!(got.name, "Rudolf");
        assert_eq!(got.login_user, "rudi");
        assert_eq!(got.login_method, LoginMethod::Password);
        assert!(!got.login_auto);
        // Neuer Eintrag aus der Übernahme: Vorgaben.
        db.merge_peer_info("DL1ABC", &info(&[("name", "Anna")]))
            .unwrap();
        let n = db.station("DL1ABC").unwrap().unwrap();
        assert_eq!(
            (n.login_user.as_str(), n.login_method, n.login_auto),
            ("", LoginMethod::None, true)
        );
    }

    #[test]
    fn station_json_without_login_fields_uses_defaults() {
        let s: Station = serde_json::from_str(
            r#"{"call":"OE1ABC","kind":"User","name":"","qth":"","locator":"","email":"","website":"","notes":"","preferred_port":null}"#,
        )
        .unwrap();
        assert!(s.login_auto);
        assert_eq!(s.login_method, LoginMethod::None);
        assert_eq!(s.login_user, "");
    }

    #[test]
    fn reopen_file_keeps_data() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("h.db");
        Store::open(&p)
            .unwrap()
            .save_station(&st("OE5DXL", StationKind::User), None)
            .unwrap();
        assert!(Store::open(&p)
            .unwrap()
            .station("OE5DXL")
            .unwrap()
            .is_some());
    }
}
