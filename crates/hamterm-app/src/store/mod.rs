//! SQLite-Datenbank (lokal, eine Datei). Schema-Version über
//! `PRAGMA user_version`; Migrationen laufen in einer Transaktion.

pub mod aprs;
pub mod drafts;
pub mod groupkeys;
pub mod keys;
pub mod log;
pub mod logins;
pub mod mail;
pub mod mail_scope;
pub mod snapshot;
pub mod stations;
pub mod winlink_scope;

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, Transaction, TransactionBehavior};

pub use aprs::{AprsFrameRow, AprsMsgRow};
pub use groupkeys::GroupKeyInfo;
pub use keys::{PeerKey, Trust, TrustStatus};
pub use log::{ContactStats, EndReason, LogEntry, LogFilter, NewLogEntry};
pub use logins::StationLogin;
pub use mail::{MailAccount, MailCounts, MailFolder, MailGap, MailGroup, MailMessage, NewMail};
pub use mail_scope::MailScope;
pub use stations::{MergeOutcome, Station, StationKind};
pub use winlink_scope::WinlinkScope;

/// Aktuelle Schema-Version (4: Spalte `account` in `mail_messages`;
/// 5: APRS-Tabellen `aprs_frames`, `aprs_messages`; 6: `aprs_peers`).
pub(crate) const SCHEMA_VERSION: i64 = 6;

/// Anweisungen für Schema-Version 1 (alle `IF NOT EXISTS`, damit sie auch
/// eine unvollständige Version-1-Datenbank ergänzen können).
const SCHEMA_V1: &[&str] = &[stations::SCHEMA, log::SCHEMA];

/// Tabellen, die eine Datenbank der Version 1 haben muss. Entwicklungsstände
/// mit Version 1 ohne Protokolltabellen werden beim Öffnen ergänzt.
const TABLES_V1: &[&str] = &["stations", "log", "log_visits"];

pub struct Store {
    pub(crate) conn: Connection,
}

pub(crate) fn map_err(e: rusqlite::Error) -> String {
    format!("Datenbankfehler: {e}")
}

impl Store {
    /// Schreibtransaktion, die die Schreibsperre sofort holt (IMMEDIATE):
    /// Mit zwei Verbindungen auf dieselbe Datei wartet sie über
    /// `busy_timeout`, statt beim Hochstufen Lesen→Schreiben sofort mit
    /// SQLITE_BUSY zu scheitern.
    pub(crate) fn write_tx(&self) -> Result<Transaction<'_>, String> {
        Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(map_err)
    }

    /// Öffnet (und legt ggf. an) die Datenbank: WAL, `busy_timeout` 2 s, Migration.
    pub fn open(path: &Path) -> Result<Store, String> {
        let conn = Connection::open(path).map_err(map_err)?;
        conn.busy_timeout(Duration::from_secs(2)).map_err(map_err)?;
        Self::init(conn, true)
    }

    /// Hat SQLite die Datei nur lesend geöffnet? Das geschieht still, wenn die
    /// Rechte (Dateiattribut, Linux-Besitzrechte) kein Schreiben erlauben.
    pub fn read_only(&self) -> bool {
        self.conn.is_readonly(rusqlite::MAIN_DB).unwrap_or(true)
    }

    pub fn open_memory() -> Result<Store, String> {
        Self::init(Connection::open_in_memory().map_err(map_err)?, false)
    }

    fn init(conn: Connection, wal: bool) -> Result<Store, String> {
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(map_err)?;
        if version > SCHEMA_VERSION {
            return Err("Datenbank stammt von einer neueren hamterm-Version".into());
        }
        if wal {
            conn.query_row("PRAGMA journal_mode = WAL", [], |_| Ok(()))
                .map_err(map_err)?;
        }
        let store = Store { conn };
        store.migrate(version)?;
        // Phase 7a: Rubrik-Kennungen = nackte BID (wie über Funk)
        store.mail_normalize_board_rids()?;
        Ok(store)
    }

    /// Fehlt eine der Tabellen der Version 1?
    fn missing_v1_table(conn: &Connection) -> Result<bool, String> {
        for t in TABLES_V1 {
            let n: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [t],
                    |r| r.get(0),
                )
                .map_err(map_err)?;
            if n == 0 {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Fehlt etwas, das spätere Entwicklungsstände von Version 3 ergänzt
    /// haben (Tabelle `mail_meta`, Spalten aus `mail::LATE_COLUMNS`), oder
    /// die Spalte `account` von Version 4?
    fn missing_v3_parts(conn: &Connection) -> Result<bool, String> {
        let meta: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'mail_meta'",
                [],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        if meta == 0 {
            return Ok(true);
        }
        // Vertrauensspeicher (Phase 5c), ohne Schema-Anhebung ergänzt.
        for t in keys::TABLES
            .iter()
            .chain(groupkeys::TABLES)
            .chain(logins::TABLES)
            .chain(mail::TABLES)
            .chain(aprs::TABLES)
        {
            let n: i64 = conn
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [t],
                    |r| r.get(0),
                )
                .map_err(map_err)?;
            if n == 0 {
                return Ok(true);
            }
        }
        for (name, _) in mail::LATE_COLUMNS {
            if !Self::has_column(conn, "mail_messages", name)? {
                return Ok(true);
            }
        }
        // Pfad der Kontakte (0.8.3).
        for (name, _) in stations::LATE_COLUMNS {
            if !Self::has_column(conn, "stations", name)? {
                return Ok(true);
            }
        }
        // Notfallmeldungen im Logbuch (0.10.0).
        for (name, _) in log::LATE_COLUMNS {
            if !Self::has_column(conn, "log", name)? {
                return Ok(true);
            }
        }
        // Mail je Rufzeichen (0.8.1): Spalte `own_call` im Spiegel.
        for (table, _) in mail::CALL_TABLES {
            if !Self::has_column(conn, table, "own_call")? {
                return Ok(true);
            }
        }
        // Version 4 (Winlink): Spalte `account` der Mails.
        Ok(!Self::has_column(conn, "mail_messages", "account")?)
    }

    fn has_column(conn: &Connection, table: &str, name: &str) -> Result<bool, String> {
        let n: i64 = conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
                [table, name],
                |r| r.get(0),
            )
            .map_err(map_err)?;
        Ok(n > 0)
    }

    /// Ist die Datenbank vollständig auf dem aktuellen Stand?
    fn complete(conn: &Connection, version: i64) -> Result<bool, String> {
        Ok(version >= SCHEMA_VERSION
            && !Self::missing_v1_table(conn)?
            && !Self::missing_v3_parts(conn)?)
    }

    fn migrate(&self, from: i64) -> Result<(), String> {
        if Self::complete(&self.conn, from)? {
            return Ok(());
        }
        let tx = self.write_tx()?;
        // Eine zweite Verbindung kann inzwischen migriert haben.
        let from: i64 = tx
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(map_err)?;
        if Self::complete(&tx, from)? {
            return Ok(());
        }
        let missing = Self::missing_v1_table(&tx)?;
        if from < 1 || missing {
            for sql in SCHEMA_V1 {
                tx.execute_batch(sql).map_err(map_err)?;
            }
        }
        // Version 2: Anmeldefelder. Eine neu angelegte Tabelle hat sie schon;
        // nur fehlende Spalten werden ergänzt.
        for (name, def) in stations::LOGIN_COLUMNS {
            let present: i64 = tx
                .query_row(
                    "SELECT count(*) FROM pragma_table_info('stations') WHERE name = ?1",
                    [name],
                    |r| r.get(0),
                )
                .map_err(map_err)?;
            if present == 0 {
                tx.execute_batch(&format!("ALTER TABLE stations ADD COLUMN {name} {def};"))
                    .map_err(map_err)?;
            }
        }
        // Mail je Rufzeichen (0.8.1): alte Spiegel-Tabellen mit `own_call`
        // neu bauen, bevor der Index darauf entsteht.
        mail::add_own_call(&tx)?;
        // Version 4: Konto-Spalte `account` (Neubau wegen des Schlüssels).
        mail::add_account(&tx)?;
        // Version 3: Mail-Tabellen (alle `IF NOT EXISTS`, also wiederholbar).
        for sql in mail::SCHEMA {
            tx.execute_batch(sql).map_err(map_err)?;
        }
        // Vertrauensspeicher (Phase 5c): ebenfalls `IF NOT EXISTS`.
        tx.execute_batch(keys::SCHEMA).map_err(map_err)?;
        // Gruppenschlüssel (Phase 5c): ebenfalls `IF NOT EXISTS`.
        tx.execute_batch(groupkeys::SCHEMA).map_err(map_err)?;
        // Anmeldedaten je eigenem Rufzeichen: ebenfalls `IF NOT EXISTS`.
        tx.execute_batch(logins::SCHEMA).map_err(map_err)?;
        // APRS (Version 5): Frames und Nachrichten; Version 6: Weg je
        // Gespräch. Ebenfalls `IF NOT EXISTS`.
        tx.execute_batch(aprs::SCHEMA).map_err(map_err)?;
        // Spätere Ergänzungen von Version 3 (Datenbanken früher Entwicklungsstände).
        for (name, def) in mail::LATE_COLUMNS {
            if !Self::has_column(&tx, "mail_messages", name)? {
                tx.execute_batch(&format!(
                    "ALTER TABLE mail_messages ADD COLUMN {name} {def};"
                ))
                .map_err(map_err)?;
            }
        }
        for (name, def) in stations::LATE_COLUMNS {
            if !Self::has_column(&tx, "stations", name)? {
                tx.execute_batch(&format!("ALTER TABLE stations ADD COLUMN {name} {def};"))
                    .map_err(map_err)?;
            }
        }
        for (name, def) in log::LATE_COLUMNS {
            if !Self::has_column(&tx, "log", name)? {
                tx.execute_batch(&format!("ALTER TABLE log ADD COLUMN {name} {def};"))
                    .map_err(map_err)?;
            }
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(map_err)?;
        tx.commit().map_err(map_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_database_file_is_refused_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let text = "Das ist keine Datenbank, sondern ein Text.\n".repeat(200);
        std::fs::write(&path, &text).unwrap();
        assert!(Store::open(&path).is_err());
        // Die fremde Datei bleibt unverändert.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    #[test]
    fn read_only_reports_how_sqlite_opened_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        assert!(!Store::open(&path).unwrap().read_only());
        assert!(!Store::open_memory().unwrap().read_only());
        // Nur lesend geöffnet (so öffnet SQLite still, wenn Rechte fehlen).
        let conn =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(Store { conn }.read_only());
    }

    #[test]
    fn migrates_v2_database_with_data_to_v3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            let c = Connection::open(&path).unwrap();
            for sql in SCHEMA_V1 {
                c.execute_batch(sql).unwrap();
            }
            c.execute(
                "INSERT INTO stations (call, kind) VALUES ('OE2XZR', 'mailbox')",
                [],
            )
            .unwrap();
            c.pragma_update(None, "user_version", 2).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(s.station("OE2XZR").unwrap().is_some(), "Stationen bleiben");
        assert!(s.mail_of("OE2WAO").inbox_empty().unwrap());
        assert!(s.mail_of("OE2WAO").groups().unwrap().is_empty());
        // Erneutes Öffnen ändert nichts (Migration wiederholbar).
        drop(s);
        let s = Store::open(&path).unwrap();
        assert!(s.station("OE2XZR").unwrap().is_some());
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn migrates_v4_to_v5() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            // Datenbank der Version 4: aktuelles Schema ohne APRS-Tabellen.
            let s = Store::open(&path).unwrap();
            s.conn
                .execute_batch("DROP TABLE aprs_frames; DROP TABLE aprs_messages;")
                .unwrap();
            s.conn
                .execute(
                    "INSERT INTO stations (call, kind) VALUES ('OE2XZR', 'mailbox')",
                    [],
                )
                .unwrap();
            s.conn.pragma_update(None, "user_version", 4).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(s.station("OE2XZR").unwrap().is_some(), "Daten bleiben");
        assert!(s.aprs_frames_since(0).unwrap().is_empty());
        assert!(s.aprs_msgs("OE2WAO").unwrap().is_empty());
        // Wiederholbar: zweites Öffnen ändert nichts.
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        assert!(s.station("OE2XZR").unwrap().is_some());
    }

    #[test]
    fn schema_v6_adds_peers_to_v5_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let id = {
            // Datenbank der Version 5: aktuelles Schema ohne `aprs_peers`.
            let s = Store::open(&path).unwrap();
            s.conn.execute_batch("DROP TABLE aprs_peers;").unwrap();
            let id = s
                .aprs_msg_insert(&aprs::AprsMsgRow {
                    id: 0,
                    own_call: "OE2WAO".into(),
                    peer: "DL1ABC".into(),
                    outgoing: true,
                    text: "vorher".into(),
                    number: Some("12".into()),
                    state: Some(hamterm_aprs::OutState::Acked),
                    tries: 1,
                    created_ms: 10,
                    last_tx_ms: Some(10),
                    done_ms: Some(20),
                    port: 3,
                    read: true,
                    bulletin: false,
                })
                .unwrap();
            s.conn.pragma_update(None, "user_version", 5).unwrap();
            id
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 6);
        assert!(s.aprs_routes("OE2WAO").unwrap().is_empty());
        let m = s.aprs_msgs("OE2WAO").unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].id, m[0].port, m[0].text.as_str()), (id, 3, "vorher"));
        s.aprs_set_route("OE2WAO", "DL1ABC", aprs::AprsRoute::Net)
            .unwrap();
    }

    #[test]
    fn early_v3_database_gets_late_parts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            let c = Connection::open(&path).unwrap();
            for sql in SCHEMA_V1 {
                c.execute_batch(sql).unwrap();
            }
            for (name, def) in stations::LOGIN_COLUMNS {
                if !Store::has_column(&c, "stations", name).unwrap() {
                    c.execute_batch(&format!("ALTER TABLE stations ADD COLUMN {name} {def};"))
                        .unwrap();
                }
            }
            // Früher Stand von Version 3: ohne `held` und ohne `mail_meta`.
            c.execute_batch(
                "CREATE TABLE mail_messages (id INTEGER PRIMARY KEY AUTOINCREMENT, \
                 folder TEXT NOT NULL, board TEXT NOT NULL DEFAULT '', remote_id TEXT NOT NULL, \
                 article_no INTEGER, from_addr TEXT NOT NULL DEFAULT '', \
                 to_addr TEXT NOT NULL DEFAULT '', subject TEXT NOT NULL DEFAULT '', \
                 date_ms INTEGER, size INTEGER NOT NULL DEFAULT 0, \
                 lines INTEGER NOT NULL DEFAULT 0, body TEXT, \
                 raw_headers TEXT NOT NULL DEFAULT '', unread INTEGER NOT NULL DEFAULT 0, \
                 deleted INTEGER NOT NULL DEFAULT 0, delete_pending INTEGER NOT NULL DEFAULT 0, \
                 gone INTEGER NOT NULL DEFAULT 0, error TEXT, created_ms INTEGER NOT NULL, \
                 UNIQUE (folder, board, remote_id)); \
                 INSERT INTO mail_messages (folder, remote_id, to_addr, created_ms) \
                 VALUES ('outbox', 'local-1', 'DL1ABC', 1);",
            )
            .unwrap();
            c.pragma_update(None, "user_version", 3).unwrap();
        }
        let s = Store::open(&path).unwrap();
        // Ohne `own_call` umgebaut: erst nach der Zuordnung sichtbar.
        assert!(s.mail_of("OE2WAO").outbox().unwrap().is_empty());
        assert_eq!(s.migrate_mail_to("OE2WAO").unwrap(), 1);
        let out = s.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(out.len(), 1);
        assert!(!out[0].held);
        s.mail_of("OE2WAO").set_last_sync(5).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.mail_of("OE2WAO").last_sync().unwrap(), Some(5));
    }

    /// Mail-Tabelle von Version 3 (mit `own_call`, ohne `account`).
    const MESSAGES_V3: &str = "CREATE TABLE mail_messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT, own_call TEXT NOT NULL DEFAULT '',
        folder TEXT NOT NULL, board TEXT NOT NULL DEFAULT '', remote_id TEXT NOT NULL,
        article_no INTEGER, from_addr TEXT NOT NULL DEFAULT '', to_addr TEXT NOT NULL DEFAULT '',
        subject TEXT NOT NULL DEFAULT '', date_ms INTEGER, size INTEGER NOT NULL DEFAULT 0,
        lines INTEGER NOT NULL DEFAULT 0, body TEXT, raw_headers TEXT NOT NULL DEFAULT '',
        unread INTEGER NOT NULL DEFAULT 0, deleted INTEGER NOT NULL DEFAULT 0,
        delete_pending INTEGER NOT NULL DEFAULT 0, gone INTEGER NOT NULL DEFAULT 0,
        error TEXT, created_ms INTEGER NOT NULL, held INTEGER NOT NULL DEFAULT 0,
        raw_body BLOB, encrypted INTEGER NOT NULL DEFAULT 0,
        fetch_pending INTEGER NOT NULL DEFAULT 0, radio_no INTEGER,
        UNIQUE (own_call, folder, board, remote_id));
    CREATE INDEX mail_messages_call ON mail_messages (own_call, folder, board, deleted);";

    #[test]
    fn account_column_migrates_v3_rows_to_box() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        drop(Store::open(&path).unwrap());
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch("DROP TABLE mail_messages;").unwrap();
            c.execute_batch(MESSAGES_V3).unwrap();
            c.execute_batch(
                "INSERT INTO mail_messages (id, own_call, folder, board, remote_id, subject, \
                 body, unread, created_ms) VALUES \
                 (3, 'OE2WAO', 'inbox', '', 'P1', 'Eins', 'Text 1', 1, 1), \
                 (7, 'OE2WAO', 'outbox', '', 'local-1', 'Raus', 'Text O', 0, 2), \
                 (9, 'OE2WAO', 'board', 'OEVSV', 'B1', 'Rubrik', 'Text B', 1, 3); \
                 UPDATE sqlite_sequence SET seq = 40 WHERE name = 'mail_messages';",
            )
            .unwrap();
            c.pragma_update(None, "user_version", 3).unwrap();
            assert!(!Store::has_column(&c, "mail_messages", "account").unwrap());
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        let accounts: Vec<String> = {
            let mut st = s
                .conn
                .prepare("SELECT account FROM mail_messages ORDER BY id")
                .unwrap();
            st.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(accounts, ["prbox", "prbox", "prbox"]);
        let m = s.mail_get(3).unwrap().unwrap();
        assert_eq!(m.account, mail::MailAccount::PrBox);
        assert_eq!(m.remote_id, "P1");
        assert_eq!(
            s.mail_of("OE2WAO")
                .list(MailFolder::Inbox, "", "", 50)
                .unwrap()
                .len(),
            1
        );
        // AUTOINCREMENT-Stand bleibt: neue Zeilen nach dem alten Höchststand.
        let id = s.mail_of("OE2WAO").queue("OE1ABC", "Neu", "x").unwrap();
        assert!(id > 40, "neue Zeile {id} nach dem alten Höchststand");
        // Wiederholbar: erneutes Öffnen ändert nichts.
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
        let n: i64 = s
            .conn
            .query_row("SELECT count(*) FROM mail_messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 4);
    }

    #[test]
    fn late_column_added_to_old_db() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            // Stand vor `raw_body`: vollständige Version 3 ohne die Spalte.
            let s = Store::open(&path).unwrap();
            s.mail_of("OE2WAO").queue("OE1ABC", "Alt", "Text").unwrap();
            drop(s);
            let c = Connection::open(&path).unwrap();
            c.execute_batch("ALTER TABLE mail_messages DROP COLUMN raw_body;")
                .unwrap();
            assert!(!Store::has_column(&c, "mail_messages", "raw_body").unwrap());
        }
        let s = Store::open(&path).unwrap();
        let out = s.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(out.len(), 1);
        assert!(!out[0].has_raw);
        assert_eq!(s.mail_raw(out[0].id).unwrap(), None);
        s.mail_set_raw(out[0].id, &[0x80, 0xfc]).unwrap();
        drop(s);
        let s = Store::open(&path).unwrap();
        assert_eq!(s.mail_raw(out[0].id).unwrap(), Some(vec![0x80, 0xfc]));
    }

    #[test]
    fn old_db_gets_draft_column() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            // Stand vor den Entwürfen: Version 4 ohne Spalte `draft`.
            let s = Store::open(&path).unwrap();
            s.mail_of("OE2WAO").queue("OE1ABC", "Alt", "Text").unwrap();
            drop(s);
            let c = Connection::open(&path).unwrap();
            c.execute_batch("ALTER TABLE mail_messages DROP COLUMN draft;")
                .unwrap();
            assert!(!Store::has_column(&c, "mail_messages", "draft").unwrap());
        }
        let s = Store::open(&path).unwrap();
        assert!(Store::has_column(&s.conn, "mail_messages", "draft").unwrap());
        assert_eq!(s.mail_of("OE2WAO").outbox().unwrap().len(), 1);
        let d = super::drafts::DraftData {
            subject: "Neu".into(),
            ..Default::default()
        };
        let id = s.mail_of("OE2WAO").save_draft(None, &d).unwrap();
        assert_eq!(s.mail_of("OE2WAO").draft(id).unwrap(), Some(d));
    }

    #[test]
    fn old_db_gets_fetch_pending_and_gaps() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            let s = Store::open(&path).unwrap();
            s.mail_of("OE2WAO").queue("OE1ABC", "Alt", "Text").unwrap();
            drop(s);
            let c = Connection::open(&path).unwrap();
            c.execute_batch(
                "ALTER TABLE mail_messages DROP COLUMN fetch_pending; DROP TABLE mail_gaps;",
            )
            .unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert_eq!(s.mail_of("OE2WAO").outbox().unwrap().len(), 1);
        assert!(!s.mail_of("OE2WAO").outbox().unwrap()[0].fetch_pending);
        s.mail_of("OE2WAO").gap_add("B", 1, 2).unwrap();
        assert_eq!(s.mail_of("OE2WAO").gaps("B").unwrap().len(), 1);
    }

    #[test]
    fn old_db_gets_radio_no() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        {
            let s = Store::open(&path).unwrap();
            s.mail_of("OE2WAO").queue("OE1ABC", "Alt", "Text").unwrap();
            drop(s);
            let c = Connection::open(&path).unwrap();
            c.execute_batch("ALTER TABLE mail_messages DROP COLUMN radio_no;")
                .unwrap();
        }
        let s = Store::open(&path).unwrap();
        let out = s.mail_of("OE2WAO").outbox().unwrap();
        assert_eq!(out[0].radio_no, None);
        s.mail_set_radio_no(out[0].id, 4).unwrap();
        assert_eq!(s.mail_get(out[0].id).unwrap().unwrap().radio_no, Some(4));
    }

    #[test]
    fn board_rids_become_bare_bid_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("h.db");
        let raw = |sql: &str| {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(sql).unwrap();
        };
        drop(Store::open(&path).unwrap());
        // Stand vor Phase 7a (ohne Merker): NNTP-Kennung `BID@box` (auch mit
        // Klammern); über Funk schon dieselbe Mail mit nackter BID.
        raw("DELETE FROM mail_meta WHERE key = 'board_rids_bare';              INSERT INTO mail_messages (folder, board, remote_id, article_no, subject, body,              raw_headers, unread, deleted, created_ms) VALUES              ('board', 'g', '<A1@BOX.#OE2>', 4, 'Treffen am Samstag', 'Text A1', 'Kopf',               0, 0, 1),              ('board', 'g', 'A1', NULL, 'Treffen', NULL, '', 1, 1, 2),              ('board', 'g', 'B1@BOX', 7, 'Lesen', NULL, '', 1, 0, 3),              ('board', 'g', 'B1', 8, 'Lesen', 'Text B1', '', 0, 0, 4),              ('board', 'g', 'A2@BOX', 5, '', NULL, '', 1, 0, 5),              ('board', 'g', 'g#6', 6, '', NULL, '', 1, 0, 6),              ('inbox', '', 'P1@BOX', NULL, '', 'x', '', 1, 0, 7);");
        let s = Store::open(&path).unwrap();
        type Row = (
            String,
            Option<i64>,
            String,
            Option<String>,
            String,
            i64,
            i64,
        );
        let rows = |s: &Store, folder: &str| -> Vec<Row> {
            let mut st = s
                .conn
                .prepare(
                    "SELECT remote_id, article_no, subject, body, raw_headers, unread, deleted                      FROM mail_messages WHERE folder = ?1 ORDER BY remote_id",
                )
                .unwrap();
            st.query_map([folder], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
        };
        let b = rows(&s, "board");
        let rids: Vec<&str> = b.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(rids, ["A1", "A2", "B1", "g#6"]);
        // Kollision: Text, Kopf, Nummer, längerer Betreff; gelesen und gelöscht
        // bleiben (gelöscht ist stärker als ungelesen)
        assert_eq!(
            b[0],
            (
                "A1".to_string(),
                Some(4),
                "Treffen am Samstag".to_string(),
                Some("Text A1".to_string()),
                "Kopf".to_string(),
                0,
                1
            )
        );
        // Kollision andersherum: vorhandene Nummer und Text bleiben, gelesen
        assert_eq!(
            (b[2].1, b[2].3.as_deref(), b[2].5, b[2].6),
            (Some(8), Some("Text B1"), 0, 0)
        );
        assert_eq!(rows(&s, "inbox")[0].0, "P1@BOX");
        // Nur einmal: spätere `@`-Kennungen bleiben unberührt
        drop(s);
        raw("INSERT INTO mail_messages (folder, board, remote_id, created_ms)              VALUES ('board', 'g', 'Z@X', 9);");
        let s = Store::open(&path).unwrap();
        assert!(rows(&s, "board").iter().any(|r| r.0 == "Z@X"));
        assert_eq!(rows(&s, "board").len(), 5);
    }
}
