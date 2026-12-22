//! Anmeldedaten je Paar (Gegenstelle, eigenes Grundrufzeichen).
//!
//! `call` ist die Gegenstelle genau wie in `stations` (mit SSID),
//! `own_call` das eigene Grundrufzeichen ohne SSID. Passwörter liegen im
//! Tresor (`Vault::get_login`).

use hamterm_ax25::Callsign;
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::stations::normalize;
use super::{map_err, Store};
use crate::login::LoginMethod;

pub(super) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS station_logins (
    call TEXT NOT NULL,
    own_call TEXT NOT NULL,
    login_user TEXT NOT NULL DEFAULT '',
    login_method TEXT NOT NULL DEFAULT 'none',
    login_auto INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (call, own_call)
);";

/// Tabellen dieses Teils (für die Vollständigkeitsprüfung beim Öffnen).
pub(super) const TABLES: &[&str] = &["station_logins"];

/// Anmeldung an einer Gegenstelle als ein eigenes Rufzeichen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StationLogin {
    pub call: String,
    pub own_call: String,
    pub login_user: String,
    pub login_method: LoginMethod,
    pub login_auto: bool,
}

/// Eigenes Grundrufzeichen: Großbuchstaben, ohne SSID.
pub(crate) fn own_base(call: &str) -> Result<String, String> {
    Callsign::parse(call.trim())
        .map(|c| c.call)
        .map_err(|_| format!("Ungültiges Rufzeichen: {call}"))
}

/// Schlüssel in `mail_meta` (gehört zu keinem Sicherungsteil, bleibt beim
/// Einspielen also stehen): eigenes Rufzeichen der Übernahme alter Anmeldedaten.
const META_LOGIN_OWNER: &str = "login_migration_owner";

const COLS: &str = "call, own_call, login_user, login_method, login_auto";

fn from_row(r: &Row) -> rusqlite::Result<StationLogin> {
    let method: String = r.get(3)?;
    Ok(StationLogin {
        call: r.get(0)?,
        own_call: r.get(1)?,
        login_user: r.get(2)?,
        login_method: LoginMethod::parse(&method),
        login_auto: r.get::<_, i64>(4)? != 0,
    })
}

impl Store {
    /// Alle Anmeldungen an der Gegenstelle `call` (genauer Treffer), nach
    /// eigenem Rufzeichen sortiert.
    pub fn station_logins(&self, call: &str) -> Result<Vec<StationLogin>, String> {
        let Ok(call) = normalize(call) else {
            return Ok(Vec::new());
        };
        let mut st = self
            .conn
            .prepare(&format!(
                "SELECT {COLS} FROM station_logins WHERE call = ?1 ORDER BY own_call"
            ))
            .map_err(map_err)?;
        let rows = st.query_map([call], from_row).map_err(map_err)?;
        rows.collect::<Result<_, _>>().map_err(map_err)
    }

    /// Anmeldung an `call` (genauer Treffer) als eigenes Rufzeichen `own_call`
    /// (eine SSID zählt nicht).
    pub fn station_login(
        &self,
        call: &str,
        own_call: &str,
    ) -> Result<Option<StationLogin>, String> {
        let (Ok(call), Ok(own)) = (normalize(call), own_base(own_call)) else {
            return Ok(None);
        };
        self.conn
            .query_row(
                &format!("SELECT {COLS} FROM station_logins WHERE call = ?1 AND own_call = ?2"),
                [call, own],
                from_row,
            )
            .optional()
            .map_err(map_err)
    }

    /// Speichert eine Anmeldung; Verfahren `None` mit leerem Benutzer löscht sie.
    pub fn save_station_login(&self, l: &StationLogin) -> Result<(), String> {
        let call = normalize(&l.call)?;
        let own = own_base(&l.own_call)?;
        let user = l.login_user.trim();
        if user.chars().any(char::is_control) {
            return Err("Ungültiger Benutzername".into());
        }
        if l.login_method == LoginMethod::None && user.is_empty() {
            self.conn
                .execute(
                    "DELETE FROM station_logins WHERE call = ?1 AND own_call = ?2",
                    [call, own],
                )
                .map_err(map_err)?;
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT OR REPLACE INTO station_logins (call, own_call, login_user, login_method, login_auto)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    call,
                    own,
                    user,
                    l.login_method.as_str(),
                    i64::from(l.login_auto)
                ],
            )
            .map_err(map_err)?;
        Ok(())
    }

    /// Ziel der Übernahme alter Anmeldedaten: beim ersten Aufruf `current`
    /// (Grundrufzeichen, gemerkt in `mail_meta`), danach immer das gemerkte –
    /// auch wenn sich das Mail-Rufzeichen inzwischen geändert hat. So landen
    /// die Tresor-Einträge bei demselben Rufzeichen wie die Datenbank-Zeilen,
    /// selbst wenn der Tresor-Teil erst bei einem späteren Start gelingt.
    /// `None`: noch nichts gemerkt und `current` ungültig.
    pub fn login_migration_owner(&self, current: &str) -> Result<Option<String>, String> {
        let tx = self.write_tx()?;
        let stored: Option<String> = tx
            .query_row(
                "SELECT value FROM mail_meta WHERE key = ?1",
                [META_LOGIN_OWNER],
                |r| r.get(0),
            )
            .optional()
            .map_err(map_err)?;
        if let Some(own) = stored.filter(|o| !o.is_empty()) {
            return Ok(Some(own));
        }
        let Ok(own) = own_base(current) else {
            return Ok(None);
        };
        tx.execute(
            "INSERT OR REPLACE INTO mail_meta (key, value) VALUES (?1, ?2)",
            [META_LOGIN_OWNER, &own],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(Some(own))
    }

    /// Übernahme: Anmeldefelder der Kontakte (alte Spalten `stations.login_*`,
    /// Verfahren ≠ none oder Benutzer ≠ leer) gehören dem eigenen Rufzeichen
    /// `own_call`. Kopiert sie nach `station_logins` (vorhandene Zeile wird
    /// ersetzt) und setzt die alten Spalten auf die Vorgaben zurück. Eine
    /// Schreibtransaktion, wiederholbar; liefert die Zahl übernommener Kontakte.
    pub fn migrate_logins_to(&self, own_call: &str) -> Result<usize, String> {
        let own = own_base(own_call)?;
        let tx = self.write_tx()?;
        let moved = tx
            .execute(
                "INSERT OR REPLACE INTO station_logins (call, own_call, login_user, login_method, login_auto)
                 SELECT call, ?1, login_user, login_method, login_auto FROM stations
                 WHERE login_method != 'none' OR login_user != ''",
                [&own],
            )
            .map_err(map_err)?;
        tx.execute(
            "UPDATE stations SET login_user = '', login_method = 'none', login_auto = 1
             WHERE login_method != 'none' OR login_user != '' OR login_auto != 1",
            [],
        )
        .map_err(map_err)?;
        tx.commit().map_err(map_err)?;
        Ok(moved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::login::LoginMethod;
    use crate::store::{Station, StationKind, Store};

    fn login(call: &str, own: &str, user: &str, method: LoginMethod) -> StationLogin {
        StationLogin {
            call: call.into(),
            own_call: own.into(),
            login_user: user.into(),
            login_method: method,
            login_auto: true,
        }
    }

    fn mailbox(db: &Store, call: &str) {
        db.save_station(
            &Station {
                call: call.into(),
                kind: StationKind::Mailbox,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    }

    #[test]
    fn logins_per_own_call_are_separate() {
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        db.save_station_login(&login("oe2xzr-8", "oe2wao-3", "wao", LoginMethod::Numbers))
            .unwrap();
        db.save_station_login(&login("OE2XZR-8", "OE2XKL", "xkl", LoginMethod::Password))
            .unwrap();
        let wao = db.station_login("OE2XZR-8", "OE2WAO").unwrap().unwrap();
        assert_eq!(
            wao,
            StationLogin {
                call: "OE2XZR-8".into(),
                own_call: "OE2WAO".into(),
                login_user: "wao".into(),
                login_method: LoginMethod::Numbers,
                login_auto: true,
            }
        );
        let xkl = db.station_login("OE2XZR-8", "OE2XKL-1").unwrap().unwrap();
        assert_eq!(
            (xkl.login_user.as_str(), xkl.login_method),
            ("xkl", LoginMethod::Password)
        );
        let all = db.station_logins("oe2xzr-8").unwrap();
        assert_eq!(all.len(), 2);
        // Ein anderes Rufzeichen hat keine Anmeldung, die Gegenstelle ohne
        // SSID ist ein anderer Eintrag.
        assert_eq!(db.station_login("OE2XZR-8", "OE2ABC").unwrap(), None);
        assert_eq!(db.station_login("OE2XZR", "OE2WAO").unwrap(), None);
        // Methode None und leerer Benutzer löscht die Zeile.
        db.save_station_login(&login("OE2XZR-8", "OE2XKL", " ", LoginMethod::None))
            .unwrap();
        assert_eq!(db.station_login("OE2XZR-8", "OE2XKL").unwrap(), None);
        assert_eq!(db.station_logins("OE2XZR-8").unwrap().len(), 1);
        // Steuerzeichen im Benutzer werden abgewiesen.
        assert!(db
            .save_station_login(&login("OE2XZR-8", "OE2WAO", "a\nb", LoginMethod::Numbers))
            .is_err());
    }

    /// Anmeldefelder im alten Format (`stations.login_*`), wie sie eine
    /// Datenbank oder Sicherung von vor mehreren Rufzeichen mitbringt.
    fn legacy_login(db: &Store, call: &str, user: &str, method: LoginMethod, auto: bool) {
        db.conn
            .execute(
                "UPDATE stations SET login_user = ?2, login_method = ?3, login_auto = ?4
                 WHERE call = ?1",
                params![call, user, method.as_str(), i64::from(auto)],
            )
            .unwrap();
    }

    #[test]
    fn legacy_login_moves_to_migrated_call() {
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        legacy_login(&db, "OE2XZR-8", "oe2wao", LoginMethod::Numbers, false);
        mailbox(&db, "OE5BOX");
        assert_eq!(db.migrate_logins_to("OE2WAO").unwrap(), 1);
        let got = db.station_login("OE2XZR-8", "OE2WAO").unwrap().unwrap();
        assert_eq!(
            got,
            StationLogin {
                call: "OE2XZR-8".into(),
                own_call: "OE2WAO".into(),
                login_user: "oe2wao".into(),
                login_method: LoginMethod::Numbers,
                login_auto: false,
            }
        );
        // Alte Spalten auf die Vorgaben zurückgesetzt.
        let st = db.station("OE2XZR-8").unwrap().unwrap();
        assert_eq!(
            (st.login_user.as_str(), st.login_method, st.login_auto),
            ("", LoginMethod::None, true)
        );
        assert!(db.station_logins("OE5BOX").unwrap().is_empty());
        // Zweiter Aufruf ändert nichts.
        assert_eq!(db.migrate_logins_to("OE2WAO").unwrap(), 0);
        assert_eq!(db.station_logins("OE2XZR-8").unwrap(), vec![got]);
        // Ein neues Rufzeichen hat keine Anmeldung.
        assert_eq!(db.station_login("OE2XZR-8", "OE2XKL").unwrap(), None);
    }

    #[test]
    fn save_station_never_writes_legacy_login_fields() {
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        db.save_station_login(&login("OE2XZR-8", "OE2WAO", "neu", LoginMethod::Password))
            .unwrap();
        let with_legacy = |call: &str| Station {
            call: call.into(),
            kind: StationKind::Mailbox,
            login_user: "alt".into(),
            login_method: LoginMethod::Numbers,
            login_auto: false,
            ..Default::default()
        };
        // Ändern, Umbenennen und Neuanlage mit gesetzten alten Feldern.
        db.save_station(&with_legacy("OE2XZR-8"), Some("OE2XZR-8"))
            .unwrap();
        db.save_station(&with_legacy("OE2XZR-9"), Some("OE2XZR-8"))
            .unwrap();
        db.save_station(&with_legacy("OE5BOX"), None).unwrap();
        for c in ["OE2XZR-9", "OE5BOX"] {
            let st = db.station(c).unwrap().unwrap();
            assert_eq!(
                (st.login_user.as_str(), st.login_method, st.login_auto),
                ("", LoginMethod::None, true),
                "{c}"
            );
        }
        // Die Übernahme beim nächsten Start findet nichts und überschreibt nichts.
        assert_eq!(db.migrate_logins_to("OE2WAO").unwrap(), 0);
        let got = db.station_login("OE2XZR-9", "OE2WAO").unwrap().unwrap();
        assert_eq!(
            (got.login_user.as_str(), got.login_method),
            ("neu", LoginMethod::Password)
        );
        assert!(db.station_logins("OE5BOX").unwrap().is_empty());
    }

    #[test]
    fn save_station_keeps_unmigrated_legacy_login() {
        // Scheiterte die Übernahme, gehen die alten Daten beim Speichern
        // (auch Umbenennen) nicht verloren.
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        legacy_login(&db, "OE2XZR-8", "wao", LoginMethod::Numbers, false);
        db.save_station(
            &Station {
                call: "OE2XZR-9".into(),
                kind: StationKind::Mailbox,
                name: "Box".into(),
                ..Default::default()
            },
            Some("OE2XZR-8"),
        )
        .unwrap();
        assert_eq!(db.station("OE2XZR-9").unwrap().unwrap().name, "Box");
        assert_eq!(db.migrate_logins_to("OE2WAO").unwrap(), 1);
        let got = db.station_login("OE2XZR-9", "OE2WAO").unwrap().unwrap();
        assert_eq!(
            (got.login_user.as_str(), got.login_method, got.login_auto),
            ("wao", LoginMethod::Numbers, false)
        );
    }

    #[test]
    fn login_migration_owner_is_recorded_once() {
        let db = Store::open_memory().unwrap();
        assert_eq!(db.login_migration_owner(" ").unwrap(), None);
        assert_eq!(
            db.login_migration_owner("oe2wao-3").unwrap().as_deref(),
            Some("OE2WAO")
        );
        // Ein später geändertes Mail-Rufzeichen ändert das Ziel nicht.
        assert_eq!(
            db.login_migration_owner("OE2XKL").unwrap().as_deref(),
            Some("OE2WAO")
        );
        assert_eq!(
            db.login_migration_owner("").unwrap().as_deref(),
            Some("OE2WAO")
        );
    }

    #[test]
    fn rename_contact_takes_logins_along() {
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        db.save_station_login(&login("OE2XZR-8", "OE2WAO", "wao", LoginMethod::Numbers))
            .unwrap();
        db.save_station_login(&login("OE2XZR-8", "OE2XKL", "xkl", LoginMethod::Numbers))
            .unwrap();
        db.save_station(
            &Station {
                call: "OE2XZR-9".into(),
                kind: StationKind::Mailbox,
                ..Default::default()
            },
            Some("OE2XZR-8"),
        )
        .unwrap();
        assert!(db.station_logins("OE2XZR-8").unwrap().is_empty());
        let moved = db.station_logins("OE2XZR-9").unwrap();
        assert_eq!(moved.len(), 2);
        assert!(moved.iter().all(|l| l.call == "OE2XZR-9"));
        // Speichern unter demselben Rufzeichen lässt die Anmeldungen stehen.
        db.save_station(
            &Station {
                call: "OE2XZR-9".into(),
                kind: StationKind::Digi,
                ..Default::default()
            },
            Some("OE2XZR-9"),
        )
        .unwrap();
        assert_eq!(db.station_logins("OE2XZR-9").unwrap().len(), 2);
    }

    #[test]
    fn delete_contact_removes_logins() {
        let db = Store::open_memory().unwrap();
        mailbox(&db, "OE2XZR-8");
        mailbox(&db, "OE2XZR");
        db.save_station_login(&login("OE2XZR-8", "OE2WAO", "wao", LoginMethod::Numbers))
            .unwrap();
        db.save_station_login(&login("OE2XZR", "OE2WAO", "wao", LoginMethod::Numbers))
            .unwrap();
        db.delete_station("OE2XZR-8").unwrap();
        assert!(db.station_logins("OE2XZR-8").unwrap().is_empty());
        assert_eq!(db.station_logins("OE2XZR").unwrap().len(), 1);
    }

    #[test]
    fn existing_database_gets_logins_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        drop(Store::open(&path).unwrap());
        {
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch("DROP TABLE station_logins;").unwrap();
        }
        let db = Store::open(&path).unwrap();
        mailbox(&db, "OE2XZR-8");
        db.save_station_login(&login("OE2XZR-8", "OE2WAO", "wao", LoginMethod::Numbers))
            .unwrap();
        assert_eq!(db.station_logins("OE2XZR-8").unwrap().len(), 1);
    }
}
