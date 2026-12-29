//! Momentaufnahme der Datenbank (Sicherung) und Ersetzen einzelner Teile
//! (Einspielen).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::Connection;

use super::{map_err, Store, SCHEMA_VERSION};
use crate::backup::format::Part;
use crate::backup::RESTORE_COPY_PREFIX;

/// Tabellen eines Teils; `Settings`, `Secrets` und `StationKey` liegen nicht
/// in der Datenbank.
fn tables(part: Part) -> &'static [&'static str] {
    match part {
        // Der Vertrauensspeicher (Schlüssel der Gegenstellen) und die
        // Anmeldedaten je eigenem Rufzeichen gehören zu den Stationen.
        Part::Stations => &[
            "stations",
            "station_logins",
            "peer_keys",
            "h_seen",
            "group_keys",
        ],
        Part::Log => &["log", "log_visits"],
        // Nachrichten und Weg je Gespräch; die Rohframes sind ein flüchtiger
        // Zwischenspeicher.
        Part::Aprs => &["aprs_messages", "aprs_peers"],
        Part::Settings | Part::Secrets | Part::StationKey => &[],
    }
}

fn selected(parts: &[Part]) -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    for p in parts {
        for t in tables(*p) {
            if !v.contains(t) {
                v.push(t);
            }
        }
    }
    v
}

/// Temporäre Kopie, die beim Verlassen samt WAL-Dateien gelöscht wird.
struct TempCopy(PathBuf);

impl TempCopy {
    /// Legt die Datei exklusiv im Ordner `dir` an (nicht im gemeinsamen
    /// Temp-Ordner: die Daten sollen nur der Nutzer lesen können).
    fn create(dir: &Path, content: &[u8]) -> Result<TempCopy, String> {
        use std::io::Write;
        let t = TempCopy::name_in(dir);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&t.0)
            .map_err(|e| format!("Zwischendatei nicht anlegbar: {e}"))?;
        // Ab hier räumt `Drop` auf.
        f.write_all(content)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("Zwischendatei nicht schreibbar: {e}"))?;
        Ok(t)
    }

    fn name_in(dir: &Path) -> TempCopy {
        static N: AtomicU64 = AtomicU64::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        TempCopy(dir.join(format!(
            "{RESTORE_COPY_PREFIX}{}-{t}-{n}.db",
            std::process::id()
        )))
    }
}

impl Drop for TempCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        for ext in ["-wal", "-shm", "-journal"] {
            let mut s = self.0.clone().into_os_string();
            s.push(ext);
            let _ = std::fs::remove_file(s);
        }
    }
}

/// Eine fremde Sicherung darf nur die erwarteten Tabellen enthalten, keine
/// Trigger oder Sichten (die beim Einspielen Code ausführen könnten).
fn check_objects(path: &Path, tables: &[&str]) -> Result<(), String> {
    const BAD: &str = "Sicherung beschädigt: unerwartete Datenbankobjekte";
    let c = Connection::open(path).map_err(map_err)?;
    let odd: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type IN ('trigger', 'view')",
            [],
            |r| r.get(0),
        )
        .map_err(map_err)?;
    if odd != 0 {
        return Err(BAD.into());
    }
    for t in tables {
        let n: i64 = c
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [t],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if n != 1 {
            return Err(BAD.into());
        }
    }
    Ok(())
}

impl Store {
    /// Ordner der Hauptdatenbank (bei Datenbank im Speicher: Temp-Ordner).
    fn main_dir(&self) -> PathBuf {
        let file: Option<String> = self
            .conn
            .query_row(
                "SELECT file FROM pragma_database_list WHERE name = 'main'",
                [],
                |r| r.get(0),
            )
            .ok();
        file.filter(|f| !f.is_empty())
            .and_then(|f| Path::new(&f).parent().map(Path::to_path_buf))
            .unwrap_or_else(std::env::temp_dir)
    }

    /// Aktuelle Schema-Version (`PRAGMA user_version`).
    pub fn schema_version(&self) -> Result<i64, String> {
        self.conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(map_err)
    }

    /// Konsistente Kopie nach `dest` (`VACUUM INTO`); Tabellen der Teile, die
    /// nicht in `keep` stehen, sind in der Kopie leer. `dest` darf nicht
    /// existieren.
    pub fn snapshot_to(&self, dest: &Path, keep: &[Part]) -> Result<(), String> {
        if dest.exists() {
            return Err(format!("Zieldatei existiert schon: {}", dest.display()));
        }
        let dest_str = dest
            .to_str()
            .ok_or_else(|| "Pfad ist kein gültiger Text".to_string())?;
        self.conn
            .execute("VACUUM INTO ?1", [dest_str])
            .map_err(map_err)?;
        let result = (|| {
            let copy = Connection::open(dest).map_err(map_err)?;
            let keep = selected(keep);
            // Mail-Tabellen gehören zu keinem Teil: immer leeren.
            let all = [
                "stations",
                "station_logins",
                "peer_keys",
                "h_seen",
                "group_keys",
                "log",
                "log_visits",
                "aprs_messages",
                "aprs_peers",
                "aprs_frames",
                // Laufende Aussendungen gehören nicht in eine Sicherung.
                "aprs_own_bulletins",
                "aprs_own_objects",
            ]
            .into_iter()
            .chain(super::mail::TABLES.iter().copied());
            for t in all {
                if !keep.contains(&t) {
                    copy.execute(&format!("DELETE FROM {t}"), [])
                        .map_err(map_err)?;
                }
            }
            // Gelöschte Zeilen bleiben sonst in freien Seiten lesbar.
            copy.execute_batch("VACUUM").map_err(map_err)?;
            copy.close().map_err(|(_, e)| map_err(e))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(dest);
        }
        result
    }

    /// Ersetzt die Tabellen der `parts` durch die der Sicherung `snapshot`.
    /// Alles in einer Transaktion; bei Fehler bleibt die Datenbank unverändert.
    /// Die Sicherungsdatei selbst wird nie verändert (Migration läuft auf einer
    /// Kopie).
    pub fn restore_tables_from(&self, snapshot: &Path, parts: &[Part]) -> Result<(), String> {
        let tables = selected(parts);
        if tables.is_empty() {
            return Ok(());
        }
        let content =
            std::fs::read(snapshot).map_err(|e| format!("Sicherung nicht lesbar: {e}"))?;
        let tmp = TempCopy::create(&self.main_dir(), &content)?;
        drop(content);
        {
            let v: i64 = Connection::open(&tmp.0)
                .and_then(|c| c.query_row("PRAGMA user_version", [], |r| r.get(0)))
                .map_err(|e| format!("Sicherung ist keine gültige Datenbank: {e}"))?;
            if v > SCHEMA_VERSION {
                return Err("Die Sicherung stammt aus einer neueren hamterm-Version".into());
            }
            // Auf die aktuelle Version bringen und wieder schließen.
            Store::open(&tmp.0)?;
            check_objects(&tmp.0, &tables)?;
        }
        // Fremde Datei: keine Funktionen aus dem Schema ausführen.
        self.conn
            .execute_batch("PRAGMA trusted_schema = OFF")
            .map_err(map_err)?;
        let tmp_str = tmp
            .0
            .to_str()
            .ok_or_else(|| "Pfad ist kein gültiger Text".to_string())?;
        self.conn
            .execute("ATTACH DATABASE ?1 AS snap", [tmp_str])
            .map_err(map_err)?;
        let result = self.replace_tables(&tables);
        let detach = self
            .conn
            .execute_batch("DETACH DATABASE snap")
            .map_err(map_err);
        result.and(detach)
    }

    fn replace_tables(&self, tables: &[&str]) -> Result<(), String> {
        let tx = self.write_tx()?;
        for t in tables {
            let cols: Vec<String> = {
                let mut st = tx
                    .prepare(&format!(
                        "SELECT name FROM pragma_table_info('{t}', 'main')"
                    ))
                    .map_err(map_err)?;
                let rows = st
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(map_err)?;
                rows.collect::<Result<_, _>>().map_err(map_err)?
            };
            // Ein "Name" ohne passende Spalte würde als Text gelesen (SQLite);
            // darum vorher ausdrücklich prüfen.
            for c in &cols {
                let n: i64 = tx
                    .query_row(
                        &format!(
                            "SELECT count(*) FROM pragma_table_info('{t}', 'snap') WHERE name = ?1"
                        ),
                        [c],
                        |r| r.get(0),
                    )
                    .map_err(map_err)?;
                if n == 0 {
                    return Err(format!(
                        "Sicherung passt nicht zur Tabelle {t}: Spalte {c} fehlt"
                    ));
                }
            }
            let list = cols
                .iter()
                .map(|c| format!("\"{}\"", c.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(", ");
            // Vertrauensspeicher: Einspielen schwächt nie den lokalen Stand
            // (sonst würde ein Angreifer wieder zum Erstkontakt, die
            // Herabstufungswarnung entfiele). `h_seen` wird vereinigt,
            // `peer_keys` je Schlüssel (lokale Zeile gewinnt); bei Rufzeichen mit
            // lokalen Zeilen wird ein "unbestätigter" Schlüssel der Sicherung "strittig".
            let sql = match *t {
                // Gruppenschlüssel: Vereinigung nach Kennung, lokale Zeile gewinnt.
                // Unversiegelte Zeilen (32 Byte) nie übernehmen: Klartext gehört
                // nicht in die Datenbank (`groupkeys::seal_portable` läuft vorher).
                "group_keys" => format!(
                    "INSERT OR IGNORE INTO main.{t} ({list}) SELECT {list} FROM snap.{t}                      WHERE length(key) != 32"
                ),
                "h_seen" => {
                    format!("INSERT OR IGNORE INTO main.{t} ({list}) SELECT {list} FROM snap.{t}")
                }
                "peer_keys" => {
                    // Erst Rufzeichen mit lokalen Zeilen (sonst zählten die gleich
                    // eingefügten Zeilen als lokal), dann die übrigen unverändert.
                    let with_local = format!(
                        "INSERT OR IGNORE INTO main.{t} \
                         (call, pubkey, status, first_seen_ms, last_seen_ms) SELECT call, pubkey, \
                         CASE WHEN status = 'unconfirmed' THEN 'disputed' ELSE status END, \
                         first_seen_ms, last_seen_ms FROM snap.{t} \
                         WHERE call IN (SELECT call FROM main.{t})"
                    );
                    tx.execute(&with_local, [])
                        .map_err(|e| format!("Sicherung passt nicht zur Tabelle {t}: {e}"))?;
                    format!(
                        "INSERT OR IGNORE INTO main.{t} ({list}) SELECT {list} FROM snap.{t} \
                         WHERE call NOT IN (SELECT call FROM main.{t})"
                    )
                }
                _ => {
                    tx.execute(&format!("DELETE FROM main.{t}"), [])
                        .map_err(map_err)?;
                    format!("INSERT INTO main.{t} ({list}) SELECT {list} FROM snap.{t}")
                }
            };
            tx.execute(&sql, [])
                .map_err(|e| format!("Sicherung passt nicht zur Tabelle {t}: {e}"))?;
        }
        tx.commit().map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{NewLogEntry, Station, StationKind};

    fn station(call: &str) -> Station {
        Station {
            call: call.into(),
            kind: StationKind::User,
            ..Default::default()
        }
    }

    fn log_entry(remote: &str) -> NewLogEntry {
        NewLogEntry {
            started_ms: 1000,
            local: "OE2WAO".into(),
            remote: remote.into(),
            via: vec![],
            incoming: false,
            port_id: 1,
            port_name: "HAMNET".into(),
        }
    }

    fn count(s: &Store, t: &str) -> i64 {
        s.conn
            .query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
            .unwrap()
    }

    fn filled(p: &Path) -> Store {
        let s = Store::open(p).unwrap();
        s.save_station(&station("OE2XZR"), None).unwrap();
        s.save_station(&station("OE5DXL"), None).unwrap();
        let id = s.log_open(&log_entry("OE2XZR")).unwrap();
        s.log_visit(id, "OE2XZR-8", 1100).unwrap();
        s
    }

    #[test]
    fn snapshot_keeps_only_selected_tables() {
        let dir = tempfile::tempdir().unwrap();
        let s = filled(&dir.path().join("h.db"));
        let dest = dir.path().join("copy.db");
        s.snapshot_to(&dest, &[Part::Stations]).unwrap();
        let c = Store::open(&dest).unwrap();
        assert_eq!(count(&c, "stations"), 2);
        assert_eq!(count(&c, "log"), 0);
        assert_eq!(count(&c, "log_visits"), 0);
        assert_eq!(c.schema_version().unwrap(), SCHEMA_VERSION);
        // Original unverändert; existierendes Ziel wird abgelehnt.
        assert_eq!(count(&s, "log"), 1);
        assert!(s.snapshot_to(&dest, &[Part::Log]).is_err());
    }

    #[test]
    fn snapshot_leaves_no_residue_of_dropped_parts() {
        let dir = tempfile::tempdir().unwrap();
        let s = filled(&dir.path().join("h.db"));
        s.log_open(&log_entry("ZZ9GEHEIM")).unwrap();
        let dest = dir.path().join("copy.db");
        s.snapshot_to(&dest, &[Part::Stations]).unwrap();
        let bytes = std::fs::read(&dest).unwrap();
        let needle = b"ZZ9GEHEIM";
        assert!(!bytes.windows(needle.len()).any(|w| w == needle));
    }

    #[test]
    fn snapshot_with_trigger_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("snap.db");
        {
            let s = filled(&dir.path().join("a.db"));
            s.snapshot_to(&snap, &[Part::Stations, Part::Log]).unwrap();
            Connection::open(&snap)
                .unwrap()
                .execute_batch(
                    "CREATE TRIGGER t AFTER INSERT ON stations BEGIN DELETE FROM log; END;",
                )
                .unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        let err = dst
            .restore_tables_from(&snap, &[Part::Stations])
            .unwrap_err();
        assert!(err.contains("unerwartete Datenbankobjekte"), "{err}");
        assert_eq!(count(&dst, "stations"), 1);
    }

    #[test]
    fn restore_temp_copy_is_next_to_db_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("snap.db");
        std::fs::write(&snap, b"kein sqlite").unwrap();
        let dbdir = dir.path().join("data");
        std::fs::create_dir(&dbdir).unwrap();
        let dst = Store::open(&dbdir.join("b.db")).unwrap();
        assert_eq!(dst.main_dir(), dbdir);
        assert!(dst.restore_tables_from(&snap, &[Part::Stations]).is_err());
        let leftovers = |d: &Path| {
            std::fs::read_dir(d)
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("hamterm-restore-")
                })
                .count()
        };
        assert_eq!(leftovers(&dbdir), 0);
        assert_eq!(leftovers(&std::env::temp_dir()), 0);
    }

    #[test]
    fn restore_replaces_selected_tables_only() {
        let dir = tempfile::tempdir().unwrap();
        let src = filled(&dir.path().join("a.db"));
        let snap = dir.path().join("snap.db");
        src.snapshot_to(&snap, &[Part::Stations, Part::Log])
            .unwrap();
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        dst.log_open(&log_entry("DL1ABC")).unwrap();
        dst.log_open(&log_entry("DL2ABC")).unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations, Part::Settings])
            .unwrap();
        assert_eq!(count(&dst, "stations"), 2);
        assert!(dst.station("DL1ABC").unwrap().is_none());
        assert!(dst.station("OE2XZR").unwrap().is_some());
        assert_eq!(count(&dst, "log"), 2, "Protokoll nicht gewählt");
        dst.restore_tables_from(&snap, &[Part::Log]).unwrap();
        assert_eq!(count(&dst, "log"), 1);
        assert_eq!(count(&dst, "log_visits"), 1);
        // Weiterschreiben nach dem Ersetzen und Abhängen funktioniert.
        dst.log_open(&log_entry("X1")).unwrap();
    }

    #[test]
    fn restore_is_atomic_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("snap.db");
        {
            let s = filled(&dir.path().join("a.db"));
            s.snapshot_to(&snap, &[Part::Stations, Part::Log]).unwrap();
            let c = Connection::open(&snap).unwrap();
            // Tabelle log ohne Spalten (Stationen kommen zuerst und gelängen).
            c.execute_batch(
                "DROP TABLE log; CREATE TABLE log (id INTEGER PRIMARY KEY AUTOINCREMENT);",
            )
            .unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        dst.log_open(&log_entry("DL1ABC")).unwrap();
        let before = std::fs::read(&snap).unwrap();
        let err = dst
            .restore_tables_from(&snap, &[Part::Stations, Part::Log])
            .unwrap_err();
        assert!(err.contains("log"), "{err}");
        assert_eq!(count(&dst, "stations"), 1);
        assert!(dst.station("DL1ABC").unwrap().is_some());
        assert_eq!(count(&dst, "log"), 1);
        assert_eq!(std::fs::read(&snap).unwrap(), before);
        // Abgehängt: ein zweiter Versuch scheitert nicht an der Anbindung.
        dst.restore_tables_from(&snap, &[Part::Stations]).unwrap();
        assert_eq!(count(&dst, "stations"), 2);
    }

    #[test]
    fn restore_from_v1_snapshot_migrates() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("v1.db");
        {
            let c = Connection::open(&snap).unwrap();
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
        let before = std::fs::read(&snap).unwrap();
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations, Part::Log])
            .unwrap();
        let s = dst.station("OE2XZR").unwrap().unwrap();
        assert!(s.login_auto, "Standardwert der neuen Spalte");
        assert!(dst.station("DL1ABC").unwrap().is_none());
        assert_eq!(count(&dst, "log"), 0);
        assert_eq!(std::fs::read(&snap).unwrap(), before, "Datei unverändert");
    }

    #[test]
    fn restore_snapshot_without_station_logins_table() {
        // Sicherung von vor mehreren Rufzeichen: keine Tabelle
        // `station_logins`, Anmeldedaten in den alten Spalten.
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("old.db");
        {
            let s = Store::open(&snap).unwrap();
            s.save_station(&station("OE2XZR-8"), None).unwrap();
            s.conn
                .execute_batch(
                    "UPDATE stations SET login_user = 'wao', login_method = 'numbers',
                         login_auto = 0 WHERE call = 'OE2XZR-8';
                     DROP TABLE station_logins;",
                )
                .unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        dst.save_station_login(&crate::store::StationLogin {
            call: "DL1ABC".into(),
            own_call: "OE2XKL".into(),
            login_user: "x".into(),
            login_method: crate::login::LoginMethod::Password,
            login_auto: true,
        })
        .unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations]).unwrap();
        // Die Tabelle der Sicherung ist leer: die lokalen Zeilen sind ersetzt.
        assert_eq!(count(&dst, "station_logins"), 0);
        assert!(dst.station("DL1ABC").unwrap().is_none());
        // Die Übernahme ordnet die alten Daten dem Rufzeichen zu.
        assert_eq!(dst.migrate_logins_to("OE2WAO").unwrap(), 1);
        let l = dst.station_login("OE2XZR-8", "OE2WAO").unwrap().unwrap();
        assert_eq!(
            (l.login_user.as_str(), l.login_method, l.login_auto),
            ("wao", crate::login::LoginMethod::Numbers, false)
        );
    }

    #[test]
    fn restore_from_newer_schema_fails() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("new.db");
        {
            let c = Connection::open(&snap).unwrap();
            c.pragma_update(None, "user_version", 99).unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.save_station(&station("DL1ABC"), None).unwrap();
        let err = dst
            .restore_tables_from(&snap, &[Part::Stations])
            .unwrap_err();
        assert!(err.contains("neueren hamterm-Version"), "{err}");
        assert_eq!(count(&dst, "stations"), 1);
    }

    fn new_mail(rid: &str) -> crate::store::NewMail {
        crate::store::NewMail {
            folder: crate::store::MailFolder::Inbox,
            board: String::new(),
            remote_id: rid.into(),
            article_no: None,
            radio_no: None,
            from_addr: "A".into(),
            to_addr: "B".into(),
            subject: "geheim".into(),
            date_ms: None,
            size: 1,
            lines: 1,
            body: Some("x".into()),
            raw_headers: String::new(),
            unread: true,
            raw: None,
        }
    }

    #[test]
    fn mail_tables_are_not_in_snapshot_and_restore_leaves_them() {
        let dir = tempfile::tempdir().unwrap();
        let src = filled(&dir.path().join("a.db"));
        src.mail_of("OE2WAO").insert(&new_mail("s1")).unwrap();
        src.mail_of("OE2WAO")
            .subscribe("oe.test", true, 30, 1)
            .unwrap();
        let snap = dir.path().join("snap.db");
        // Auch mit allen Teilen enthält die Sicherung keine Mail.
        src.snapshot_to(
            &snap,
            &[Part::Stations, Part::Log, Part::Settings, Part::Secrets],
        )
        .unwrap();
        let c = Store::open(&snap).unwrap();
        assert_eq!(count(&c, "mail_messages"), 0);
        assert_eq!(count(&c, "mail_groups"), 0);
        drop(c);
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.mail_of("OE2WAO").insert(&new_mail("d1")).unwrap();
        dst.mail_of("OE2WAO").insert(&new_mail("d2")).unwrap();
        dst.mail_of("OE2WAO")
            .subscribe("de.misc", true, 30, 1)
            .unwrap();
        for parts in [
            vec![Part::Stations],
            vec![Part::Log],
            vec![Part::Stations, Part::Log, Part::Settings, Part::Secrets],
        ] {
            dst.restore_tables_from(&snap, &parts).unwrap();
            assert_eq!(count(&dst, "mail_messages"), 2, "{parts:?}");
            assert_eq!(count(&dst, "mail_groups"), 1, "{parts:?}");
        }
        assert_eq!(count(&dst, "stations"), 2);
    }

    #[test]
    fn restore_from_v2_snapshot_keeps_mail() {
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("v2.db");
        {
            let c = Connection::open(&snap).unwrap();
            for sql in [crate::store::stations::SCHEMA, crate::store::log::SCHEMA] {
                c.execute_batch(sql).unwrap();
            }
            c.execute(
                "INSERT INTO stations (call, kind) VALUES ('OE2XZR', 'user')",
                [],
            )
            .unwrap();
            c.pragma_update(None, "user_version", 2).unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.mail_of("OE2WAO").insert(&new_mail("d1")).unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations, Part::Log])
            .unwrap();
        assert!(dst.station("OE2XZR").unwrap().is_some());
        assert_eq!(count(&dst, "mail_messages"), 1);
    }

    fn pk(n: u8) -> [u8; 32] {
        [n; 32]
    }

    #[test]
    fn restore_pre_5c_snapshot_leaves_trust_store_unchanged() {
        use crate::store::TrustStatus;
        let dir = tempfile::tempdir().unwrap();
        let snap = dir.path().join("v2.db");
        {
            let c = Connection::open(&snap).unwrap();
            for sql in [crate::store::stations::SCHEMA, crate::store::log::SCHEMA] {
                c.execute_batch(sql).unwrap();
            }
            c.pragma_update(None, "user_version", 2).unwrap();
        }
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.key_seen("OE2ABC", &pk(1), 1, None).unwrap();
        dst.key_seen("OE2ABC", &pk(2), 2, None).unwrap(); // strittig
        dst.h_seen_mark("OE2XZR").unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations]).unwrap();
        let l = dst.key_lookup("OE2ABC").unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].status, TrustStatus::Disputed);
        assert!(dst.h_seen("OE2XZR").unwrap());
    }

    #[test]
    fn restore_older_snapshot_merges_per_key_and_never_weakens_local_state() {
        use crate::store::TrustStatus;
        let dir = tempfile::tempdir().unwrap();
        let src = Store::open(&dir.path().join("a.db")).unwrap();
        // Älterer Stand: OE2ABC mit zwei bestätigten Schlüsseln, OE2UNC
        // unbestätigt, OE2NEW nur hier.
        src.key_seen("OE2ABC", &pk(1), 1, None).unwrap();
        src.key_set_status("OE2ABC", &pk(1), TrustStatus::Confirmed)
            .unwrap();
        src.key_seen("OE2ABC", &pk(4), 2, None).unwrap();
        src.key_set_status("OE2ABC", &pk(4), TrustStatus::Confirmed)
            .unwrap();
        src.key_seen("OE2UNC", &pk(9), 1, None).unwrap();
        src.key_seen("OE2NEW", &pk(7), 1, None).unwrap();
        src.key_seen("OE2NEW", &pk(8), 2, None).unwrap();
        src.h_seen_mark("OE2OLD").unwrap();
        let snap = dir.path().join("s.db");
        src.snapshot_to(&snap, &[Part::Stations]).unwrap();
        // Lokal inzwischen: pk(1) ersetzt, pk(2) aktuell, pk(3) strittig.
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.key_seen("OE2ABC", &pk(1), 1, None).unwrap();
        dst.key_seen("OE2ABC", &pk(2), 2, None).unwrap();
        dst.key_replace("OE2ABC", &pk(2)).unwrap();
        dst.key_seen("OE2ABC", &pk(3), 3, None).unwrap();
        dst.key_seen("OE2UNC", &pk(10), 1, None).unwrap();
        dst.h_seen_mark("OE2LOC").unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations]).unwrap();
        let l = dst.key_lookup("OE2ABC").unwrap();
        let st = |n: u8| l.iter().find(|k| k.pubkey == pk(n)).map(|k| k.status);
        assert_eq!(l.len(), 4);
        // Derselbe Schlüssel: der lokale Stand gewinnt (hier „ersetzt“ statt „bestätigt“).
        assert_eq!(st(1), Some(TrustStatus::Replaced));
        assert_eq!(st(2), Some(TrustStatus::Unconfirmed));
        assert_eq!(st(3), Some(TrustStatus::Disputed));
        // Bestätigter Schlüssel der Sicherung zu bekanntem Rufzeichen: bestätigt dazu.
        assert_eq!(st(4), Some(TrustStatus::Confirmed));
        // Unbestätigter Schlüssel der Sicherung zu bekanntem Rufzeichen: strittig.
        let u = dst.key_lookup("OE2UNC").unwrap();
        assert_eq!(u.len(), 2);
        assert_eq!(
            u.iter().find(|k| k.pubkey == pk(9)).unwrap().status,
            TrustStatus::Disputed
        );
        assert_eq!(
            u.iter().find(|k| k.pubkey == pk(10)).unwrap().status,
            TrustStatus::Unconfirmed
        );
        // Rufzeichen ohne lokale Zeile: unverändert.
        let n = dst.key_lookup("OE2NEW").unwrap();
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].status, TrustStatus::Unconfirmed);
        // h_seen: Vereinigung.
        assert!(dst.h_seen("OE2OLD").unwrap() && dst.h_seen("OE2LOC").unwrap());
    }

    #[test]
    fn restore_into_empty_trust_store_gets_all_rows() {
        let dir = tempfile::tempdir().unwrap();
        let src = Store::open(&dir.path().join("a.db")).unwrap();
        src.key_seen("OE2ABC", &pk(1), 1, None).unwrap();
        src.key_seen("OE2ABC", &pk(2), 2, None).unwrap();
        src.h_seen_mark("OE2ABC").unwrap();
        let snap = dir.path().join("s.db");
        src.snapshot_to(&snap, &[Part::Stations]).unwrap();
        let dst = Store::open(&dir.path().join("b.db")).unwrap();
        dst.restore_tables_from(&snap, &[Part::Stations]).unwrap();
        assert_eq!(dst.key_lookup("OE2ABC").unwrap().len(), 2);
        assert!(dst.h_seen("OE2ABC").unwrap());
    }
}
