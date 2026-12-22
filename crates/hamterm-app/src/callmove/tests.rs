//! Tests für das Dateiformat der Rufzeichen-Datei.

use std::collections::BTreeMap;

use zeroize::Zeroizing;

use super::file::*;
use crate::backup::format::{self, Contents, FormatError, Manifest, FORMAT};
use crate::backup::{inspect, InspectError};
use crate::own_calls::{CallSettings, SsidProfile};
use crate::store::SCHEMA_VERSION;

const PW: &str = "Umzug-Passwort-1";

fn sample() -> CallFile {
    let mut logins = BTreeMap::new();
    logins.insert(
        "DB0XYZ".to_string(),
        LoginSecret {
            login: Some("geheim".into()),
            sysop: None,
        },
    );
    CallFile {
        call: "OE2WAO".into(),
        app_version: "0.8.2".into(),
        created: "2026-12-07T10:00:00+01:00".into(),
        schema_version: SCHEMA_VERSION,
        settings: CallSettings {
            call: "OE2WAO".into(),
            name: "Mike".into(),
            profiles: vec![SsidProfile {
                id: 1,
                label: "HAMNET".into(),
                ssids: vec![0, 1],
                ports: vec![1, 2],
            }],
            ..Default::default()
        },
        secrets: CallSecrets {
            station_key: Some("key".into()),
            station_key_old: None,
            mail_user: "mike".into(),
            mail_password: Some("pw".into()),
            winlink_password: Some("wl".into()),
            logins,
        },
        db: Zeroizing::new(vec![1, 2, 3, 0, 255]),
    }
}

/// Eigene Datei mit frei wählbarem Manifest und Inhalt.
fn crafted(manifest: Manifest, call_json: &str) -> Vec<u8> {
    let mut files = BTreeMap::new();
    files.insert(
        "call.json".to_string(),
        Zeroizing::new(call_json.as_bytes().to_vec()),
    );
    files.insert("secrets.json".to_string(), Zeroizing::new(b"{}".to_vec()));
    files.insert("data.sqlite".to_string(), Zeroizing::new(vec![0]));
    let zip = format::pack(&Contents { manifest, files }).unwrap();
    format::encrypt(&zip, PW).unwrap()
}

fn manifest(kind: Option<&str>, schema: i64) -> Manifest {
    Manifest {
        format: FORMAT,
        app_version: "9.9.9".into(),
        created: "2030-01-01T00:00:00+00:00".into(),
        schema_version: schema,
        parts: Vec::new(),
        kind: kind.map(str::to_string),
    }
}

#[test]
fn call_file_roundtrip() {
    let f = sample();
    let bytes = write_call_file(&f, PW).unwrap();
    let back = read_call_file(&bytes, PW).unwrap();
    assert_eq!(back.call, f.call);
    assert_eq!(back.app_version, f.app_version);
    assert_eq!(back.created, f.created);
    assert_eq!(back.schema_version, f.schema_version);
    // Ports werden beim Schreiben geleert, sonst unverändert.
    let mut expect = f.settings.clone();
    expect.profiles[0].ports.clear();
    assert_eq!(back.settings, expect);
    assert_eq!(back.secrets, f.secrets);
    assert_eq!(back.db.as_slice(), f.db.as_slice());
}

#[test]
fn call_file_wrong_password() {
    let bytes = write_call_file(&sample(), PW).unwrap();
    assert_eq!(
        read_call_file(&bytes, "falsches-Passwort").unwrap_err(),
        CallFileError::Format(FormatError::WrongPasswordOrDamaged)
    );
}

#[test]
fn call_file_short_password_refused() {
    assert!(write_call_file(&sample(), "kurz").is_err());
}

#[test]
fn backup_is_not_a_call_file() {
    let bytes = crafted(manifest(None, SCHEMA_VERSION), "{}");
    assert_eq!(
        read_call_file(&bytes, PW).unwrap_err(),
        CallFileError::IsBackup
    );
}

#[test]
fn plain_backup_is_reported_as_backup() {
    let zip = format::pack(&Contents {
        manifest: manifest(None, SCHEMA_VERSION),
        files: BTreeMap::new(),
    })
    .unwrap();
    assert_eq!(
        read_call_file(&zip, PW).unwrap_err(),
        CallFileError::IsBackup
    );
}

#[test]
fn plain_zip_and_garbage_are_not_call_files() {
    let zip = format::pack(&Contents {
        manifest: manifest(Some("call"), SCHEMA_VERSION),
        files: BTreeMap::new(),
    })
    .unwrap();
    assert_eq!(
        read_call_file(&zip, PW).unwrap_err(),
        CallFileError::NotACallFile
    );
    assert_eq!(
        read_call_file(b"hallo", PW).unwrap_err(),
        CallFileError::NotACallFile
    );
}

#[test]
fn call_file_is_not_a_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.hamterm-call");
    std::fs::write(&path, write_call_file(&sample(), PW).unwrap()).unwrap();
    match inspect(&path, Some(PW)) {
        Err(InspectError::Other(s)) => assert!(s.contains("Rufzeichen-Datei"), "{s}"),
        other => panic!("unerwartet: {other:?}"),
    }
}

#[test]
fn newer_schema_refused() {
    let bytes = crafted(manifest(Some("call"), SCHEMA_VERSION + 1), "{}");
    assert_eq!(
        read_call_file(&bytes, PW).unwrap_err(),
        CallFileError::NewerVersion
    );
}

#[test]
fn newer_format_refused() {
    let mut m = manifest(Some("call"), SCHEMA_VERSION);
    m.format = FORMAT + 1;
    let bytes = crafted(m, "{}");
    assert_eq!(
        read_call_file(&bytes, PW).unwrap_err(),
        CallFileError::NewerVersion
    );
}

#[test]
fn invalid_call_refused() {
    for call in ["XYZ!", "OE2WAO-1", ""] {
        let json = format!("{{\"call\":\"{call}\"}}");
        let bytes = crafted(manifest(Some("call"), SCHEMA_VERSION), &json);
        assert!(
            matches!(read_call_file(&bytes, PW), Err(CallFileError::Invalid(_))),
            "{call}"
        );
    }
    let mut f = sample();
    f.call = "XYZ!".into();
    f.settings.call = "XYZ!".into();
    assert!(write_call_file(&f, PW).is_err());
}

#[test]
fn settings_ports_are_cleared() {
    let mut f = sample();
    f.settings.profiles.push(SsidProfile {
        id: 2,
        ssids: vec![5],
        ports: vec![7],
        ..Default::default()
    });
    let back = read_call_file(&write_call_file(&f, PW).unwrap(), PW).unwrap();
    assert_eq!(back.settings.profiles.len(), 2);
    assert!(back.settings.profiles.iter().all(|p| p.ports.is_empty()));
}

#[test]
fn display_texts() {
    assert_eq!(
        CallFileError::NotACallFile.to_string(),
        "Keine hamterm-Rufzeichen-Datei"
    );
    assert_eq!(
        CallFileError::IsBackup.to_string(),
        "Das ist eine Sicherung, keine Rufzeichen-Datei"
    );
    assert_eq!(
        CallFileError::Invalid("x".into()).to_string(),
        "Rufzeichen-Datei ungültig: x"
    );
}

#[test]
fn lowercase_call_refused_on_write() {
    let mut f = sample();
    f.call = "oe2wao".into();
    f.settings.call = "oe2wao".into();
    assert!(write_call_file(&f, PW).is_err());
}

mod export_tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use chrono::{DateTime, FixedOffset, TimeZone};
    use rusqlite::Connection;
    use zeroize::Zeroizing;

    use super::PW;
    use crate::backup::Target;
    use crate::callmove::rows::copy_call_rows;
    use crate::callmove::{export_call, read_call_file, Counts};
    use crate::own_calls::CallSettings;
    use crate::settings::Settings;
    use crate::store::{Station, StationKind, Store};
    use crate::vault::{KeyProtector, SecretKind, UnprotectError, Vault};

    struct XorProtector;
    impl KeyProtector for XorProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            let mut v = b"XOR:".to_vec();
            v.extend(key.iter().map(|b| b ^ 0x5A));
            Ok(v)
        }
        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            let rest = blob.strip_prefix(b"XOR:").ok_or(UnprotectError::Invalid)?;
            Ok(Zeroizing::new(rest.iter().map(|b| b ^ 0x5A).collect()))
        }
    }

    struct LockedProtector;
    impl KeyProtector for LockedProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            XorProtector.protect(key)
        }
        fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            Err(UnprotectError::Transient("gesperrt".into()))
        }
    }

    struct Mock {
        dir: tempfile::TempDir,
        settings_dir: PathBuf,
        store: Store,
        vault: Option<Vault>,
    }

    impl Target for Mock {
        fn settings_dir(&self) -> &Path {
            &self.settings_dir
        }
        fn store(&self) -> Result<&Store, String> {
            Ok(&self.store)
        }
        fn vault(&mut self) -> Option<&mut Vault> {
            self.vault.as_mut()
        }
        fn flush_journal(&self) -> Result<(), String> {
            Ok(())
        }
        fn reset_journal(&self) -> Result<(), String> {
            Ok(())
        }
        fn apply_settings(&mut self, s: Settings) -> Result<(), String> {
            s.save(&self.settings_dir).map_err(|e| e.to_string())
        }
        fn app_version(&self) -> &str {
            "0.8.2"
        }
        fn now(&self) -> DateTime<FixedOffset> {
            FixedOffset::east_opt(3600)
                .unwrap()
                .with_ymd_and_hms(2026, 12, 7, 10, 0, 0)
                .unwrap()
        }
    }

    impl Mock {
        fn work(&self) -> PathBuf {
            let w = self.dir.path().join("work");
            fs::create_dir_all(&w).unwrap();
            w
        }

        fn sql(&self, sql: &str) {
            self.store.conn.execute_batch(sql).unwrap();
        }
    }

    fn mail(own: &str, remote_id: &str) -> String {
        format!(
            "INSERT INTO mail_messages (own_call, folder, board, remote_id, subject, created_ms) \
             VALUES ('{own}', 'inbox', '', '{remote_id}', 'Betreff {remote_id}', 1)"
        )
    }

    fn log(local: &str, remote: &str) -> String {
        format!(
            "INSERT INTO log (started_ms, last_ms, local, remote, incoming, port_id) \
             VALUES (1000, 1100, '{local}', '{remote}', 0, 1)"
        )
    }

    /// Zwei Rufzeichen mit Mails, Rubriken, Lücken, Protokoll, Anmeldungen,
    /// Kontakten und Schlüsseln.
    fn mock() -> Mock {
        let dir = tempfile::tempdir().unwrap();
        let settings_dir = dir.path().join("config");
        fs::create_dir_all(&settings_dir).unwrap();
        let store = Store::open(&dir.path().join("hamterm.db")).unwrap();
        let vault = Vault::new(dir.path().join("vault"), Box::new(XorProtector));
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        s.calls.push(CallSettings {
            call: "OE2XNF".into(),
            name: "Funk".into(),
            profiles: vec![crate::own_calls::SsidProfile {
                id: 7,
                label: "HAMNET".into(),
                ssids: vec![0, 7],
                ports: vec![3],
            }],
            ..Default::default()
        });
        s.calls[1].mail.user = "OE2XNF".into();
        s.save(&settings_dir).unwrap();
        let m = Mock {
            dir,
            settings_dir,
            store,
            vault: None,
        };
        for c in ["OE2XZR", "DB0AAA", "DB0BBB"] {
            m.store
                .save_station(
                    &Station {
                        call: c.into(),
                        kind: StationKind::User,
                        ..Default::default()
                    },
                    None,
                )
                .unwrap();
        }
        let sql = [
            mail("OE2WAO", "w1"),
            mail("OE2XNF", "x1"),
            mail("OE2XNF", "x2"),
            "INSERT INTO mail_groups (own_call, name, subscribed) VALUES ('OE2WAO', 'w.board', 1), \
             ('OE2XNF', 'x.board', 1)"
                .into(),
            "INSERT INTO mail_gaps (own_call, board, lo, hi) VALUES ('OE2WAO', 'w.board', 1, 2), \
             ('OE2XNF', 'x.board', 5, 9)"
                .into(),
            "INSERT OR REPLACE INTO mail_meta (key, value) VALUES ('last_sync_ms:OE2XNF', '5'), \
             ('last_sync_ms:OE2WAO', '6'), ('mail_migration_owner', 'OE2WAO'), \
             ('board_rids_bare', '1')"
                .into(),
            log("OE2WAO", "OE2XZR"),
            log("OE2XNF", "OE2XZR"),
            log("OE2XNF-7", "DB0AAA"),
            "INSERT INTO log_visits (log_id, call, at_ms) VALUES (1, 'DB0BBB', 5), (2, 'DB0BBB', 6), \
             (3, 'DB0AAA', 7)"
                .into(),
            "INSERT INTO station_logins (call, own_call) VALUES ('OE2XZR', 'OE2WAO'), \
             ('OE2XZR', 'OE2XNF'), ('DB0AAA', 'OE2WAO')"
                .into(),
        ]
        .join(";\n");
        m.sql(&sql);
        let mut m = m;
        let mut v = vault;
        v.set("OE2XNF", SecretKind::StationKey, Some("key-new"))
            .unwrap();
        v.set("OE2XNF", SecretKind::StationKeyOld, Some("key-old"))
            .unwrap();
        v.set("OE2XNF", SecretKind::Mail, Some("mail-pw")).unwrap();
        v.set("OE2WAO", SecretKind::StationKey, Some("other-key"))
            .unwrap();
        v.set_login("OE2XZR", "OE2XNF", SecretKind::Login, Some("l1"))
            .unwrap();
        v.set_login("OE2XZR", "OE2XNF", SecretKind::Sysop, Some("s1"))
            .unwrap();
        v.set_login("OE2XZR-8", "OE2XNF", SecretKind::Login, Some("l2"))
            .unwrap();
        v.set_login("OE2XZR", "OE2WAO", SecretKind::Login, Some("w-only"))
            .unwrap();
        m.vault = Some(v);
        m
    }

    fn open_db(db: &[u8], dir: &Path) -> Connection {
        let p = dir.join("check.sqlite");
        fs::write(&p, db).unwrap();
        Connection::open(p).unwrap()
    }

    fn q<T: rusqlite::types::FromSql>(c: &Connection, sql: &str) -> T {
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn export_collects_only_own_rows() {
        let mut m = mock();
        let work = m.work();
        let (bytes, counts) = export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        assert_eq!(
            counts,
            Counts {
                contacts: 1,
                logins: 1,
                log: 2,
                mails: 2,
                boards: 1,
                station_key: true
            }
        );
        let f = read_call_file(&bytes, PW).unwrap();
        assert_eq!(f.call, "OE2XNF");
        assert!(f.settings.profiles.iter().all(|p| p.ports.is_empty()));
        let c = open_db(&f.db, m.dir.path());
        assert_eq!(
            q::<i64>(
                &c,
                "SELECT count(*) FROM mail_messages WHERE own_call <> 'OE2XNF'"
            ),
            0
        );
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM mail_messages"), 2);
        assert_eq!(q::<String>(&c, "SELECT name FROM mail_groups"), "x.board");
        assert_eq!(q::<i64>(&c, "SELECT lo FROM mail_gaps"), 5);
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM mail_gaps"), 1);
        assert_eq!(
            q::<String>(&c, "SELECT group_concat(key) FROM mail_meta"),
            "last_sync_ms:OE2XNF"
        );
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM station_logins"), 1);
        assert_eq!(
            q::<String>(&c, "SELECT own_call FROM station_logins"),
            "OE2XNF"
        );
        assert_eq!(
            q::<String>(&c, "SELECT group_concat(call) FROM stations"),
            "OE2XZR"
        );
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM log"), 2);
        // Besuche gehören nur zu kopierten Protokollzeilen, IDs bleiben erhalten.
        assert_eq!(
            q::<String>(&c, "SELECT group_concat(log_id || call) FROM log_visits"),
            "2DB0BBB,3DB0AAA"
        );
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM peer_keys"), 0);
        // Mail-IDs bleiben erhalten.
        assert_eq!(
            q::<String>(&c, "SELECT group_concat(id) FROM mail_messages"),
            "2,3"
        );
    }

    #[test]
    fn callmove_keeps_aprs_messages() {
        let mut m = mock();
        m.sql(
            "INSERT INTO aprs_messages (own_call, peer, outgoing, text, created_ms) VALUES \
             ('OE2XNF', 'DL1ABC', 1, 'x', 1), ('OE2WAO', 'DL1ABC', 0, 'w', 2)",
        );
        let work = m.work();
        let (bytes, _) = export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        // Die Nachrichten ziehen nicht mit: die Datei enthält keine.
        let f = read_call_file(&bytes, PW).unwrap();
        let c = open_db(&f.db, m.dir.path());
        assert_eq!(q::<i64>(&c, "SELECT count(*) FROM aprs_messages"), 0);
        // Und der Bestand bleibt unverändert.
        let own = m.store.conn;
        let n: i64 = own
            .query_row("SELECT count(*) FROM aprs_messages", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
    }

    #[test]
    fn export_matches_base_call_exactly() {
        let mut m = mock();
        m.sql(&format!(
            "{};{};{}",
            log("OE2XNFA", "DB0AAA"),
            log("OE2XN-1", "DB0AAA"),
            log("OE2XN", "DB0BBB")
        ));
        let mut s = Settings::load(&m.settings_dir);
        s.calls.push(CallSettings {
            call: "OE2XN".into(),
            ..Default::default()
        });
        s.save(&m.settings_dir).unwrap();
        let work = m.work();
        let (_, counts) = export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        assert_eq!(counts.log, 2);
        let (bytes, counts) = export_call(&mut m, "OE2XN", PW, &work).unwrap();
        assert_eq!(counts.log, 2);
        let f = read_call_file(&bytes, PW).unwrap();
        let c = open_db(&f.db, m.dir.path());
        assert_eq!(
            q::<String>(&c, "SELECT group_concat(local) FROM log"),
            "OE2XN-1,OE2XN"
        );
    }

    #[test]
    fn copy_uses_column_names() {
        let src = Connection::open_in_memory().unwrap();
        src.execute_batch(
            "CREATE TABLE mail_messages (created_ms INTEGER, subject TEXT, folder TEXT, \
             own_call TEXT, remote_id TEXT, id INTEGER PRIMARY KEY);
             INSERT INTO mail_messages VALUES (99, 'Betreff', 'inbox', 'OE2XNF', 'r1', 42);
             CREATE TABLE stations (call TEXT); CREATE TABLE station_logins (call TEXT, own_call TEXT);
             CREATE TABLE log (id INTEGER, local TEXT); CREATE TABLE log_visits (log_id INTEGER);
             CREATE TABLE mail_groups (own_call TEXT); CREATE TABLE mail_gaps (own_call TEXT);
             CREATE TABLE mail_meta (key TEXT, value TEXT);",
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dst = dir.path().join("d.sqlite");
        drop(Store::open(&dst).unwrap());
        let counts = copy_call_rows(&src, &dst, "OE2XNF").unwrap();
        assert_eq!(counts.mails, 1);
        let c = Connection::open(&dst).unwrap();
        let row: (i64, String, String, i64, String) = c
            .query_row(
                "SELECT id, folder, subject, created_ms, remote_id FROM mail_messages",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(row, (42, "inbox".into(), "Betreff".into(), 99, "r1".into()));
    }

    #[test]
    fn export_includes_secrets() {
        let mut m = mock();
        let work = m.work();
        let (bytes, _) = export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        let s = read_call_file(&bytes, PW).unwrap().secrets;
        assert_eq!(s.station_key.as_deref(), Some("key-new"));
        assert_eq!(s.station_key_old.as_deref(), Some("key-old"));
        assert_eq!(s.mail_user, "OE2XNF");
        assert_eq!(s.mail_password.as_deref(), Some("mail-pw"));
        assert_eq!(s.logins.len(), 2);
        let l = &s.logins["OE2XZR"];
        assert_eq!(
            (l.login.as_deref(), l.sysop.as_deref()),
            (Some("l1"), Some("s1"))
        );
        assert_eq!(s.logins["OE2XZR-8"].login.as_deref(), Some("l2"));
        assert!(!format!("{:?}", s.logins).contains("w-only"));
    }

    #[test]
    fn export_without_station_key() {
        let mut m = mock();
        let v = m.vault.as_mut().unwrap();
        v.set("OE2XNF", SecretKind::StationKey, None).unwrap();
        v.set("OE2XNF", SecretKind::StationKeyOld, None).unwrap();
        let work = m.work();
        let (bytes, counts) = export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        assert!(!counts.station_key);
        assert_eq!(
            read_call_file(&bytes, PW).unwrap().secrets.station_key,
            None
        );
    }

    #[test]
    fn export_normalizes_call_and_requires_settings_entry() {
        let mut m = mock();
        let work = m.work();
        let (bytes, _) = export_call(&mut m, " oe2xnf ", PW, &work).unwrap();
        assert_eq!(read_call_file(&bytes, PW).unwrap().call, "OE2XNF");
        assert!(export_call(&mut m, "OE2XNF-1", PW, &work).is_err());
        assert!(export_call(&mut m, "DL1ABC", PW, &work).is_err());
    }

    #[test]
    fn export_unreadable_vault_fails() {
        let mut m = mock();
        let work = m.work();
        m.vault = Some(Vault::new(
            m.dir.path().join("vault"),
            Box::new(LockedProtector),
        ));
        assert_eq!(
            export_call(&mut m, "OE2XNF", PW, &work).unwrap_err(),
            "Passwortspeicher nicht lesbar, Export abgebrochen"
        );
        m.vault = None;
        assert_eq!(
            export_call(&mut m, "OE2XNF", PW, &work).unwrap_err(),
            "Passwortspeicher nicht lesbar, Export abgebrochen"
        );
    }

    #[test]
    fn export_leaves_no_temp_file() {
        let mut m = mock();
        let work = m.work();
        export_call(&mut m, "OE2XNF", PW, &work).unwrap();
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        m.vault = None;
        export_call(&mut m, "OE2XNF", PW, &work).unwrap_err();
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
        // Fehler nach dem Anlegen des Arbeitsordners: Passwort zu kurz wird
        // früh abgewiesen, ein zu großes Ergebnis später; beides räumt auf.
        export_call(&mut m, "OE2XNF", "kurz", &work).unwrap_err();
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0);
    }

    // ---- Import prüfen -------------------------------------------------

    use crate::callmove::import::{preview, stage};
    use crate::callmove::rows::count_call_rows;

    fn valid_key() -> Zeroizing<String> {
        crate::keys::secret_for_test(&crate::hmode::sec::StationKey::generate(), 1, None)
    }

    /// Mock mit gültigem Stationsschlüssel für OE2XNF.
    fn mock_valid_keys() -> Mock {
        let mut m = mock();
        let v = m.vault.as_mut().unwrap();
        v.set("OE2XNF", SecretKind::StationKey, Some(&valid_key()))
            .unwrap();
        let old = format!("[{}]", valid_key().as_str());
        v.set("OE2XNF", SecretKind::StationKeyOld, Some(&old))
            .unwrap();
        m
    }

    fn exported(m: &mut Mock) -> (Vec<u8>, Counts) {
        let work = m.work();
        export_call(m, "OE2XNF", PW, &work).unwrap()
    }

    #[test]
    fn stage_roundtrip_counts() {
        let mut m = mock_valid_keys();
        let (bytes, counts) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        let st = stage(&bytes, PW, dir.path()).unwrap();
        assert_eq!(st.counts, counts);
        assert_eq!(st.file.call, "OE2XNF");
        assert_eq!(count_call_rows(&st.store.conn, "OE2XNF").unwrap().mails, 2);
    }

    #[test]
    fn import_rejects_foreign_rows() {
        let mut m = mock_valid_keys();
        let (bytes, _) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        let file = read_call_file(&bytes, PW).unwrap();
        let bad = [
            mail("OE2WAO", "evil"),
            log("OE2WAO", "DB0AAA"),
            "INSERT INTO log_visits (log_id, call, at_ms) VALUES (999, 'DB0AAA', 1)".into(),
            "INSERT INTO station_logins (call, own_call) VALUES ('DB0AAA', 'OE2WAO')".into(),
            "INSERT INTO stations (call, kind) VALUES ('DB0CCC', 'user')".into(),
            "INSERT INTO mail_meta (key, value) VALUES ('mail_migration_owner', 'x')".into(),
            "INSERT INTO mail_groups (own_call, name, subscribed) VALUES ('OE2WAO', 'b', 1)".into(),
            "INSERT INTO mail_gaps (own_call, board, lo, hi) VALUES ('OE2WAO', 'b', 1, 2)".into(),
        ];
        for sql in bad {
            let p = dir.path().join("x.sqlite");
            let _ = fs::remove_file(&p);
            fs::write(&p, file.db.as_slice()).unwrap();
            Connection::open(&p).unwrap().execute_batch(&sql).unwrap();
            let mut f = read_call_file(&bytes, PW).unwrap();
            f.db = Zeroizing::new(fs::read(&p).unwrap());
            let bytes2 = crate::callmove::write_call_file(&f, PW).unwrap();
            let work = dir.path().join("w");
            let e = stage(&bytes2, PW, &work).err().unwrap_or_default();
            assert_eq!(e, "Rufzeichen-Datei enthält fremde Daten", "{sql}");
            assert_eq!(fs::read_dir(&work).unwrap().count(), 0, "{sql}");
        }
        // Zielspeicher unberührt.
        assert_eq!(count_call_rows(&m.store.conn, "OE2WAO").unwrap().mails, 1);
    }

    #[test]
    fn stage_rejects_unreadable_station_key() {
        let mut m = mock(); // Schlüssel "key-new" ist kein gültiger Tresorwert
        let (bytes, _) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        let e = stage(&bytes, PW, dir.path()).err().unwrap();
        assert!(e.contains("Stationsschlüssel"), "{e}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn stage_migrates_older_schema() {
        let mut m = mock_valid_keys();
        let (bytes, _) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        // Datenbank ohne `own_call` in den Mail-Tabellen (Stand vor 0.8.1).
        let p = dir.path().join("old.sqlite");
        {
            let f = read_call_file(&bytes, PW).unwrap();
            fs::write(&p, f.db.as_slice()).unwrap();
            let c = Connection::open(&p).unwrap();
            c.execute_batch(
                "DROP TABLE mail_messages; DROP TABLE mail_groups; DROP TABLE mail_gaps;
                 CREATE TABLE mail_messages (id INTEGER PRIMARY KEY AUTOINCREMENT,
                    folder TEXT NOT NULL, board TEXT NOT NULL DEFAULT '',
                    remote_id TEXT NOT NULL, created_ms INTEGER NOT NULL,
                    UNIQUE (folder, board, remote_id));
                 CREATE TABLE mail_groups (name TEXT PRIMARY KEY NOT NULL,
                    subscribed INTEGER NOT NULL DEFAULT 0);
                 CREATE TABLE mail_gaps (board TEXT NOT NULL, lo INTEGER NOT NULL,
                    hi INTEGER NOT NULL, PRIMARY KEY (board, lo));",
            )
            .unwrap();
        }
        let mut f = read_call_file(&bytes, PW).unwrap();
        f.db = Zeroizing::new(fs::read(&p).unwrap());
        let old = crate::callmove::write_call_file(&f, PW).unwrap();
        let st = stage(&old, PW, &dir.path().join("w")).unwrap();
        assert_eq!(st.counts.log, 2);
        assert_eq!(st.counts.logins, 1);
        assert_eq!(st.counts.mails, 0);
        let n: i64 = st
            .store
            .conn
            .query_row(
                "SELECT count(*) FROM pragma_table_info('mail_messages') WHERE name = 'own_call'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 1);
    }

    #[test]
    fn preview_shows_existing_counts() {
        let mut m = mock_valid_keys();
        let (bytes, counts) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        let st = stage(&bytes, PW, dir.path()).unwrap();
        let p = preview(&mut m, &st).unwrap();
        assert_eq!(p.call, "OE2XNF");
        assert_eq!(p.created, "2026-12-07T10:00:00+01:00");
        assert_eq!(p.app_version, "0.8.2");
        assert_eq!(p.incoming, counts);
        assert_eq!(p.existing, Some(counts));
        // Rufzeichen steht am Ziel nicht in den Einstellungen: neu.
        let mut s = Settings::load(&m.settings_dir);
        s.calls.retain(|c| c.call != "OE2XNF");
        s.save(&m.settings_dir).unwrap();
        assert_eq!(preview(&mut m, &st).unwrap().existing, None);
        // Tresor nicht verfügbar: ohne Schlüsselangabe statt Fehler.
        let mut s = Settings::load(&m.settings_dir);
        s.calls.push(CallSettings {
            call: "OE2XNF".into(),
            ..Default::default()
        });
        s.save(&m.settings_dir).unwrap();
        m.vault = None;
        let ex = preview(&mut m, &st).unwrap().existing.unwrap();
        assert!(!ex.station_key);
        assert_eq!(ex.mails, 2);
    }

    #[test]
    fn staged_copy_removed_on_drop() {
        let mut m = mock_valid_keys();
        let (bytes, _) = exported(&mut m);
        let dir = tempfile::tempdir().unwrap();
        let st = stage(&bytes, PW, dir.path()).unwrap();
        assert!(st.path.exists());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        drop(st);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    // ---- Import übernehmen ---------------------------------------------

    use crate::callmove::import::apply;
    use crate::own_calls::SsidProfile;
    use crate::settings::{PortKind, PortSettings};
    use rusqlite::types::Value;

    fn port(id: u32) -> PortSettings {
        PortSettings {
            id: hamterm_transport::PortId(id),
            name: format!("p{id}"),
            enabled: true,
            kind: PortKind::Axudp {
                remote_host: "127.0.0.1".into(),
                remote_port: 10000 + id as u16,
                local_port: 10000 + id as u16,
                keepalive: true,
            },
            link: Default::default(),
            tx_charset: Default::default(),
        }
    }

    fn profile(id: u32, ssids: &[u8], ports: &[u32]) -> SsidProfile {
        SsidProfile {
            id,
            label: format!("P{id}"),
            ssids: ssids.to_vec(),
            ports: ports.to_vec(),
        }
    }

    /// Leeres Ziel (eigene Ordner, Datenbank, Tresor) mit Ports 1 und 3;
    /// mit `calls` zusätzlich OE2WAO (Unterkonfiguration 1 auf Port 1).
    fn target(calls: bool) -> Mock {
        let dir = tempfile::tempdir().unwrap();
        let settings_dir = dir.path().join("config");
        let store = Store::open(&dir.path().join("hamterm.db")).unwrap();
        let vault = Vault::new(dir.path().join("vault"), Box::new(XorProtector));
        let mut s = Settings {
            ports: vec![port(1), port(3)],
            ..Default::default()
        };
        if calls {
            s.calls.push(CallSettings {
                call: "OE2WAO".into(),
                profiles: vec![profile(1, &[0, 1], &[1])],
                ..Default::default()
            });
            s.station.default_profile = 1;
        }
        s.save(&settings_dir).unwrap();
        Mock {
            dir,
            settings_dir,
            store,
            vault: Some(vault),
        }
    }

    /// Ziel, auf dem OE2XNF schon eingerichtet ist (Daten wie die Quelle,
    /// eigene Werte): Unterkonfigurationen 7 (Port 3) und 9 (Port 1),
    /// Standard 9; OE2WAO mit Unterkonfiguration 1 auf Port 1.
    fn replace_target() -> Mock {
        let mut m = mock();
        let mut s = Settings::load(&m.settings_dir);
        s.ports = vec![port(1), port(3)];
        s.calls[0].profiles = vec![profile(1, &[0, 1], &[1])];
        s.calls[1].profiles = vec![profile(7, &[0, 7], &[3]), profile(9, &[3], &[1])];
        s.station.default_profile = 9;
        s.save(&m.settings_dir).unwrap();
        m.sql(
            "UPDATE stations SET name = 'Ziel', preferred_port = 3 WHERE call = 'OE2XZR';
             INSERT INTO stations (call, kind) VALUES ('DB0CCC', 'user');
             INSERT INTO station_logins (call, own_call, login_user) VALUES ('DB0CCC', 'OE2XNF', 'weg');
             UPDATE station_logins SET login_user = 'alt' WHERE call = 'OE2XZR' AND own_call = 'OE2XNF';",
        );
        let v = m.vault.as_mut().unwrap();
        v.set("OE2XNF", SecretKind::StationKey, Some(&valid_key()))
            .unwrap();
        v.set("OE2XNF", SecretKind::StationKeyOld, None).unwrap();
        v.set("OE2WAO", SecretKind::StationKey, Some(&valid_key()))
            .unwrap();
        v.set("OE2XNF", SecretKind::Mail, Some("ziel-pw")).unwrap();
        v.set_login("DB0CCC", "OE2XNF", SecretKind::Login, Some("weg"))
            .unwrap();
        v.set_login("OE2XZR", "OE2XNF", SecretKind::Login, Some("alt"))
            .unwrap();
        m
    }

    /// Quelle für den Ersatz: OE2XNF mit Unterkonfigurationen 7 und 8,
    /// Anmeldung an OE2XZR („neu“) und neuem Kontakt DB0BBB (Port 5).
    fn replace_source() -> Mock {
        let m = mock_valid_keys();
        let mut s = Settings::load(&m.settings_dir);
        s.calls[0].profiles = vec![profile(100, &[0], &[])];
        s.calls[1].profiles = vec![profile(7, &[0, 7], &[]), profile(8, &[5], &[])];
        s.station.default_profile = 100;
        s.save(&m.settings_dir).unwrap();
        m.sql(
            "UPDATE station_logins SET login_user = 'neu' WHERE call = 'OE2XZR' AND own_call = 'OE2XNF';
             UPDATE stations SET preferred_port = 5 WHERE call IN ('OE2XZR', 'DB0BBB');
             INSERT INTO station_logins (call, own_call) VALUES ('DB0BBB', 'OE2XNF');",
        );
        m
    }

    fn import_into(
        src: &mut Mock,
        dst: &mut Mock,
    ) -> Result<crate::callmove::ImportReport, String> {
        let (bytes, _) = exported(src);
        let work = dst.work();
        let st = stage(&bytes, PW, &work).unwrap();
        let safety = dst.dir.path().join("safety");
        apply(dst, st, &safety)
    }

    fn rows(c: &Connection, sql: &str) -> Vec<Vec<Value>> {
        let mut st = c.prepare(sql).unwrap();
        let n = st.column_count();
        st.query_map([], |r| (0..n).map(|i| r.get::<_, Value>(i)).collect())
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn strings(c: &Connection, sql: &str) -> Vec<String> {
        let mut st = c.prepare(sql).unwrap();
        st.query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn fingerprint(m: &mut Mock, call: &str) -> Option<Vec<u8>> {
        let v = m.vault.as_mut().unwrap();
        crate::keys::station_key(v, call)
            .unwrap()
            .map(|k| crate::keys::key_fingerprint(&k).to_vec())
    }

    fn old_fingerprints(m: &mut Mock, call: &str) -> Vec<Vec<u8>> {
        let v = m.vault.as_mut().unwrap();
        crate::keys::old_keys(v, call)
            .unwrap()
            .iter()
            .map(|k| crate::keys::key_fingerprint(k).to_vec())
            .collect()
    }

    fn secret(m: &mut Mock, call: &str, kind: SecretKind) -> Option<String> {
        let v = m.vault.as_mut().unwrap();
        v.get(call, kind).unwrap().map(|s| s.to_string())
    }

    fn login(m: &mut Mock, remote: &str, own: &str, kind: SecretKind) -> Option<String> {
        let v = m.vault.as_mut().unwrap();
        v.get_login(remote, own, kind)
            .unwrap()
            .map(|s| s.to_string())
    }

    #[test]
    fn import_keeps_shared_mail_password() {
        // OE2WAO am Ziel nutzt denselben Mail-Benutzer wie das neue OE2XNF:
        // dessen Passwort wird weder überschrieben noch entfernt.
        let mut src = mock_valid_keys();
        let mut dst = target(true);
        let mut s = Settings::load(&dst.settings_dir);
        s.calls[0].mail.user = "OE2XNF".into();
        s.save(&dst.settings_dir).unwrap();
        dst.vault
            .as_mut()
            .unwrap()
            .set("OE2XNF", SecretKind::Mail, Some("ziel-pw"))
            .unwrap();
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(
            secret(&mut dst, "OE2XNF", SecretKind::Mail).as_deref(),
            Some("ziel-pw")
        );
        // Ohne Passwort in der Datei bleibt es ebenfalls stehen.
        let mut src = mock_valid_keys();
        src.vault
            .as_mut()
            .unwrap()
            .set("OE2XNF", SecretKind::Mail, None)
            .unwrap();
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(
            secret(&mut dst, "OE2XNF", SecretKind::Mail).as_deref(),
            Some("ziel-pw")
        );
    }

    #[test]
    fn callmove_carries_winlink_password_and_settings() {
        // Winlink-Passwort (Schlüssel: eigenes Rufzeichen) und Winlink-
        // Einstellungen ziehen mit um.
        let mut src = mock_valid_keys();
        src.vault
            .as_mut()
            .unwrap()
            .set("OE2XNF", SecretKind::Winlink, Some("wl-pw"))
            .unwrap();
        let mut s = Settings::load(&src.settings_dir);
        let e = s.calls.iter_mut().find(|c| c.call == "OE2XNF").unwrap();
        e.winlink.enabled = true;
        e.winlink.interval_min = 30;
        s.save(&src.settings_dir).unwrap();
        let work = src.work();
        let (bytes, _) = export_call(&mut src, "OE2XNF", PW, &work).unwrap();
        let f = read_call_file(&bytes, PW).unwrap();
        assert_eq!(f.secrets.winlink_password.as_deref(), Some("wl-pw"));
        assert!(f.settings.winlink.enabled);
        let mut dst = target(true);
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(
            secret(&mut dst, "OE2XNF", SecretKind::Winlink).as_deref(),
            Some("wl-pw")
        );
        let w = Settings::load(&dst.settings_dir)
            .call_entry("OE2XNF")
            .unwrap()
            .winlink
            .clone();
        assert!(w.enabled && w.interval_min == 30);
        // Ohne Passwort in der Datei: am Ziel entfernt (wie das Mail-Passwort).
        src.vault
            .as_mut()
            .unwrap()
            .set("OE2XNF", SecretKind::Winlink, None)
            .unwrap();
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(secret(&mut dst, "OE2XNF", SecretKind::Winlink), None);
    }

    #[test]
    fn import_new_call_with_radio_mail_notes_port() {
        let mut src = mock_valid_keys();
        let mut s = Settings::load(&src.settings_dir);
        s.calls[1].mail.radio.enabled = true;
        s.save(&src.settings_dir).unwrap();
        let mut dst = target(true);
        let r = import_into(&mut src, &mut dst).unwrap();
        assert!(
            r.notes
                .iter()
                .any(|n| n.starts_with("Mail über Funk: Port")),
            "{:?}",
            r.notes
        );
        // Beim Ersetzen bleibt der Port des Ziels: kein Hinweis.
        let r = import_into(&mut src, &mut dst).unwrap();
        assert!(r.replaced);
        assert!(!r.notes.iter().any(|n| n.starts_with("Mail über Funk")));
    }

    #[test]
    fn import_new_call_roundtrip() {
        let mut src = mock_valid_keys();
        src.sql(
            "UPDATE mail_messages SET raw_body = X'00FF10' WHERE remote_id = 'x1';
             UPDATE stations SET preferred_port = 3 WHERE call = 'OE2XZR';",
        );
        let mut dst = target(true);
        // Eigene Protokollzeilen am Ziel: neue IDs weichen von der Datei ab.
        dst.sql(&format!(
            "{};{};{}",
            log("OE2WAO", "DB0AAA"),
            log("OE2WAO", "DB0AAA"),
            log("OE2WAO", "DB0AAA")
        ));
        let r = import_into(&mut src, &mut dst).unwrap();
        assert_eq!(r.call, "OE2XNF");
        assert!(!r.replaced);
        assert!(r.needs_ports);
        assert_eq!(r.counts.mails, 2);
        assert_eq!(r.counts.log, 2);

        let s = Settings::load(&dst.settings_dir);
        assert_eq!(s.default_call(), Some("OE2WAO"));
        assert_eq!(s.station.default_profile, 1);
        let e = s.call_entry("OE2XNF").unwrap();
        assert_eq!(e.name, "Funk");
        assert_eq!(e.mail.user, "OE2XNF");
        assert!(!e.profiles.is_empty());
        assert!(e.profiles.iter().all(|p| p.ports.is_empty()));
        assert!(e.profiles.iter().all(|p| p.id != 1));

        assert!(fingerprint(&mut src, "OE2XNF").is_some());
        assert_eq!(
            fingerprint(&mut dst, "OE2XNF"),
            fingerprint(&mut src, "OE2XNF")
        );
        assert_eq!(
            old_fingerprints(&mut dst, "OE2XNF"),
            old_fingerprints(&mut src, "OE2XNF")
        );
        assert_eq!(
            secret(&mut dst, "OE2XNF", SecretKind::Mail).as_deref(),
            Some("mail-pw")
        );
        assert_eq!(
            login(&mut dst, "OE2XZR", "OE2XNF", SecretKind::Login).as_deref(),
            Some("l1")
        );
        assert_eq!(
            login(&mut dst, "OE2XZR", "OE2XNF", SecretKind::Sysop).as_deref(),
            Some("s1")
        );
        assert_eq!(
            login(&mut dst, "OE2XZR-8", "OE2XNF", SecretKind::Login).as_deref(),
            Some("l2")
        );
        assert_eq!(login(&mut dst, "OE2XZR", "OE2WAO", SecretKind::Login), None);

        let (a, b) = (&src.store.conn, &dst.store.conn);
        assert_eq!(
            rows(b, "SELECT call, preferred_port FROM stations"),
            vec![vec![Value::Text("OE2XZR".into()), Value::Null]]
        );
        let logins = "SELECT call, own_call, login_user FROM station_logins \
                      WHERE own_call = 'OE2XNF' ORDER BY call";
        assert_eq!(rows(b, logins), rows(a, logins));
        let visits = "SELECT l.local, l.remote, v.call, v.at_ms FROM log_visits v \
                      JOIN log l ON l.id = v.log_id WHERE l.local LIKE 'OE2XNF%' \
                      ORDER BY l.local, v.call";
        assert_eq!(rows(b, visits).len(), 2);
        assert_eq!(rows(b, visits), rows(a, visits));
        let logs = "SELECT started_ms, last_ms, local, remote, incoming, port_id FROM log \
                    WHERE local LIKE 'OE2XNF%' ORDER BY local";
        assert_eq!(rows(b, logs), rows(a, logs));
        let mails = "SELECT own_call, folder, board, remote_id, subject, created_ms, raw_body \
                     FROM mail_messages WHERE own_call = 'OE2XNF' ORDER BY remote_id";
        assert_eq!(rows(b, mails).len(), 2);
        assert_eq!(rows(b, mails), rows(a, mails));
        assert_eq!(
            q::<Vec<u8>>(
                b,
                "SELECT raw_body FROM mail_messages WHERE remote_id = 'x1'"
            ),
            vec![0, 255, 16]
        );
        let groups = "SELECT * FROM mail_groups WHERE own_call = 'OE2XNF'";
        assert_eq!(rows(b, groups), rows(a, groups));
        let gaps = "SELECT * FROM mail_gaps WHERE own_call = 'OE2XNF'";
        assert_eq!(rows(b, gaps), rows(a, gaps));
        assert_eq!(
            q::<String>(
                b,
                "SELECT value FROM mail_meta WHERE key = 'last_sync_ms:OE2XNF'"
            ),
            "5"
        );
        assert_eq!(
            q::<i64>(
                b,
                "SELECT count(*) FROM mail_meta WHERE key = 'mail_migration_owner'"
            ),
            0
        );
        // Angehängte Datei wieder gelöst, keine Hilfstabelle übrig.
        assert_eq!(rows(b, "PRAGMA database_list").len(), 2);
        assert_eq!(q::<i64>(b, "SELECT count(*) FROM temp.sqlite_master"), 0);
    }

    #[test]
    fn callmove_carries_winlink_rows() {
        use crate::store::{MailAccount, MailFolder, NewMail};
        let mut src = mock_valid_keys();
        let w = src.store.winlink_of("OE2XNF");
        let nm = NewMail {
            folder: MailFolder::Inbox,
            board: String::new(),
            remote_id: "WLIN00000001".into(),
            article_no: None,
            radio_no: None,
            from_addr: "OE1ABC".into(),
            to_addr: "OE2XNF".into(),
            subject: "Winlink".into(),
            date_ms: Some(1_000),
            size: 4,
            lines: 1,
            body: Some("Text".into()),
            raw_headers: String::new(),
            unread: true,
            raw: None,
        };
        // Gleiche Kennung wie eine PR-Box-Mail: beide Zeilen ziehen um.
        w.insert_received(&nm, "x1").unwrap().unwrap();
        w.insert_received(&nm, "WLIN00000001").unwrap().unwrap();
        w.queue_mime(
            "OE1ABC",
            "Raus",
            b"Mid: WLOUT0000001\r\n\r\nx",
            "WLOUT0000001",
        )
        .unwrap();
        w.set_last_sync(77).unwrap();
        let mut dst = target(true);
        let r = import_into(&mut src, &mut dst).unwrap();
        assert_eq!(r.counts.mails, 5);
        let (a, b) = (&src.store.conn, &dst.store.conn);
        let mails = "SELECT own_call, account, folder, board, remote_id, subject, raw_body \
                     FROM mail_messages WHERE own_call = 'OE2XNF' \
                     ORDER BY account, folder, remote_id";
        assert_eq!(rows(b, mails).len(), 5);
        assert_eq!(rows(b, mails), rows(a, mails));
        let wd = dst.store.winlink_of("OE2XNF");
        let known = wd.known_mids().unwrap();
        assert_eq!(known.len(), 2);
        assert!(known.contains("x1") && known.contains("WLIN00000001"));
        let out = wd.outbox_sendable().unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].account, MailAccount::Winlink);
        assert_eq!(wd.last_sync().unwrap(), Some(77));
        // Die PR-Box am Ziel sieht nur ihre zwei Mails.
        assert_eq!(
            dst.store
                .mail_of("OE2XNF")
                .list(MailFolder::Inbox, "", "", 50)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn import_into_target_without_calls_becomes_default() {
        let mut src = mock_valid_keys();
        let mut dst = target(false);
        let r = import_into(&mut src, &mut dst).unwrap();
        assert!(!r.replaced);
        let s = Settings::load(&dst.settings_dir);
        assert_eq!(s.default_call(), Some("OE2XNF"));
        let first = s.call_entry("OE2XNF").unwrap().profiles[0].id;
        assert_eq!(s.station.default_profile, first);
    }

    #[test]
    fn import_profile_ids_never_collide() {
        let mut src = mock_valid_keys();
        let mut s = Settings::load(&src.settings_dir);
        s.calls[0].profiles = vec![profile(100, &[0], &[])];
        s.calls[1].profiles = vec![profile(2, &[0], &[]), profile(3, &[1], &[])];
        s.station.default_profile = 100;
        s.save(&src.settings_dir).unwrap();
        let mut dst = target(true);
        let mut t = Settings::load(&dst.settings_dir);
        t.calls[0].profiles = vec![profile(2, &[0], &[1])];
        t.station.default_profile = 2;
        t.save(&dst.settings_dir).unwrap();
        let before = t.call_entry("OE2WAO").unwrap().clone();

        import_into(&mut src, &mut dst).unwrap();
        let s = Settings::load(&dst.settings_dir);
        assert_eq!(s.call_entry("OE2WAO").unwrap(), &before);
        assert_eq!(s.station.default_profile, 2);
        let ids: Vec<u32> = s
            .call_entry("OE2XNF")
            .unwrap()
            .profiles
            .iter()
            .map(|p| p.id)
            .collect();
        assert_eq!(ids, vec![1, 3]);
        crate::settings::validate_calls(&s.calls).unwrap();
    }

    #[test]
    fn replace_keeps_ports_of_same_profile_ids() {
        let mut src = replace_source();
        let mut dst = replace_target();
        let r = import_into(&mut src, &mut dst).unwrap();
        assert!(r.replaced);
        assert!(r.needs_ports);
        let s = Settings::load(&dst.settings_dir);
        let e = s.call_entry("OE2XNF").unwrap();
        let got: Vec<(u32, Vec<u8>, Vec<u32>)> = e
            .profiles
            .iter()
            .map(|p| (p.id, p.ssids.clone(), p.ports.clone()))
            .collect();
        // 7 bleibt samt Port; 8 gibt es am Ziel nicht (9 entfällt): frisch.
        assert_eq!(got, vec![(7, vec![0, 7], vec![3]), (2, vec![5], vec![])]);
        assert_eq!(e.name, "Funk");
        // Alle Unterkonfigurationen mit Port: kein Hinweis.
        let mut src2 = mock_valid_keys();
        let mut s2 = Settings::load(&src2.settings_dir);
        s2.calls[1].profiles = vec![profile(7, &[0, 7], &[])];
        s2.save(&src2.settings_dir).unwrap();
        let r = import_into(&mut src2, &mut dst).unwrap();
        assert!(!r.needs_ports);
    }

    #[test]
    fn replace_fixes_default_profile() {
        let mut src = replace_source();
        let mut dst = replace_target();
        import_into(&mut src, &mut dst).unwrap();
        let s = Settings::load(&dst.settings_dir);
        assert_eq!(s.station.default_profile, 7);
        assert_eq!(s.default_call(), Some("OE2XNF"));
        // Standard bei einem anderen Rufzeichen bleibt.
        let mut dst = replace_target();
        let mut t = Settings::load(&dst.settings_dir);
        t.station.default_profile = 1;
        t.save(&dst.settings_dir).unwrap();
        let mut src = replace_source();
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(Settings::load(&dst.settings_dir).station.default_profile, 1);
    }

    #[test]
    fn replace_leaves_other_call_untouched() {
        let mut src = replace_source();
        let mut dst = replace_target();
        let queries = [
            "SELECT * FROM mail_messages WHERE own_call <> 'OE2XNF' ORDER BY id",
            "SELECT * FROM mail_groups WHERE own_call <> 'OE2XNF' ORDER BY name",
            "SELECT * FROM mail_gaps WHERE own_call <> 'OE2XNF' ORDER BY board, lo",
            "SELECT * FROM mail_meta WHERE key NOT LIKE '%:OE2XNF' ORDER BY key",
            "SELECT * FROM log WHERE local NOT LIKE 'OE2XNF%' ORDER BY id",
            "SELECT v.* FROM log_visits v JOIN log l ON l.id = v.log_id \
             WHERE l.local NOT LIKE 'OE2XNF%' ORDER BY v.log_id, v.call",
            "SELECT * FROM station_logins WHERE own_call <> 'OE2XNF' ORDER BY call",
            "SELECT * FROM stations WHERE call <> 'DB0BBB' ORDER BY call",
        ];
        let before: Vec<_> = queries.iter().map(|q| rows(&dst.store.conn, q)).collect();
        assert!(before.iter().all(|r| !r.is_empty()));
        let key_before = fingerprint(&mut dst, "OE2WAO");
        let login_before = login(&mut dst, "OE2XZR", "OE2WAO", SecretKind::Login);
        let entry_before = Settings::load(&dst.settings_dir)
            .call_entry("OE2WAO")
            .unwrap()
            .clone();

        import_into(&mut src, &mut dst).unwrap();
        for (q, b) in queries.iter().zip(&before) {
            assert_eq!(&rows(&dst.store.conn, q), b, "{q}");
        }
        assert_eq!(fingerprint(&mut dst, "OE2WAO"), key_before);
        assert_eq!(
            login(&mut dst, "OE2XZR", "OE2WAO", SecretKind::Login),
            login_before
        );
        assert_eq!(
            Settings::load(&dst.settings_dir)
                .call_entry("OE2WAO")
                .unwrap(),
            &entry_before
        );
        // Daten von OE2XNF selbst sind ersetzt.
        assert_eq!(
            strings(
                &dst.store.conn,
                "SELECT remote_id FROM mail_messages WHERE own_call = 'OE2XNF' ORDER BY remote_id"
            ),
            vec!["x1", "x2"]
        );
        assert_eq!(
            q::<i64>(
                &dst.store.conn,
                "SELECT count(*) FROM log WHERE local LIKE 'OE2XNF%'"
            ),
            2
        );
    }

    #[test]
    fn replace_existing_contact_unchanged_but_login_replaced() {
        let mut src = replace_source();
        let mut dst = replace_target();
        import_into(&mut src, &mut dst).unwrap();
        let c = &dst.store.conn;
        assert_eq!(
            rows(
                c,
                "SELECT name, preferred_port FROM stations WHERE call = 'OE2XZR'"
            ),
            vec![vec![Value::Text("Ziel".into()), Value::Integer(3)]]
        );
        assert_eq!(
            rows(
                c,
                "SELECT preferred_port FROM stations WHERE call = 'DB0BBB'"
            ),
            vec![vec![Value::Null]]
        );
        assert_eq!(
            strings(
                c,
                "SELECT call || ':' || login_user FROM station_logins \
                 WHERE own_call = 'OE2XNF' ORDER BY call"
            ),
            vec!["DB0BBB:", "OE2XZR:neu"]
        );
        // Kontakt DB0CCC bleibt (nur seine Anmeldung als OE2XNF entfällt).
        assert_eq!(
            q::<i64>(c, "SELECT count(*) FROM stations WHERE call = 'DB0CCC'"),
            1
        );
        // Tresor: Anmeldungen von OE2XNF wie in der Datei.
        assert_eq!(login(&mut dst, "DB0CCC", "OE2XNF", SecretKind::Login), None);
        assert_eq!(
            login(&mut dst, "OE2XZR", "OE2XNF", SecretKind::Login).as_deref(),
            Some("l1")
        );
        assert_eq!(
            login(&mut dst, "OE2XZR-8", "OE2XNF", SecretKind::Login).as_deref(),
            Some("l2")
        );
        assert_eq!(
            secret(&mut dst, "OE2XNF", SecretKind::Mail).as_deref(),
            Some("mail-pw")
        );
    }

    #[test]
    fn replace_station_key_follows_carry_over() {
        // Zielschlüssel ≠ Dateischlüssel: Datei aktiv, Ziel in der alten Liste.
        let mut src = replace_source();
        let mut dst = replace_target();
        let target_key = fingerprint(&mut dst, "OE2XNF").unwrap();
        let file_key = fingerprint(&mut src, "OE2XNF").unwrap();
        assert_ne!(target_key, file_key);
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(fingerprint(&mut dst, "OE2XNF").unwrap(), file_key);
        let old = old_fingerprints(&mut dst, "OE2XNF");
        assert!(old.contains(&target_key));
        for k in old_fingerprints(&mut src, "OE2XNF") {
            assert!(old.contains(&k));
        }

        // Dateischlüssel ist Vorgänger des Zielschlüssels: Ziel bleibt aktiv.
        let mut src = replace_source();
        let mut dst = replace_target();
        let file_raw = secret(&mut src, "OE2XNF", SecretKind::StationKey).unwrap();
        let v = dst.vault.as_mut().unwrap();
        v.set(
            "OE2XNF",
            SecretKind::StationKeyOld,
            Some(&format!("[{file_raw}]")),
        )
        .unwrap();
        let target_key = fingerprint(&mut dst, "OE2XNF").unwrap();
        import_into(&mut src, &mut dst).unwrap();
        assert_eq!(fingerprint(&mut dst, "OE2XNF").unwrap(), target_key);
        assert!(old_fingerprints(&mut dst, "OE2XNF").contains(&file_key_of(&file_raw)));
    }

    fn file_key_of(raw: &str) -> Vec<u8> {
        let (k, _) = crate::keys::station_key_from_secret(raw, 0).unwrap();
        crate::keys::key_fingerprint(&k).to_vec()
    }

    /// Alle Zeilen aller betroffenen Tabellen.
    fn snapshot(m: &mut Mock) -> (Vec<Vec<Vec<Value>>>, String, Vec<u8>) {
        let tables = [
            "mail_messages",
            "mail_groups",
            "mail_gaps",
            "mail_meta",
            "log",
            "log_visits",
            "station_logins",
            "stations",
        ];
        let db = tables
            .iter()
            .map(|t| rows(&m.store.conn, &format!("SELECT * FROM {t} ORDER BY 1, 2")))
            .collect();
        let vault = m.vault.as_mut().unwrap().export_all().unwrap().to_string();
        let settings = fs::read(m.settings_dir.join("settings.toml")).unwrap();
        (db, vault, settings)
    }

    #[test]
    fn failure_after_db_rolls_back_everything() {
        // a) Tresor nicht schreibbar, b) Einstellungen nicht schreibbar
        // (nach dem Tresor: der muss zurückgesetzt werden).
        for case in ["vault", "settings"] {
            let mut src = replace_source();
            let mut dst = replace_target();
            let before = snapshot(&mut dst);
            let blocker = match case {
                "vault" => dst.dir.path().join("vault").join("vault.dat.tmp"),
                _ => dst.settings_dir.join("settings.toml.tmp"),
            };
            fs::create_dir_all(&blocker).unwrap();
            let e = import_into(&mut src, &mut dst).unwrap_err();
            match case {
                "vault" => assert!(
                    e.contains("Passwortspeicher") || e.contains("Tresor"),
                    "{e}"
                ),
                _ => assert!(e.starts_with("Einstellungen nicht speicherbar"), "{e}"),
            }
            // Frischer Tresor-Zugriff: Stand auf der Platte.
            dst.vault = Some(Vault::new(
                dst.dir.path().join("vault"),
                Box::new(XorProtector),
            ));
            assert!(snapshot(&mut dst) == before, "{case}");
            assert_eq!(
                rows(&dst.store.conn, "PRAGMA database_list").len(),
                2,
                "{case}"
            );
            assert!(dst.store.conn.is_autocommit(), "{case}");
            // Danach klappt der Import.
            fs::remove_dir(&blocker).unwrap();
            let mut src = replace_source();
            import_into(&mut src, &mut dst).unwrap();
        }
    }

    #[test]
    fn import_creates_safety_backup() {
        let mut src = mock_valid_keys();
        let mut dst = target(true);
        let r = import_into(&mut src, &mut dst).unwrap();
        let list = crate::backup::list_safety(&dst.dir.path().join("safety"));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].path, r.safety);
        assert!(Path::new(&r.safety).exists());
    }

    #[test]
    fn apply_rejects_trigger_or_view_in_file() {
        for sql in [
            "CREATE TRIGGER evil AFTER INSERT ON log BEGIN DELETE FROM log; END",
            "CREATE VIEW evil AS SELECT * FROM log",
        ] {
            let mut src = mock_valid_keys();
            let mut dst = target(true);
            let (bytes, _) = exported(&mut src);
            let work = dst.work();
            let st = stage(&bytes, PW, &work).unwrap();
            st.store.conn.execute_batch(sql).unwrap();
            let safety = dst.dir.path().join("safety");
            assert_eq!(
                apply(&mut dst, st, &safety).unwrap_err(),
                "Rufzeichen-Datei ungültig"
            );
            assert!(Settings::load(&dst.settings_dir)
                .call_entry("OE2XNF")
                .is_none());
        }
    }
}
