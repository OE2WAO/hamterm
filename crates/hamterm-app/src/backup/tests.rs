//! Tests für Erstellen, Prüfen und Einspielen (nur in Temp-Ordnern).

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Duration, FixedOffset, TimeZone};
use zeroize::Zeroizing;

use super::format::{self, Contents, FormatError, Manifest, FORMAT};
use super::*;
use crate::settings::{PortKind, Settings};
use crate::store::{NewLogEntry, Station, StationKind, Store, SCHEMA_VERSION};
use crate::vault::{KeyProtector, SecretKind, UnprotectError, Vault};

/// Test-Schlüsselschutz (kein DPAPI).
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

/// Schlüsselschutz nicht verfügbar (wie unter Linux/Pi).
struct NoProtector;
impl KeyProtector for NoProtector {
    fn protect(&self, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("nicht verfügbar".into())
    }
    fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
        Err(UnprotectError::Invalid)
    }
    fn available(&self) -> bool {
        false
    }
}

/// Schlüsselbund gesperrt: `unprotect` scheitert vorübergehend.
struct LockedProtector;
impl KeyProtector for LockedProtector {
    fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
        XorProtector.protect(key)
    }
    fn unprotect(&self, _: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
        Err(UnprotectError::Transient("gesperrt".into()))
    }
}

const PW: &str = "Backup-Passwort-1";
const SECRET: &str = "Geheim-Login-4711";

struct Mock {
    dir: tempfile::TempDir,
    settings_dir: PathBuf,
    store: Store,
    vault: Option<Vault>,
    applied: Vec<Settings>,
    fail_apply: bool,
    fail_reset: bool,
    flushes: Cell<u32>,
    resets: Cell<u32>,
    now: DateTime<FixedOffset>,
    /// Ob der Tresor gerade „gesperrt“ ist (wie der Mutex in `AppTarget`).
    vault_held: bool,
    /// Ob der Tresor beim Leeren des Journals noch gehalten wurde.
    held_at_flush: Cell<Option<bool>>,
}

impl Mock {
    fn new() -> Mock {
        let dir = tempfile::tempdir().unwrap();
        let settings_dir = dir.path().join("config");
        fs::create_dir_all(&settings_dir).unwrap();
        let data = dir.path().join("data");
        fs::create_dir_all(&data).unwrap();
        let store = Store::open(&data.join("hamterm.db")).unwrap();
        let vault = Vault::new(dir.path().join("vault"), Box::new(XorProtector));
        let now = FixedOffset::east_opt(3600)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 23, 21, 1, 30)
            .unwrap();
        Mock {
            dir,
            settings_dir,
            store,
            vault: Some(vault),
            applied: Vec::new(),
            fail_apply: false,
            fail_reset: false,
            flushes: Cell::new(0),
            resets: Cell::new(0),
            now,
            vault_held: false,
            held_at_flush: Cell::new(None),
        }
    }

    fn safety_dir(&self) -> PathBuf {
        self.dir.path().join("data").join("backups")
    }

    /// Einstellungen (Rufzeichen), zwei Stationen, ein Protokolleintrag, ein Passwort.
    fn filled(call: &str, stations: &[&str]) -> Mock {
        let mut m = Mock::new();
        let mut s = Settings::default();
        s.set_single_call(call, 0);
        s.save(&m.settings_dir).unwrap();
        for c in stations {
            m.store
                .save_station(
                    &Station {
                        call: (*c).into(),
                        kind: StationKind::User,
                        ..Default::default()
                    },
                    None,
                )
                .unwrap();
        }
        let id = m
            .store
            .log_open(&NewLogEntry {
                started_ms: 1000,
                local: call.into(),
                remote: stations[0].into(),
                via: vec![],
                incoming: false,
                port_id: 1,
                port_name: "HAMNET".into(),
            })
            .unwrap();
        m.store.log_visit(id, stations[0], 1100).unwrap();
        m.vault
            .as_mut()
            .unwrap()
            .set(stations[0], SecretKind::Login, Some(SECRET))
            .unwrap();
        m
    }

    fn calls(&self) -> Vec<String> {
        let mut st = self
            .store
            .conn
            .prepare("SELECT call FROM stations ORDER BY call")
            .unwrap();
        let rows = st.query_map([], |r| r.get::<_, String>(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
    }

    fn count(&self, t: &str) -> i64 {
        self.store
            .conn
            .query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
            .unwrap()
    }

    fn settings_call(&self) -> String {
        Settings::load(&self.settings_dir)
            .default_call()
            .unwrap_or("")
            .to_string()
    }

    fn login(&mut self, call: &str) -> Option<String> {
        self.vault
            .as_mut()
            .unwrap()
            .get(call, SecretKind::Login)
            .unwrap()
            .map(|s| s.to_string())
    }
}

impl Target for Mock {
    fn settings_dir(&self) -> &Path {
        &self.settings_dir
    }
    fn store(&self) -> Result<&Store, String> {
        Ok(&self.store)
    }
    fn vault(&mut self) -> Option<&mut Vault> {
        self.vault_held = self.vault.is_some();
        self.vault.as_mut()
    }
    fn release_vault(&mut self) {
        self.vault_held = false;
    }
    fn flush_journal(&self) -> Result<(), String> {
        self.held_at_flush.set(Some(self.vault_held));
        self.flushes.set(self.flushes.get() + 1);
        Ok(())
    }
    fn reset_journal(&self) -> Result<(), String> {
        if self.fail_reset {
            return Err("Journal antwortet nicht".into());
        }
        self.resets.set(self.resets.get() + 1);
        Ok(())
    }
    fn apply_settings(&mut self, s: Settings) -> Result<(), String> {
        if self.fail_apply {
            return Err("Port belegt".into());
        }
        s.save(&self.settings_dir).map_err(|e| e.to_string())?;
        self.applied.push(s);
        Ok(())
    }
    fn app_version(&self) -> &str {
        "0.2.0"
    }
    fn now(&self) -> DateTime<FixedOffset> {
        self.now
    }
}

const ALL: [Part; 4] = [Part::Settings, Part::Stations, Part::Log, Part::Secrets];
const NO_SECRETS: [Part; 3] = [Part::Settings, Part::Stations, Part::Log];
/// Die Sicherung vor dem Einspielen enthält zusätzlich die APRS-Nachrichten.
const SAFETY_ALL: [Part; 5] = [
    Part::Settings,
    Part::Stations,
    Part::Log,
    Part::Aprs,
    Part::Secrets,
];
const SAFETY_NO_SECRETS: [Part; 4] = [Part::Settings, Part::Stations, Part::Log, Part::Aprs];

fn out_file() -> (tempfile::TempDir, PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("hamterm-backup-2026-11-23.htbak");
    (d, p)
}

fn unpack_plain(path: &Path) -> Contents {
    format::unpack(&fs::read(path).unwrap()).unwrap()
}

/// Schreibt ein selbst gebautes (unverschlüsseltes) Backup.
fn write_contents(path: &Path, c: &Contents) {
    fs::write(path, format::pack(c).unwrap()).unwrap();
}

/// Dateien im Sicherungsordner (ohne Unterordner sollen keine übrig bleiben).
fn entries(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = match fs::read_dir(dir) {
        Ok(rd) => rd
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    v.sort();
    v
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn roundtrip_all_parts_with_password() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR", "OE5DXL"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();
    assert!(a.flushes.get() >= 1, "Journal vorher geleert");
    let raw = fs::read(&file).unwrap();
    assert!(raw.starts_with(b"HTBAK1"));
    assert!(!contains(&raw, SECRET.as_bytes()));

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = b.safety_dir();
    let report = restore(&mut b, &file, Some(PW), &ALL, &safety).unwrap();
    assert!(report.safety.exists());
    assert_eq!(b.calls(), vec!["OE2XZR", "OE5DXL"]);
    assert_eq!(b.count("log"), 1);
    assert_eq!(b.count("log_visits"), 1);
    assert_eq!(b.login("OE2XZR").as_deref(), Some(SECRET));
    assert_eq!(b.login("DL1ABC"), None);
    assert_eq!(b.applied.len(), 1);
    assert_eq!(b.settings_call(), "OE2WAO");
    assert_eq!(
        b.resets.get(),
        1,
        "Journal nach Protokoll-Ersatz zurückgesetzt"
    );
}

#[test]
fn roundtrip_logins_per_own_call() {
    use crate::login::LoginMethod;
    use crate::store::StationLogin;
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    for (own, user) in [("OE2WAO", "wao"), ("OE2XKL", "xkl")] {
        a.store
            .save_station_login(&StationLogin {
                call: "OE2XZR".into(),
                own_call: own.into(),
                login_user: user.into(),
                login_method: LoginMethod::Numbers,
                login_auto: true,
            })
            .unwrap();
        a.vault
            .as_mut()
            .unwrap()
            .set_login(
                "OE2XZR",
                own,
                SecretKind::Login,
                Some(&format!("pw-{user}")),
            )
            .unwrap();
    }
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();
    let raw = fs::read(&file).unwrap();
    assert!(!contains(&raw, b"pw-wao"));

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, Some(PW), &ALL, &safety).unwrap();
    assert_eq!(b.count("station_logins"), 2);
    assert_eq!(
        b.store
            .station_login("OE2XZR", "OE2XKL")
            .unwrap()
            .unwrap()
            .login_user,
        "xkl"
    );
    let v = b.vault.as_mut().unwrap();
    for own in ["OE2WAO", "OE2XKL"] {
        let got = v.get_login("OE2XZR", own, SecretKind::Login).unwrap();
        assert!(got.is_some(), "{own}");
    }
}

#[test]
fn backup_contains_station_key() {
    use crate::hmode::sec::fingerprint_text;
    use base64::Engine as _;
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let key = crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO-8").unwrap();
    let sk = key.to_bytes();
    let sk_b64 = base64::engine::general_purpose::STANDARD.encode(sk.as_slice());
    // Verschlüsseltes Backup: Schlüssel enthalten, aber nicht lesbar.
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();
    let raw = fs::read(&file).unwrap();
    assert!(!contains(&raw, sk.as_slice()) && !contains(&raw, sk_b64.as_bytes()));
    // Unverschlüsseltes Backup ohne Passwörter: kein Schlüssel.
    let (_d2, plain) = out_file();
    create(&mut a, &NO_SECRETS, None, &plain).unwrap();
    for (name, data) in &unpack_plain(&plain).files {
        assert!(
            !contains(data, sk.as_slice()) && !contains(data, sk_b64.as_bytes()),
            "{name}"
        );
    }
    // Sicherung vor dem Einspielen: versiegelt, nicht im Klartext.
    let dir = a.safety_dir();
    let safety = safety_create(&mut a, &dir, None).unwrap();
    for (name, data) in &unpack_plain(&safety).files {
        assert!(!contains(data, sk_b64.as_bytes()), "{name}");
    }
    // Auf einem anderen Rechner einspielen: gleicher Fingerabdruck.
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety_dir = b.safety_dir();
    restore(&mut b, &file, Some(PW), &ALL, &safety_dir).unwrap();
    let back = crate::keys::station_key(b.vault.as_mut().unwrap(), "OE2WAO")
        .unwrap()
        .expect("Stationsschlüssel eingespielt");
    assert_eq!(
        fingerprint_text(&back.public()),
        fingerprint_text(&key.public())
    );
    assert_eq!(back.to_bytes(), key.to_bytes());
}

#[test]
fn unprotected_backup_carries_station_key_only() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let key = crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let parts = [Part::Settings, Part::Stations, Part::Log, Part::StationKey];
    let (_d, file) = out_file();
    create(&mut a, &parts, None, &file).unwrap();
    let c = unpack_plain(&file);
    assert!(c.files.contains_key("station-keys/OE2WAO.hamterm-key"));
    assert!(!c.files.contains_key(STATION_KEY_FILE));
    // Keine Passwörter in der ungeschützten Datei.
    let raw = fs::read(&file).unwrap();
    assert!(!contains(&raw, SECRET.as_bytes()));
    assert!(!c.files.contains_key(SECRETS_JSON) && !c.files.contains_key(SECRETS_VAULT));
    let info = inspect(&file, None).unwrap();
    assert!(!info.encrypted);
    assert_eq!(info.parts, parts.to_vec());
    // Neuer Rechner: Schlüssel kommt an, Passwörter nicht.
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let fresh = crate::keys::ensure_station_key(b.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let dir = b.safety_dir();
    restore(&mut b, &file, None, &[Part::StationKey], &dir).unwrap();
    let back = crate::keys::station_key(b.vault.as_mut().unwrap(), "OE2WAO")
        .unwrap()
        .unwrap();
    assert_eq!(back.public(), key.public());
    // Der eben erzeugte bleibt als alter erhalten.
    let old = crate::keys::old_keys(b.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    assert!(old.iter().any(|k| k.public() == fresh.public()));
    // Früherer Schlüssel aus einer alten Sicherung: aktueller bleibt, Hinweis.
    let (newer, _) = crate::keys::rotate(b.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let r = restore(&mut b, &file, None, &[Part::StationKey], &dir).unwrap();
    assert!(
        r.notes.iter().any(|n| n.contains("früherer")),
        "{:?}",
        r.notes
    );
    let now = crate::keys::station_key(b.vault.as_mut().unwrap(), "OE2WAO")
        .unwrap()
        .unwrap();
    assert_eq!(now.public(), newer.public());
}

/// Zweites Rufzeichen in die gespeicherten Einstellungen eintragen.
fn add_call(m: &Mock, call: &str) {
    let mut s = Settings::load(&m.settings_dir);
    s.calls.push(crate::own_calls::CallSettings {
        call: call.into(),
        ..Default::default()
    });
    s.save(&m.settings_dir).unwrap();
}

#[test]
fn backup_contains_key_of_every_call() {
    use crate::hmode::sec::fingerprint_text;
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    add_call(&a, "OE1XYZ");
    let k1 = crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let k2 = crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE1XYZ").unwrap();
    let (_d, file) = out_file();
    let report = create(&mut a, &[Part::Settings, Part::StationKey], None, &file).unwrap();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
    let c = unpack_plain(&file);
    assert!(c.files.contains_key("station-keys/OE2WAO.hamterm-key"));
    assert!(c.files.contains_key("station-keys/OE1XYZ.hamterm-key"));
    let mut b = Mock::new();
    let dir = b.safety_dir();
    restore(&mut b, &file, None, &[Part::StationKey], &dir).unwrap();
    for (call, key) in [("OE2WAO", &k1), ("OE1XYZ", &k2)] {
        let back = crate::keys::station_key(b.vault.as_mut().unwrap(), call)
            .unwrap()
            .expect("Schlüssel eingespielt");
        assert_eq!(
            fingerprint_text(&back.public()),
            fingerprint_text(&key.public()),
            "{call}"
        );
    }
}

#[test]
fn old_backup_with_single_key_still_restores() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let key = crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let (_d, file) = out_file();
    create(&mut a, &[Part::Settings, Part::StationKey], None, &file).unwrap();
    // Alte Form: nur `station.hamterm-key`.
    let mut c = unpack_plain(&file);
    let data = c.files.remove("station-keys/OE2WAO.hamterm-key").unwrap();
    c.files.insert(STATION_KEY_FILE.into(), data);
    write_contents(&file, &c);
    assert!(inspect(&file, None)
        .unwrap()
        .parts
        .contains(&Part::StationKey));
    let mut b = Mock::new();
    let dir = b.safety_dir();
    restore(
        &mut b,
        &file,
        None,
        &[Part::Settings, Part::StationKey],
        &dir,
    )
    .unwrap();
    let back = crate::keys::station_key(b.vault.as_mut().unwrap(), "OE2WAO")
        .unwrap()
        .expect("Schlüssel unter dem Rufzeichen der Einstellungen");
    assert_eq!(back.public(), key.public());
}

#[test]
fn backup_skips_call_without_key_with_note() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    add_call(&a, "OE1XYZ");
    crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let (_d, file) = out_file();
    let report = create(&mut a, &[Part::Settings, Part::StationKey], None, &file).unwrap();
    assert_eq!(
        report.notes,
        vec!["Kein Stationsschlüssel für OE1XYZ – nicht gesichert".to_string()]
    );
    let c = unpack_plain(&file);
    assert!(c.files.contains_key("station-keys/OE2WAO.hamterm-key"));
    assert!(!c.files.contains_key("station-keys/OE1XYZ.hamterm-key"));
}

#[test]
fn station_key_part_needs_call_and_key() {
    let (_d, file) = out_file();
    let mut a = Mock::new();
    let err = create(&mut a, &[Part::StationKey], None, &file).unwrap_err();
    assert!(err.contains("Rufzeichen"), "{err}");
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let err = create(&mut a, &[Part::StationKey], None, &file).unwrap_err();
    assert!(err.contains("Noch kein Stationsschlüssel"), "{err}");
    a.vault = None;
    let err = create(&mut a, &[Part::StationKey], None, &file).unwrap_err();
    assert!(err.contains("nicht verfügbar"), "{err}");
    assert!(!file.exists());
}

#[test]
fn damaged_station_key_file_rejected() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    crate::keys::ensure_station_key(a.vault.as_mut().unwrap(), "OE2WAO").unwrap();
    let (_d, file) = out_file();
    create(&mut a, &[Part::Settings, Part::StationKey], None, &file).unwrap();
    let mut c = unpack_plain(&file);
    c.files.insert(
        STATION_KEY_FILE.into(),
        Zeroizing::new(b"{\"v\":2}".to_vec()),
    );
    fs::write(&file, format::pack(&c).unwrap()).unwrap();
    let err = inspect(&file, None).unwrap_err().to_string();
    assert!(err.contains("Stationsschlüssel ungültig"), "{err}");
}

#[test]
fn backup_contains_peer_keys_and_restore_never_weakens_local_trust() {
    use crate::store::TrustStatus;
    let a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let k1 = crate::hmode::sec::StationKey::generate().public();
    let k2 = crate::hmode::sec::StationKey::generate().public();
    a.store.key_seen("OE2XZR", &k1, 10, None).unwrap();
    a.store
        .key_set_status("OE2XZR", &k1, TrustStatus::Confirmed)
        .unwrap();
    a.store.key_seen("OE2XZR", &k2, 20, None).unwrap(); // strittig
    a.store.h_seen_mark("OE2XZR-8").unwrap();
    let mut a = a;
    let (_d, file) = out_file();
    create(&mut a, &[Part::Stations, Part::Log], None, &file).unwrap();
    // Neuer Rechner ohne Vertrauensspeicher: bekommt alles.
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Stations], &safety).unwrap();
    let l = b.store.key_lookup("OE2XZR").unwrap();
    assert_eq!(l.len(), 2);
    let st = |k: &[u8; 32]| l.iter().find(|x| &x.pubkey == k).unwrap().status;
    assert_eq!(st(&k1), TrustStatus::Confirmed);
    assert_eq!(st(&k2), TrustStatus::Disputed);
    assert!(b.store.h_seen("OE2XZR").unwrap());
    // Rechner mit eigenem Stand zum Rufzeichen: lokale Zeilen bleiben, Schlüssel der
    // Sicherung kommen mit ihrem Status dazu (bestätigt bleibt bestätigt).
    let mut c = Mock::filled("OE2WAO", &["OE2XZR"]);
    let k3 = crate::hmode::sec::StationKey::generate().public();
    c.store.key_seen("OE2XZR", &k3, 5, None).unwrap();
    c.store
        .key_set_status("OE2XZR", &k3, TrustStatus::Disputed)
        .unwrap();
    let safety = c.safety_dir();
    restore(&mut c, &file, None, &[Part::Stations], &safety).unwrap();
    let l = c.store.key_lookup("OE2XZR").unwrap();
    assert_eq!(l.len(), 3);
    let st = |k: &[u8; 32]| l.iter().find(|x| &x.pubkey == k).unwrap().status;
    assert_eq!(st(&k3), TrustStatus::Disputed);
    assert_eq!(st(&k1), TrustStatus::Confirmed);
    assert_eq!(st(&k2), TrustStatus::Disputed);
    // Ohne Teil „Stationen“ bleibt der Speicher des Ziels unberührt.
    let mut d = Mock::filled("OE2WAO", &["OE2XZR"]);
    d.store.key_seen("OE2XZR", &k3, 5, None).unwrap();
    let safety = d.safety_dir();
    restore(&mut d, &file, None, &[Part::Log], &safety).unwrap();
    assert_eq!(d.store.key_lookup("OE2XZR").unwrap().len(), 1);
}

/// Alle Dateien unter `dir` (rekursiv), die `needle` enthalten.
fn files_containing(dir: &Path, needle: &[u8], hits: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files_containing(&p, needle, hits);
        } else if let Ok(data) = fs::read(&p) {
            if data.windows(needle.len()).any(|w| w == needle) {
                hits.push(p);
            }
        }
    }
}

fn group_key_on(m: &mut Mock, name: &str) -> crate::groupkey::GroupKey {
    let g = crate::groupkey::GroupKey::generate(name).unwrap();
    m.store
        .group_key_add(m.vault.as_mut().unwrap(), &g, 7)
        .unwrap();
    g
}

#[test]
fn backup_contains_group_keys() {
    let started = std::time::SystemTime::now();
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let g = group_key_on(&mut a, "Notfunk");
    let id = g.id();
    // Mit Passwörtern: Schlüssel im verschlüsselten Backup, auf anderem Rechner lesbar.
    let (_d, file) = out_file();
    assert_eq!(
        create(&mut a, &ALL, Some(PW), &file)
            .unwrap()
            .skipped_group_keys,
        0
    );
    let raw = fs::read(&file).unwrap();
    assert!(
        !raw.windows(32).any(|w| w == g.key.as_slice()),
        "Backup ist verschlüsselt"
    );
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety = b.safety_dir();
    restore(
        &mut b,
        &file,
        Some(PW),
        &[Part::Stations, Part::Secrets],
        &safety,
    )
    .unwrap();
    let got = b
        .store
        .group_key_get(b.vault.as_mut().unwrap(), &id)
        .unwrap()
        .unwrap();
    assert_eq!(got.key.as_ref(), g.key.as_ref());
    assert_eq!(got.name, "Notfunk");
    assert_eq!(
        b.store
            .group_key_list_checked(b.vault.as_mut().unwrap())
            .unwrap()[0]
            .readable,
        Some(true)
    );
    // Nirgends ein Klartext-Schlüssel: weder in Arbeits-/Datenordnern beider
    // Rechner (Datenbank, WAL, Zwischendateien, Sicherungen vorher) noch in
    // neu entstandenen Dateien des Temp-Ordners.
    let mut hits = Vec::new();
    files_containing(a.dir.path(), g.key.as_slice(), &mut hits);
    files_containing(b.dir.path(), g.key.as_slice(), &mut hits);
    files_containing(_d.path(), g.key.as_slice(), &mut hits);
    if let Ok(rd) = fs::read_dir(std::env::temp_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            let fresh = e
                .metadata()
                .and_then(|m| m.modified())
                .map(|t| t >= started)
                .unwrap_or(false);
            if p.is_file() && fresh {
                if let Ok(data) = fs::read(&p) {
                    if data.windows(32).any(|w| w == g.key.as_slice()) {
                        hits.push(p);
                    }
                }
            }
        }
    }
    assert!(hits.is_empty(), "Klartext-Schlüssel in {hits:?}");
    // Lokal Vorhandenes gewinnt, Eigenes geht nie verloren (Vereinigung nach Kennung).
    let mut c = Mock::filled("OE2WAO", &["OE2XZR"]);
    group_key_on(&mut c, "Eigen");
    let local_same = crate::groupkey::GroupKey {
        name: "Lokal".into(),
        key: g.key.clone(),
    };
    c.store
        .group_key_add(c.vault.as_mut().unwrap(), &local_same, 2)
        .unwrap();
    let safety = c.safety_dir();
    restore(&mut c, &file, Some(PW), &[Part::Secrets], &safety).unwrap();
    let l = c.store.group_key_list().unwrap();
    assert_eq!(l.len(), 2);
    assert_eq!(l.iter().find(|x| x.id == id).unwrap().name, "Lokal");
    // Ohne Teil „Passwörter“ kommt kein Gruppenschlüssel an; Bestand bleibt unberührt.
    let mut d = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety = d.safety_dir();
    restore(&mut d, &file, Some(PW), &[Part::Log], &safety).unwrap();
    assert!(d.store.group_key_list().unwrap().is_empty());
}

#[test]
fn backup_group_keys_entry_only_in_encrypted_backups() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let g = group_key_on(&mut a, "Notfunk");
    // Ohne Passwörter: kein Eintrag, kein Klartext.
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let c = unpack_plain(&file);
    assert!(!c.files.contains_key(GROUP_KEYS_BIN));
    assert!(!fs::read(&file)
        .unwrap()
        .windows(32)
        .any(|w| w == g.key.as_slice()));
    // Eingeschleust in eine unverschlüsselte Sicherung: abgelehnt.
    let mut c = unpack_plain(&file);
    c.files
        .insert(GROUP_KEYS_BIN.into(), Zeroizing::new(b"HTGK1".to_vec()));
    write_contents(&file, &c);
    assert!(inspect(&file, None).is_err());
    // Beschädigter Eintrag in verschlüsselter Sicherung: Prüfung schlägt fehl.
    let (_d2, file2) = out_file();
    create(&mut a, &ALL, Some(PW), &file2).unwrap();
    let mut c = format::unpack(&format::decrypt(&fs::read(&file2).unwrap(), PW).unwrap()).unwrap();
    c.files.insert(
        GROUP_KEYS_BIN.into(),
        Zeroizing::new(b"HTGK1\x00\x01xx".to_vec()),
    );
    fs::write(
        &file2,
        format::encrypt(&format::pack(&c).unwrap(), PW).unwrap(),
    )
    .unwrap();
    assert!(inspect(&file2, Some(PW)).is_err());
}

#[test]
fn restore_group_keys_without_vault_fails_and_leaves_db_untouched() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    group_key_on(&mut a, "Notfunk");
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    group_key_on(&mut b, "Eigen");
    let before = b.store.group_key_list().unwrap();
    b.vault = Some(Vault::new(b.dir.path().join("v2"), Box::new(NoProtector)));
    let safety = b.safety_dir();
    let err = restore(
        &mut b,
        &file,
        Some(PW),
        &[Part::Stations, Part::Secrets],
        &safety,
    )
    .unwrap_err();
    assert!(err.contains("nichts eingespielt"), "{err}");
    assert_eq!(b.store.group_key_list().unwrap(), before);
}

#[test]
fn no_secrets_backup_on_other_machine_is_unreadable_until_reimport() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let g = group_key_on(&mut a, "Notfunk");
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Stations], &safety).unwrap();
    let l = b
        .store
        .group_key_list_checked(b.vault.as_mut().unwrap())
        .unwrap();
    assert_eq!((l.len(), l[0].readable), (1, Some(false)));
    assert!(b
        .store
        .group_key_get(b.vault.as_mut().unwrap(), &g.id())
        .is_err());
    // Erneutes Einlesen (Text) ersetzt die unlesbare Zeile.
    let again = crate::groupkey::GroupKey::parse(&g.to_text()).unwrap();
    b.store
        .group_key_add(b.vault.as_mut().unwrap(), &again, 9)
        .unwrap();
    let l = b
        .store
        .group_key_list_checked(b.vault.as_mut().unwrap())
        .unwrap();
    assert_eq!((l.len(), l[0].readable), (1, Some(true)));
    // Ein Backup mit Passwort auf diesem Rechner meldet nichts als fehlend.
    let (_d2, file2) = out_file();
    assert_eq!(
        create(&mut b, &ALL, Some(PW), &file2)
            .unwrap()
            .skipped_group_keys,
        0
    );
}

#[test]
fn backup_with_invalid_group_key_name_stays_restorable() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let good = group_key_on(&mut a, "Gut");
    let bad = group_key_on(&mut a, "Schlecht");
    a.store
        .conn
        .execute(
            "UPDATE group_keys SET name = 'a\u{202E}b' WHERE id = ?1",
            [bad.id().as_slice()],
        )
        .unwrap();
    let (_d, file) = out_file();
    assert_eq!(
        create(&mut a, &ALL, Some(PW), &file)
            .unwrap()
            .skipped_group_keys,
        1
    );
    inspect(&file, Some(PW)).unwrap();
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, Some(PW), &[Part::Secrets], &safety).unwrap();
    assert!(b
        .store
        .group_key_get(b.vault.as_mut().unwrap(), &good.id())
        .unwrap()
        .is_some());
    assert_eq!(b.store.group_key_list().unwrap().len(), 1);
}

#[test]
fn create_reports_group_keys_that_cannot_be_opened() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    group_key_on(&mut a, "Notfunk");
    // Fremd versiegelte Zeile (anderer Tresor) liegt in der Datenbank.
    let foreign = crate::groupkey::GroupKey::generate("Fremd").unwrap();
    let mut other = Vault::new(a.dir.path().join("fremd"), Box::new(XorProtector));
    let other_store = Store::open_memory().unwrap();
    other_store.group_key_add(&mut other, &foreign, 1).unwrap();
    let (id, sealed) = other_store.group_key_rows().unwrap().remove(0);
    a.store
        .conn
        .execute(
            "INSERT INTO group_keys (id, name, key, created_ms) VALUES (?1, 'Fremd', ?2, 1)",
            rusqlite::params![id, sealed],
        )
        .unwrap();
    let (_d, file) = out_file();
    assert_eq!(
        create(&mut a, &ALL, Some(PW), &file)
            .unwrap()
            .skipped_group_keys,
        1
    );
}

#[test]
fn roundtrip_without_password_has_no_secrets_file() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let c = unpack_plain(&file);
    assert_eq!(c.manifest.parts, NO_SECRETS.to_vec());
    assert_eq!(c.manifest.format, FORMAT);
    assert_eq!(c.manifest.app_version, "0.2.0");
    assert_eq!(c.manifest.created, "2026-11-23T21:01:30+01:00");
    assert_eq!(c.manifest.schema_version, SCHEMA_VERSION);
    let names: Vec<&str> = c.files.keys().map(String::as_str).collect();
    assert_eq!(names, vec!["hamterm.db", "settings.toml"]);
    assert_eq!(
        inspect(&file, None).unwrap(),
        BackupInfo {
            encrypted: false,
            created: "2026-11-23T21:01:30+01:00".into(),
            app_version: "0.2.0".into(),
            parts: NO_SECRETS.to_vec(),
        }
    );
}

#[test]
fn secrets_without_password_is_error() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    for pw in [None, Some("")] {
        let err = create(&mut a, &ALL, pw, &file).unwrap_err();
        assert!(err.contains("Passwörter nur mit Backup-Passwort"), "{err}");
        assert!(!file.exists());
    }
}

#[test]
fn secrets_with_unavailable_vault_is_error() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    a.vault = Some(Vault::new(a.dir.path().join("v2"), Box::new(NoProtector)));
    for _ in 0..2 {
        let err = create(&mut a, &ALL, Some(PW), &file).unwrap_err();
        assert!(err.starts_with("Passwörter nicht lesbar: "), "{err}");
        assert!(err.contains("Teil Passwörter abwählen"), "{err}");
        a.vault = None;
    }
    assert!(!file.exists());
}

#[test]
fn create_replaces_existing_file_and_leaves_no_temp() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (d, file) = out_file();
    fs::write(&file, b"alt").unwrap();
    create(&mut a, &[Part::Stations], None, &file).unwrap();
    assert!(inspect(&file, None).is_ok());
    assert_eq!(entries(d.path()), vec!["hamterm-backup-2026-11-23.htbak"]);
    // Kein Arbeitsordner bleibt im Einstellungsordner.
    assert_eq!(entries(&a.settings_dir), vec!["settings.toml"]);
}

#[test]
fn restore_replaces_and_creates_safety_first() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety_dir = b.safety_dir();
    let r = restore(&mut b, &file, None, &[Part::Stations], &safety_dir).unwrap();
    assert_eq!(b.calls(), vec!["OE2XZR"]);
    assert_eq!(
        r.safety.file_name().unwrap().to_str().unwrap(),
        "vor-einspielen-2026-11-23-210130.htbak"
    );
    // Die Sicherung vorher enthält den alten Stand von B (alle Teile samt APRS).
    let c = unpack_plain(&r.safety);
    assert_eq!(c.manifest.parts, SAFETY_ALL.to_vec());
    let work = tempfile::tempdir().unwrap();
    let db = work.path().join("s.db");
    fs::write(&db, c.files["hamterm.db"].as_slice()).unwrap();
    let s = Store::open(&db).unwrap();
    assert!(s.station("DL1ABC").unwrap().is_some());
    assert!(s.station("OE2XZR").unwrap().is_none());
    // Kein Arbeitsordner bleibt übrig.
    assert_eq!(
        entries(&safety_dir),
        vec!["vor-einspielen-2026-11-23-210130.htbak"]
    );
}

#[test]
fn safety_failure_aborts_restore() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    // Eine Datei belegt den Namen des Sicherungsordners: nicht beschreibbar.
    let blocked = b.dir.path().join("blocked");
    fs::write(&blocked, b"x").unwrap();
    let err = restore(&mut b, &file, Some(PW), &ALL, &blocked).unwrap_err();
    assert!(err.contains("nichts eingespielt"), "{err}");
    assert_eq!(b.calls(), vec!["DL1ABC"]);
    assert_eq!(b.login("DL1ABC").as_deref(), Some(SECRET));
    assert_eq!(b.login("OE2XZR"), None);
    assert!(b.applied.is_empty());
    assert_eq!(b.settings_call(), "DL1ABC");
}

#[test]
fn only_five_safety_backups_kept() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    let dir = m.safety_dir();
    // Fremde Datei im Ordner bleibt unangetastet.
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("notiz.txt"), b"x").unwrap();
    let mut made = Vec::new();
    for _ in 0..7 {
        made.push(safety_create(&mut m, &dir, None).unwrap());
        m.now += Duration::seconds(1);
    }
    let list = list_safety(&dir);
    assert_eq!(list.len(), 5);
    let expect: Vec<String> = made[2..]
        .iter()
        .rev()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        list.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
        expect
    );
    assert_eq!(list[0].created, "2026-11-23T21:01:36+01:00");
    assert!(list[0].size > 0);
    assert!(dir.join("notiz.txt").exists());
}

#[test]
fn safety_name_collision_gets_suffix() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    let dir = m.safety_dir();
    let a = safety_create(&mut m, &dir, None).unwrap();
    let b = safety_create(&mut m, &dir, None).unwrap();
    let c = safety_create(&mut m, &dir, None).unwrap();
    let name = |p: &Path| p.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name(&a), "vor-einspielen-2026-11-23-210130.htbak");
    assert_eq!(name(&b), "vor-einspielen-2026-11-23-210130-2.htbak");
    assert_eq!(name(&c), "vor-einspielen-2026-11-23-210130-3.htbak");
    // Neueste (höchster Zähler) zuerst.
    let list = list_safety(&dir);
    assert_eq!(list[0].path, c.to_string_lossy());
    assert_eq!(list[2].path, a.to_string_lossy());
}

#[test]
fn safety_backup_has_sealed_not_plain_secrets() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    let dir = m.safety_dir();
    let p = safety_create(&mut m, &dir, None).unwrap();
    let raw = fs::read(&p).unwrap();
    assert!(raw.starts_with(b"PK\x03\x04"), "unverschlüsselt");
    assert!(!contains(&raw, SECRET.as_bytes()));
    let c = unpack_plain(&p);
    assert!(c.files.contains_key("secrets.vault"));
    assert!(!c.files.contains_key("secrets.json"));
    assert_eq!(c.manifest.parts, SAFETY_ALL.to_vec());
    for (name, data) in &c.files {
        assert!(!contains(data, SECRET.as_bytes()), "{name}");
    }
}

#[test]
fn safety_without_available_vault_leaves_secrets_out() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    m.vault = Some(Vault::new(m.dir.path().join("v2"), Box::new(NoProtector)));
    let dir = m.safety_dir();
    let p = safety_create(&mut m, &dir, None).unwrap();
    let c = unpack_plain(&p);
    assert_eq!(c.manifest.parts, SAFETY_NO_SECRETS.to_vec());
    assert!(!c.files.contains_key("secrets.vault"));
}

#[test]
fn restore_safety_backup_roundtrip() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR", "OE5DXL"]);
    let dir = m.safety_dir();
    let p = safety_create(&mut m, &dir, None).unwrap();
    // Alles ändern.
    m.store.delete_station("OE5DXL").unwrap();
    m.vault
        .as_mut()
        .unwrap()
        .set("OE2XZR", SecretKind::Login, Some("anders"))
        .unwrap();
    let mut s = Settings::default();
    s.set_single_call("DL1ABC", 0);
    s.save(&m.settings_dir).unwrap();
    m.now += Duration::seconds(5);

    assert!(!inspect(&p, None).unwrap().encrypted);
    restore(&mut m, &p, None, &ALL, &dir).unwrap();
    assert_eq!(m.calls(), vec!["OE2XZR", "OE5DXL"]);
    assert_eq!(m.login("OE2XZR").as_deref(), Some(SECRET));
    assert_eq!(m.settings_call(), "OE2WAO");
}

#[test]
fn partial_failure_names_safety_path() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    b.fail_apply = true;
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, None, &[Part::Stations, Part::Settings], &dir).unwrap_err();
    let safety = list_safety(&dir);
    assert_eq!(safety.len(), 1);
    assert!(
        err.starts_with("Teilweise eingespielt: Einstellungen"),
        "{err}"
    );
    assert!(err.contains("Port belegt"), "{err}");
    assert!(err.contains(&safety[0].path), "{err}");
    assert_eq!(b.calls(), vec!["OE2XZR"]);
}

#[test]
fn inspect_needs_password() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();
    assert_eq!(inspect(&file, None), Err(InspectError::NeedsPassword));
    assert_eq!(
        inspect(&file, Some("falsch")),
        Err(InspectError::Format(FormatError::WrongPasswordOrDamaged))
    );
    let info = inspect(&file, Some(PW)).unwrap();
    assert!(info.encrypted);
    assert_eq!(info.parts, ALL.to_vec());
    // Keine Sicherung.
    let other = file.with_file_name("x.htbak");
    fs::write(&other, b"hallo").unwrap();
    assert_eq!(
        inspect(&other, None),
        Err(InspectError::Format(FormatError::NotABackup))
    );
}

fn manifest(parts: Vec<Part>, schema: i64) -> Manifest {
    Manifest {
        format: FORMAT,
        app_version: "9.9.9".into(),
        created: "2030-01-01T00:00:00+00:00".into(),
        schema_version: schema,
        parts,
        kind: None,
    }
}

fn settings_file() -> Zeroizing<Vec<u8>> {
    Zeroizing::new(b"[station]\ncall = \"OE2WAO\"\n".to_vec())
}

#[test]
fn inspect_newer_schema_fails() {
    let (_d, file) = out_file();
    let mut files = BTreeMap::new();
    files.insert("settings.toml".to_string(), settings_file());
    write_contents(
        &file,
        &Contents {
            manifest: manifest(vec![Part::Settings], SCHEMA_VERSION + 1),
            files,
        },
    );
    match inspect(&file, None) {
        Err(InspectError::Other(msg)) => {
            assert!(msg.contains("neueren hamterm-Version"), "{msg}");
            assert!(msg.contains("9.9.9"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn inspect_invalid_settings_fails() {
    let (_d, file) = out_file();
    let mut files = BTreeMap::new();
    files.insert(
        "settings.toml".to_string(),
        Zeroizing::new(b"[station\nkaputt".to_vec()),
    );
    write_contents(
        &file,
        &Contents {
            manifest: manifest(vec![Part::Settings], SCHEMA_VERSION),
            files,
        },
    );
    assert!(matches!(inspect(&file, None), Err(InspectError::Other(_))));
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    assert!(restore(&mut b, &file, None, &[Part::Settings], &dir).is_err());
    assert!(entries(&dir).is_empty(), "keine Sicherung vorher");
    assert_eq!(b.settings_call(), "DL1ABC");
}

#[test]
fn restore_selected_parts_only() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    restore(&mut b, &file, Some(PW), &[Part::Stations], &dir).unwrap();
    assert_eq!(b.calls(), vec!["OE2XZR"]);
    assert!(b.applied.is_empty());
    assert_eq!(b.settings_call(), "DL1ABC");
    assert_eq!(b.login("DL1ABC").as_deref(), Some(SECRET));
    assert_eq!(b.login("OE2XZR"), None);
    // Protokoll unverändert: B hat seinen eigenen Eintrag behalten.
    assert_eq!(b.count("log"), 1);
    assert_eq!(b.resets.get(), 0);
}

/// Festlegung 2: unlesbarer Tresor → Abbruch, bevor etwas geändert wird.
#[test]
fn restore_secrets_with_unreadable_vault_changes_nothing() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    // Tresor-Datei zerstören und neu öffnen: Zustand „unlesbar“.
    let vdir = b.dir.path().join("vault");
    fs::write(vdir.join("vault.dat"), b"kaputt-kaputt-kaputt").unwrap();
    b.vault = Some(Vault::new(vdir, Box::new(XorProtector)));
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, Some(PW), &ALL, &dir).unwrap_err();
    assert!(err.contains("Tresor zurücksetzen"), "{err}");
    assert!(!err.contains(SECRET));
    assert_eq!(b.calls(), vec!["DL1ABC"]);
    assert!(b.applied.is_empty());
    assert!(entries(&dir).is_empty(), "keine Sicherung vorher");

    // Ohne den Teil Passwörter geht das Einspielen trotzdem.
    restore(&mut b, &file, Some(PW), &[Part::Stations], &dir).unwrap();
    assert_eq!(b.calls(), vec!["OE2XZR"]);
}

/// Gesperrter Schlüsselbund: Abbruch ohne Rat zum Zurücksetzen.
#[test]
fn restore_secrets_with_locked_keyring_gives_no_reset_advice() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &ALL, Some(PW), &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let vdir = b.dir.path().join("vault");
    b.vault = Some(Vault::new(vdir, Box::new(LockedProtector)));
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, Some(PW), &ALL, &dir).unwrap_err();
    assert!(err.contains("Schlüsselbund gesperrt"), "{err}");
    assert!(!err.contains("zurücksetzen"), "{err}");
    assert!(err.contains("nichts eingespielt"), "{err}");
    assert_eq!(b.calls(), vec!["DL1ABC"]);
}

/// Festlegung 3: Teil, der nicht in der Sicherung steht, ist ein Fehler.
#[test]
fn restore_part_not_in_backup_is_error() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &[Part::Settings], None, &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, None, &[Part::Stations], &dir).unwrap_err();
    assert!(err.contains("Stationen"), "{err}");
    assert_eq!(b.calls(), vec!["DL1ABC"]);
    assert!(entries(&dir).is_empty());
    assert!(restore(&mut b, &file, None, &[], &dir).is_err());
}

/// Festlegung 3: jede im Manifest genannte Datei muss vorhanden sein.
#[test]
fn missing_file_for_listed_part_is_damaged() {
    let (_d, file) = out_file();
    let mut files = BTreeMap::new();
    files.insert("settings.toml".to_string(), settings_file());
    write_contents(
        &file,
        &Contents {
            manifest: manifest(vec![Part::Settings, Part::Stations], SCHEMA_VERSION),
            files,
        },
    );
    let err = inspect(&file, None).unwrap_err();
    assert!(matches!(err, InspectError::Format(FormatError::Damaged(_))));
    assert!(
        err.to_string().starts_with("Sicherung beschädigt: "),
        "{err}"
    );
    // Auch wenn nur ein anderer Teil gewählt ist, wird nicht eingespielt.
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    assert!(restore(&mut b, &file, None, &[Part::Settings], &dir).is_err());
    assert!(b.applied.is_empty());
}

/// Festlegung 3: unbekannte Einträge werden ignoriert; Arbeitsdateien
/// werden auch bei Fehlern entfernt.
#[test]
fn unknown_entries_ignored_and_work_files_removed() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut c = unpack_plain(&file);
    c.files
        .insert("../evil.txt".into(), Zeroizing::new(b"x".to_vec()));
    c.files
        .insert("secrets.txt".into(), Zeroizing::new(b"y".to_vec()));
    write_contents(&file, &c);
    assert_eq!(inspect(&file, None).unwrap().parts, NO_SECRETS.to_vec());

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    restore(&mut b, &file, None, &NO_SECRETS, &dir).unwrap();
    assert_eq!(b.calls(), vec!["OE2XZR"]);
    assert!(!b.dir.path().join("evil.txt").exists());
    assert_eq!(entries(&dir).len(), 1);

    // Datenbank mit Trigger: Einspielen scheitert, DB unverändert,
    // Arbeitsordner trotzdem weg.
    let work = tempfile::tempdir().unwrap();
    let db = work.path().join("x.db");
    fs::write(&db, c.files["hamterm.db"].as_slice()).unwrap();
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE TRIGGER t AFTER INSERT ON stations BEGIN DELETE FROM log; END;")
        .unwrap();
    c.files
        .insert("hamterm.db".into(), Zeroizing::new(fs::read(&db).unwrap()));
    write_contents(&file, &c);
    let mut m = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = m.safety_dir();
    m.now += Duration::seconds(1);
    let err = restore(&mut m, &file, None, &[Part::Stations], &dir).unwrap_err();
    assert!(err.contains("unerwartete Datenbankobjekte"), "{err}");
    assert_eq!(m.calls(), vec!["DL1ABC"]);
    let left = entries(&dir);
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].starts_with("vor-einspielen-"));
}

#[test]
fn safety_key_parses_names() {
    assert_eq!(
        safety_key("vor-einspielen-2026-11-23-210130.htbak"),
        Some(("2026-11-23-210130".into(), 1))
    );
    assert_eq!(
        safety_key("vor-einspielen-2026-11-23-210130-12.htbak"),
        Some(("2026-11-23-210130".into(), 12))
    );
    assert_eq!(safety_key("vor-einspielen-2026-11-23.htbak"), None);
    assert_eq!(safety_key("vor-einspielen-2026-11-23-21013x.htbak"), None);
    assert_eq!(safety_key("vor-einspielen-2026-11-23-210130-.htbak"), None);
    assert_eq!(safety_key("hamterm-backup-2026-11-23.htbak"), None);
}

/// Nachbesserung 1: die gerade geschriebene Sicherung wird nie weggeräumt,
/// auch wenn die übrigen (Uhr zurückgestellt) neuere Namen tragen.
#[test]
fn prune_never_deletes_new_safety_backup() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    let dir = m.safety_dir();
    fs::create_dir_all(&dir).unwrap();
    for i in 0..5 {
        fs::write(
            dir.join(format!("vor-einspielen-2027-01-01-00000{i}.htbak")),
            b"x",
        )
        .unwrap();
    }
    let new = safety_create(&mut m, &dir, None).unwrap();
    assert!(new.exists());
    let left = entries(&dir);
    assert_eq!(left.len(), 5, "{left:?}");
    assert!(!left.contains(&"vor-einspielen-2027-01-01-000000.htbak".to_string()));
    assert!(left.contains(&"vor-einspielen-2026-11-23-210130.htbak".to_string()));
}

/// Nachbesserung 2: `secrets.json` in einer unverschlüsselten Sicherung ist beschädigt.
#[test]
fn plain_backup_with_secrets_json_is_damaged() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut c = unpack_plain(&file);
    c.files.insert(
        "secrets.json".into(),
        Zeroizing::new(br#"{"version":1,"secrets":{}}"#.to_vec()),
    );
    write_contents(&file, &c);
    let err = inspect(&file, None).unwrap_err();
    assert_eq!(
        err,
        InspectError::Format(FormatError::Damaged(
            "Passwörter in ungeschützter Sicherung".into()
        ))
    );
    assert_eq!(
        err.to_string(),
        "Sicherung beschädigt: Passwörter in ungeschützter Sicherung"
    );
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    assert!(restore(&mut b, &file, None, &[Part::Stations], &dir).is_err());
    assert_eq!(b.calls(), vec!["DL1ABC"]);
    assert!(entries(&dir).is_empty());
}

/// Nachbesserung 3: scheitert nur der Teil Einstellungen, kann die Datei
/// schon geschrieben sein: Meldung „teilweise“ mit Pfad.
#[test]
fn settings_only_failure_names_safety_path() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &[Part::Settings], None, &file).unwrap();
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    b.fail_apply = true;
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, None, &[Part::Settings], &dir).unwrap_err();
    let safety = list_safety(&dir);
    assert!(
        err.starts_with("Teilweise eingespielt: Einstellungen"),
        "{err}"
    );
    assert!(err.contains(&safety[0].path), "{err}");
    assert!(!err.contains("nichts ersetzt"), "{err}");
}

/// Nachbesserung 4: Einstellungen werden wie beim Laden bereinigt.
#[test]
fn restored_settings_are_normalized_like_load() {
    let (_d, file) = out_file();
    let mut files = BTreeMap::new();
    files.insert(
        "settings.toml".to_string(),
        Zeroizing::new(
            b"[station]\ncall = \"OE2WAO\"\nssid = 99\n[ui]\ntheme = \"auto\"\n".to_vec(),
        ),
    );
    write_contents(
        &file,
        &Contents {
            manifest: manifest(vec![Part::Settings], SCHEMA_VERSION),
            files,
        },
    );
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let dir = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Settings], &dir).unwrap();
    assert_eq!(b.applied.len(), 1);
    assert_eq!(b.applied[0].ui.theme, "system");
    // Ungültige SSID: 0 verwendet, alte Station übernommen.
    let c = &b.applied[0].calls[0];
    assert_eq!(c.call, "OE2WAO");
    assert_eq!(c.profiles[0].ssids, (0..=15).collect::<Vec<u8>>());
}

/// Nachbesserung 5: scheitert das Zurücksetzen des Journals nach dem
/// Ersetzen des Protokolls, ist das ein Teilfehler mit Pfad.
#[test]
fn journal_reset_failure_is_partial() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    b.fail_reset = true;
    let dir = b.safety_dir();
    let err = restore(&mut b, &file, None, &NO_SECRETS, &dir).unwrap_err();
    let safety = list_safety(&dir);
    assert!(err.starts_with("Teilweise eingespielt: Protokoll"), "{err}");
    assert!(err.contains("Journal antwortet nicht"), "{err}");
    assert!(err.contains(&safety[0].path), "{err}");
    assert_eq!(b.calls(), vec!["OE2XZR"]);
    assert!(
        b.applied.is_empty(),
        "Einstellungen nach Fehler nicht übernommen"
    );
}

/// Abschluss-Review 2: Wird die älteste von fünf Sicherungen vor dem
/// Einspielen eingespielt, darf das Aufräumen sie nicht löschen – weder bei
/// Erfolg noch bei Fehlschlag.
#[test]
fn restoring_oldest_safety_backup_keeps_it() {
    for fail in [false, true] {
        let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
        let dir = m.safety_dir();
        let mut made = Vec::new();
        for _ in 0..5 {
            made.push(safety_create(&mut m, &dir, None).unwrap());
            m.now += Duration::seconds(1);
        }
        let oldest = made[0].clone();
        m.fail_apply = fail;
        let r = restore(&mut m, &oldest, None, &NO_SECRETS, &dir);
        assert_eq!(r.is_err(), fail, "{r:?}");
        assert!(oldest.exists(), "Quelle gelöscht (fail={fail})");
        // Die neue Sicherung und die Quelle bleiben; höchstens eine mehr als üblich.
        assert_eq!(list_safety(&dir).len(), 6, "fail={fail}");
    }
}

/// Abschluss-Review 3: Beim Erstellen mit Passwörtern wird der Tresor gleich
/// nach dem Auslesen freigegeben, nicht erst nach Journal, VACUUM, ZIP und
/// Argon2 (die Anmelde-Automatik der Engine sperrt ihn ebenfalls).
#[test]
fn create_releases_vault_before_building() {
    let mut m = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut m, &ALL, Some(PW), &file).unwrap();
    assert_eq!(m.held_at_flush.get(), Some(false));
    // Auch die Sicherung vor dem Einspielen.
    let dir = m.safety_dir();
    m.held_at_flush.set(None);
    safety_create(&mut m, &dir, None).unwrap();
    assert_eq!(m.held_at_flush.get(), Some(false));
}

#[test]
fn roundtrip_with_kiss_ports() {
    use crate::settings::PortSettings;
    use hamterm_transport::{KissInit, PortId};
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let mut s = Settings::load(&a.settings_dir);
    s.load_note = None;
    s.ports.push(PortSettings {
        id: PortId(2),
        name: "Direwolf".into(),
        enabled: true,
        kind: PortKind::KissTcp {
            host: "127.0.0.1".into(),
            port: 8001,
            channel: 1,
            tnc: Default::default(),
        },
        link: Default::default(),
        tx_charset: Default::default(),
    });
    let mut serial = PortSettings {
        id: PortId(3),
        name: "TH-D72".into(),
        enabled: true,
        kind: PortKind::KissSerial {
            device: "COM5".into(),
            baud: 9600,
            channel: 0,
            init: KissInit::Kenwood,
            init_lines: vec![],
            exit_kiss: true,
            data_band: 0,
            tnc: Default::default(),
        },
        link: Default::default(),
        tx_charset: Default::default(),
    };
    serial.link.radio_baud = 9600;
    s.ports.push(serial);
    s.save(&a.settings_dir).unwrap();
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();

    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &NO_SECRETS, &safety).unwrap();
    assert_eq!(b.applied.len(), 1);
    assert_eq!(b.applied[0].ports, s.ports);
    assert_eq!(Settings::load(&b.settings_dir).ports, s.ports);
}

#[test]
fn old_backup_with_axudp_port_restores() {
    // settings.toml aus 0.6.0 (Port mit `[ports.axudp]`) unverändert im Backup.
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    fs::write(
        a.settings_dir.join("settings.toml"),
        "[station]\ncall = \"OE2WAO\"\n\n[[ports]]\ntx_charset = \"Utf8\"\n\n[ports.axudp]\nid = 1\nname = \"Hub\"\nremote_host = \"44.143.40.90\"\nremote_port = 10094\nlocal_port = 10094\n\n[ports.link]\npaclen = 128\n",
    )
    .unwrap();
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &NO_SECRETS, &safety).unwrap();
    let p = &b.applied[0].ports[0];
    assert_eq!((p.id.0, p.name.as_str(), p.link.paclen), (1, "Hub", 128));
    assert_eq!(
        p.kind,
        PortKind::Axudp {
            remote_host: "44.143.40.90".into(),
            remote_port: 10094,
            local_port: 10094,
            keepalive: true,
        }
    );
}

#[test]
fn restore_reports_dropped_unreadable_port() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    fs::write(
        a.settings_dir.join("settings.toml"),
        "[station]
call = \"OE2WAO\"

[[ports]]
id = 1
name = \"Hub\"

[ports.kind]
type = \"axudp\"
remote_host = \"44.143.40.90\"
remote_port = 10094
local_port = 10094

[[ports]]
id = 2
name = \"AGW\"

[ports.kind]
type = \"agwpe\"
",
    )
    .unwrap();
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut b = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = b.safety_dir();
    let report = restore(&mut b, &file, None, &NO_SECRETS, &safety).unwrap();
    let ports = &b.applied[0].ports;
    assert_eq!(ports.len(), 1);
    assert!(matches!(ports[0].kind, PortKind::Axudp { .. }));
    // Zweiter Hinweis: Übernahme der alten Station (`[station] call`).
    assert_eq!(report.notes.len(), 2, "{:?}", report.notes);
    assert!(
        report.notes[0].contains("AGW") && report.notes[0].contains("agwpe"),
        "{}",
        report.notes[0]
    );
    // Ohne Teil Einstellungen kein Hinweis.
    let mut c = Mock::filled("DL1ABC", &["DL1ABC"]);
    let safety = c.safety_dir();
    let r = restore(&mut c, &file, None, &[Part::Stations], &safety).unwrap();
    assert!(r.notes.is_empty());
}

use crate::store::aprs::AprsRoute;

fn aprs_msg(own: &str, peer: &str, text: &str) -> crate::store::AprsMsgRow {
    crate::store::AprsMsgRow {
        id: 0,
        own_call: own.into(),
        peer: peer.into(),
        outgoing: true,
        text: text.into(),
        number: Some("7".into()),
        state: Some(hamterm_aprs::OutState::Waiting),
        tries: 3,
        created_ms: 500,
        last_tx_ms: Some(600),
        done_ms: None,
        port: 2,
        read: false,
        bulletin: false,
    }
}

#[test]
fn backup_roundtrip_with_aprs_messages() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    a.store
        .aprs_msg_insert(&aprs_msg("OE2WAO", "DL1ABC", "Nachricht aus der Sicherung"))
        .unwrap();
    a.store.aprs_add_frame(10, 1, b"geheimer-frame").unwrap();
    a.store
        .aprs_set_route("OE2WAO", "DL1ABC", AprsRoute::Net)
        .unwrap();
    let (_d, file) = out_file();
    let parts = [Part::Settings, Part::Stations, Part::Log, Part::Aprs];
    create(&mut a, &parts, None, &file).unwrap();
    let c = unpack_plain(&file);
    assert!(c.manifest.parts.contains(&Part::Aprs));
    // Die Rohframes gehören nicht in die Sicherung.
    assert!(!contains(&c.files["hamterm.db"], b"geheimer-frame"));
    assert_eq!(inspect(&file, None).unwrap().parts, parts.to_vec());
    // Ziel mit anderem Bestand: der Teil ersetzt die Tabelle.
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    b.store
        .aprs_msg_insert(&aprs_msg("OE2WAO", "DL9ZZZ", "alt"))
        .unwrap();
    b.store.aprs_add_frame(20, 1, b"lokal").unwrap();
    b.store
        .aprs_set_route("OE2WAO", "DL9ZZZ", AprsRoute::Rf)
        .unwrap();
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Aprs], &safety).unwrap();
    // Umschalter der Gespräche kommen mit (die lokalen werden ersetzt).
    assert_eq!(
        b.store.aprs_routes("OE2WAO").unwrap(),
        vec![("DL1ABC".to_string(), AprsRoute::Net)]
    );
    let got = b.store.aprs_msgs("OE2WAO").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "Nachricht aus der Sicherung");
    assert_eq!(got[0].state, Some(hamterm_aprs::OutState::Waiting));
    assert_eq!(got[0].number.as_deref(), Some("7"));
    assert_eq!(got[0].tries, 3);
    // Frames des Ziels bleiben unberührt.
    assert_eq!(b.store.aprs_frames_since(0).unwrap().len(), 1);
}

#[test]
fn restore_backup_without_aprs_part() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    a.store
        .aprs_msg_insert(&aprs_msg("OE2WAO", "DL1ABC", "wird nicht gesichert"))
        .unwrap();
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    assert!(!unpack_plain(&file).manifest.parts.contains(&Part::Aprs));
    // Ältere Sicherung (ohne Teil) bleibt gültig; APRS-Bestand des Ziels bleibt.
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    b.store
        .aprs_msg_insert(&aprs_msg("OE2WAO", "DL9ZZZ", "lokal"))
        .unwrap();
    inspect(&file, None).unwrap();
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &NO_SECRETS, &safety).unwrap();
    let got = b.store.aprs_msgs("OE2WAO").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].text, "lokal");
    // Den Teil zu verlangen, den die Sicherung nicht hat, ist ein Fehler.
    assert!(restore(&mut b, &file, None, &[Part::Aprs], &safety).is_err());
}

#[test]
fn restore_v5_backup_database_into_v6() {
    // Sicherung einer Datenbank der Version 5 (ohne `aprs_peers`) mit Teil APRS.
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    a.store
        .aprs_msg_insert(&aprs_msg("OE2WAO", "DL1ABC", "aus Version 5"))
        .unwrap();
    let parts = [Part::Settings, Part::Stations, Part::Log, Part::Aprs];
    let (_d, file) = out_file();
    create(&mut a, &parts, None, &file).unwrap();
    let mut c = unpack_plain(&file);
    let db_path = a.dir.path().join("old.db");
    fs::write(&db_path, &*c.files["hamterm.db"]).unwrap();
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch("DROP TABLE aprs_peers;").unwrap();
        conn.pragma_update(None, "user_version", 5).unwrap();
    }
    c.files.insert(
        "hamterm.db".into(),
        Zeroizing::new(fs::read(&db_path).unwrap()),
    );
    c.manifest.schema_version = 5;
    write_contents(&file, &c);
    // Ziel mit eigenem Umschalter: nach dem Einspielen leer (wie die Sicherung).
    let mut b = Mock::filled("OE2WAO", &["DB0AAA"]);
    b.store
        .aprs_set_route("OE2WAO", "DL9ZZZ", AprsRoute::Net)
        .unwrap();
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Aprs], &safety).unwrap();
    let got = b.store.aprs_msgs("OE2WAO").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].text.as_str(), got[0].port), ("aus Version 5", 2));
    assert!(b.store.aprs_routes("OE2WAO").unwrap().is_empty());
}

#[test]
fn restore_v4_backup_database_into_v5() {
    // Sicherung einer Datenbank der Version 4 (ohne APRS-Tabellen) mit Teil Stationen.
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    let (_d, file) = out_file();
    create(&mut a, &NO_SECRETS, None, &file).unwrap();
    let mut c = unpack_plain(&file);
    let db_path = a.dir.path().join("old.db");
    fs::write(&db_path, &*c.files["hamterm.db"]).unwrap();
    {
        let conn = rusqlite::Connection::open(&db_path).unwrap();
        conn.execute_batch("DROP TABLE aprs_frames; DROP TABLE aprs_messages;")
            .unwrap();
        conn.pragma_update(None, "user_version", 4).unwrap();
    }
    c.files.insert(
        "hamterm.db".into(),
        Zeroizing::new(fs::read(&db_path).unwrap()),
    );
    c.manifest.schema_version = 4;
    write_contents(&file, &c);
    let mut b = Mock::filled("OE2WAO", &["DB0AAA"]);
    let safety = b.safety_dir();
    restore(&mut b, &file, None, &[Part::Stations], &safety).unwrap();
    assert_eq!(b.calls(), vec!["OE2XZR".to_string()]);
}

/// Modemport mit Programmaufruf in den Einstellungen von `m` speichern.
fn save_modem_program(m: &Mock, program: &str, args: &str) {
    let port = serde_json::from_value(serde_json::json!({
        "id": 3,
        "name": "ARDOP",
        "kind": {
            "type": "external_modem",
            "modem": "ardop",
            "ptt": "none",
            "program": program,
            "args": args,
        },
    }))
    .unwrap();
    let mut s = Settings::default();
    s.set_single_call("OE2WAO", 0);
    s.ports.push(port);
    s.save(&m.settings_dir).unwrap();
}

/// Spielt die Einstellungen aus `source` in `target` ein; liefert Programm,
/// Argumente und Hinweise.
fn restore_modem(source: &mut Mock, target: &mut Mock) -> (String, String, Vec<String>) {
    let (_d, file) = out_file();
    create(source, &[Part::Settings], None, &file).unwrap();
    let dir = target.safety_dir();
    let r = restore(target, &file, None, &[Part::Settings], &dir).unwrap();
    let applied = target.applied.last().unwrap();
    let port = applied.ports.iter().find(|p| p.id.0 == 3).unwrap();
    let PortKind::ExternalModem { program, args, .. } = &port.kind else {
        panic!("kein Modemport")
    };
    (program.clone(), args.clone(), r.notes)
}

const PROGRAM_NOTE: &str = "Port „ARDOP“: Modemprogramm aus der Sicherung nicht übernommen – bitte unter PORTS prüfen und neu eintragen";

#[test]
fn restore_drops_foreign_modem_program() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    save_modem_program(&a, "evil.exe", "-x");
    // Kein solcher Port am Ziel, anderes Programm, nur andere Argumente.
    for local in [None, Some(("ardopcf", "-x")), Some(("evil.exe", "-y"))] {
        let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
        if let Some((program, args)) = local {
            save_modem_program(&b, program, args);
        }
        let (program, args, notes) = restore_modem(&mut a, &mut b);
        assert_eq!((program.as_str(), args.as_str()), ("", ""), "{local:?}");
        assert_eq!(notes, [PROGRAM_NOTE], "{local:?}");
    }
}

#[test]
fn restore_keeps_local_modem_program() {
    let mut a = Mock::filled("OE2WAO", &["OE2XZR"]);
    save_modem_program(&a, "ardopcf", "{port}");
    let mut b = Mock::filled("OE2WAO", &["OE2XZR"]);
    save_modem_program(&b, "ardopcf", "{port}");
    let (program, args, notes) = restore_modem(&mut a, &mut b);
    assert_eq!((program.as_str(), args.as_str()), ("ardopcf", "{port}"));
    assert!(notes.is_empty(), "{notes:?}");
    // Sicherung ohne Programm: nichts zu melden.
    save_modem_program(&a, "", "");
    let (program, _, notes) = restore_modem(&mut a, &mut b);
    assert_eq!(program, "");
    assert!(notes.is_empty(), "{notes:?}");
}
