//! Backup erstellen und Sicherung vor dem Einspielen.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::format::{self, Contents, Manifest, Part, FORMAT};
use super::leftovers::{BACKUP_TMP_EXT, BACKUP_TMP_PREFIX};
use super::{
    is_db_part, normalize_parts, prune, station_key_name, unique_suffix, Target, WorkDir, DB_FILE,
    GROUP_KEYS_BIN, SAFETY_EXT, SAFETY_KEEP, SAFETY_PREFIX, SECRETS_JSON, SECRETS_VAULT,
    SETTINGS_FILE,
};
use crate::settings::{Settings, FILE_NAME as SETTINGS_FILE_NAME};
use crate::store::SCHEMA_VERSION;

const MSG_NO_PASSWORD: &str = "Passwörter nur mit Backup-Passwort";

/// Wie die Passwörter abgelegt werden.
enum Secrets {
    /// `secrets.json` (nur in verschlüsselten Backups).
    Json(Zeroizing<String>, Zeroizing<Vec<u8>>),
    /// `secrets.vault`, mit dem lokalen Tresor-Schlüssel versiegelt.
    Sealed(Vec<u8>),
}

/// Ergebnis von [`create`].
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct CreateReport {
    /// Gruppenschlüssel, die dieser Tresor nicht öffnen konnte und die darum
    /// nicht im Backup stehen.
    pub skipped_group_keys: usize,
    /// Hinweise, z. B. Rufzeichen ohne Stationsschlüssel.
    pub notes: Vec<String>,
}

/// Erstellt ein Backup der `parts` nach `dest` (vorhandene Datei wird ersetzt).
pub fn create(
    t: &mut dyn Target,
    parts: &[Part],
    password: Option<&str>,
    dest: &Path,
) -> Result<CreateReport, String> {
    let parts = normalize_parts(parts);
    if parts.is_empty() {
        return Err("Keine Teile gewählt".into());
    }
    let password = password.filter(|p| !p.is_empty());
    let mut notes = Vec::new();
    let station_keys = if parts.contains(&Part::StationKey) {
        let keys = station_key_files(t);
        t.release_vault();
        let (keys, key_notes) = keys?;
        notes = key_notes;
        keys
    } else {
        BTreeMap::new()
    };
    let mut skipped_group_keys = 0;
    let secrets = if parts.contains(&Part::Secrets) {
        if password.is_none() {
            return Err(MSG_NO_PASSWORD.into());
        }
        let json = export_secrets(t);
        // Gruppenschlüssel: erst die versiegelten Zeilen holen (Speicher), dann mit
        // dem Tresor öffnen; der Klartext bleibt im Arbeitsspeicher.
        let rows = t.store().and_then(|s| s.group_key_sealed_rows());
        let bin = match (&json, rows) {
            (Ok(_), Ok(rows)) => match t.vault() {
                Some(v) => crate::store::groupkeys::export_bin(&rows, v),
                None => Err("kein Tresor".to_string()),
            },
            (_, Err(e)) => Err(e),
            (Err(_), _) => Ok((Zeroizing::new(Vec::new()), 0)),
        };
        // Tresor vor Journal, Momentaufnahme, ZIP und Argon2 freigeben.
        t.release_vault();
        let json = json.map_err(|e| {
            format!("Passwörter nicht lesbar: {e} – Teil Passwörter abwählen oder Tresor prüfen")
        })?;
        let (bin, skipped) = bin.map_err(|e| format!("Gruppenschlüssel nicht sicherbar: {e}"))?;
        skipped_group_keys = skipped;
        Some(Secrets::Json(json, bin))
    } else {
        None
    };
    // Momentaufnahme im privaten Einstellungsordner, nicht im Zielordner.
    let work_parent = t.settings_dir().to_path_buf();
    let zip = build(t, &parts, secrets, station_keys, &work_parent)?;
    let out = match password {
        Some(pw) => Zeroizing::new(format::encrypt(&zip, pw)?),
        None => zip,
    };
    write_atomic(dest, &out)?;
    Ok(CreateReport {
        skipped_group_keys,
        notes,
    })
}

/// Sicherung vor dem Einspielen: alle Teile, unverschlüsselt, Passwörter als
/// `secrets.vault`. Danach bleiben nur die neuesten fünf erhalten; `protect`
/// (die Quelle eines laufenden Einspielens) wird dabei nie gelöscht.
pub fn safety_create(
    t: &mut dyn Target,
    dir: &Path,
    protect: Option<&Path>,
) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("Sicherungsordner nicht anlegbar: {e}"))?;
    let mut parts = vec![Part::Settings, Part::Stations, Part::Log, Part::Aprs];
    // Ohne nutzbaren (oder ohne lesbaren) Tresor gibt es keine Passwörter,
    // die geschützt werden müssten; soll der Teil Passwörter eingespielt
    // werden, hat `restore` die Lesbarkeit vorher geprüft.
    let secrets = match export_secrets(t) {
        Ok(json) => {
            let vault = t.vault().expect("Tresor vorhanden");
            let sealed = vault.seal_local(json.as_bytes());
            t.release_vault();
            let sealed = sealed.map_err(|e| format!("Passwörter nicht versiegelbar: {e}"))?;
            parts.push(Part::Secrets);
            Some(Secrets::Sealed(sealed))
        }
        Err(_) => None,
    };
    // Tresor vor Journal, Momentaufnahme und ZIP freigeben.
    t.release_vault();
    let zip = build(t, &parts, secrets, BTreeMap::new(), dir)?;
    let base = format!("{SAFETY_PREFIX}{}", t.now().format("%Y-%m-%d-%H%M%S"));
    let mut path = dir.join(format!("{base}{SAFETY_EXT}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}-{n}{SAFETY_EXT}"));
        n += 1;
    }
    write_atomic(&path, &zip)?;
    prune(dir, SAFETY_KEEP, &path, protect);
    Ok(path)
}

/// Schlüsseldateien (ohne Passwort) aller eingetragenen Rufzeichen, nach
/// Dateiname im ZIP. Ein Rufzeichen ohne Schlüssel wird mit Hinweis
/// übersprungen; ist gar keiner da, ist das ein Fehler.
fn station_key_files(t: &mut dyn Target) -> Result<KeyFiles, String> {
    const ABWAEHLEN: &str = "Teil Stationsschlüssel abwählen";
    let text = settings_bytes(t.settings_dir())?;
    let (settings, _) = Settings::from_toml(&String::from_utf8_lossy(&text))
        .map_err(|e| format!("Einstellungen nicht lesbar: {e}"))?;
    let calls: Vec<String> = settings
        .calls
        .iter()
        .map(|c| c.call.trim().to_uppercase())
        .filter(|c| !c.is_empty())
        .collect();
    if calls.is_empty() {
        return Err(format!("Noch kein Rufzeichen eingetragen – {ABWAEHLEN}"));
    }
    let vault = t.vault().filter(|v| v.available()).ok_or_else(|| {
        format!("Passwortspeicher auf diesem System nicht verfügbar – {ABWAEHLEN}")
    })?;
    let mut files = BTreeMap::new();
    let mut notes = Vec::new();
    for call in calls {
        match crate::keys::station_key(vault, &call)? {
            Some(key) => {
                files.insert(
                    station_key_name(&call),
                    crate::keys::export_plain(&key, &call)?,
                );
            }
            None => notes.push(format!(
                "Kein Stationsschlüssel für {call} – nicht gesichert"
            )),
        }
    }
    if files.is_empty() {
        return Err(format!(
            "Noch kein Stationsschlüssel vorhanden – {ABWAEHLEN}"
        ));
    }
    Ok((files, notes))
}

/// Schlüsseldateien nach ZIP-Name und Hinweise.
type KeyFiles = (BTreeMap<String, Zeroizing<Vec<u8>>>, Vec<String>);

/// Alle Passwörter als JSON; Fehler ohne Tresor oder bei nicht nutzbarem Tresor.
fn export_secrets(t: &mut dyn Target) -> Result<Zeroizing<String>, String> {
    let vault = t
        .vault()
        .filter(|v| v.available())
        .ok_or_else(|| "Passwortspeicher auf diesem System nicht verfügbar".to_string())?;
    vault.export_all()
}

fn dest_dir(dest: &Path) -> PathBuf {
    match dest.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// Packt die Teile zu einem ZIP; die Datenbank-Momentaufnahme entsteht in
/// einem privaten Arbeitsordner unter `work_parent`.
fn build(
    t: &mut dyn Target,
    parts: &[Part],
    secrets: Option<Secrets>,
    station_keys: BTreeMap<String, Zeroizing<Vec<u8>>>,
    work_parent: &Path,
) -> Result<Zeroizing<Vec<u8>>, String> {
    let mut files: BTreeMap<String, Zeroizing<Vec<u8>>> = BTreeMap::new();
    if parts.contains(&Part::Settings) {
        files.insert(SETTINGS_FILE.into(), settings_bytes(t.settings_dir())?);
    }
    let mut schema_version = SCHEMA_VERSION;
    let db_parts: Vec<Part> = parts.iter().copied().filter(is_db_part).collect();
    if !db_parts.is_empty() {
        t.flush_journal()?;
        let store = t.store()?;
        schema_version = store.schema_version()?;
        let work = WorkDir::create(work_parent)?;
        let snap = work.path().join(DB_FILE);
        store.snapshot_to(&snap, &db_parts)?;
        let data = std::fs::read(&snap).map_err(|e| format!("Momentaufnahme nicht lesbar: {e}"))?;
        files.insert(DB_FILE.into(), Zeroizing::new(data));
    }
    match secrets {
        Some(Secrets::Json(json, group_keys)) => {
            files.insert(
                SECRETS_JSON.into(),
                Zeroizing::new(json.as_bytes().to_vec()),
            );
            if !group_keys.is_empty() {
                files.insert(GROUP_KEYS_BIN.into(), group_keys);
            }
        }
        Some(Secrets::Sealed(data)) => {
            files.insert(SECRETS_VAULT.into(), Zeroizing::new(data));
        }
        None => {}
    }
    files.extend(station_keys);
    let contents = Contents {
        manifest: Manifest {
            format: FORMAT,
            app_version: t.app_version().to_string(),
            created: t.now().to_rfc3339(),
            schema_version,
            parts: parts.to_vec(),
            kind: None,
        },
        files,
    };
    format::pack(&contents).map(Zeroizing::new)
}

/// Inhalt von `settings.toml` unverändert; fehlt die Datei, die Voreinstellungen.
fn settings_bytes(dir: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    match std::fs::read(dir.join(SETTINGS_FILE_NAME)) {
        Ok(d) => Ok(Zeroizing::new(d)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            toml::to_string_pretty(&Settings::default())
                .map(|s| Zeroizing::new(s.into_bytes()))
                .map_err(|e| format!("Einstellungen nicht lesbar: {e}"))
        }
        Err(e) => Err(format!("Einstellungen nicht lesbar: {e}")),
    }
}

/// Schreibt über eine eindeutige Zwischendatei im Zielordner und benennt
/// dann um (eine vorhandene Datei wird ersetzt).
fn write_atomic(dest: &Path, data: &[u8]) -> Result<(), String> {
    let dir = dest_dir(dest);
    let tmp = dir.join(format!(
        "{BACKUP_TMP_PREFIX}{}{BACKUP_TMP_EXT}",
        unique_suffix()
    ));
    let result = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, dest)
    })();
    result.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Backup nicht schreibbar: {e}")
    })
}
