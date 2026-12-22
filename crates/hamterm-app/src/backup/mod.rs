//! Backup (`.htbak`): Erstellen, Prüfen und Einspielen mit Sicherung vorher.
//!
//! Der Ablauf kennt keine Tauri-Typen: alles Nötige liefert ein [`Target`]
//! (in `src-tauri` die echten Teile, in Tests Attrappen).

mod create;
pub mod format;
mod leftovers;
mod restore;
#[cfg(test)]
mod tests;

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Serialize;

use crate::settings::Settings;
use crate::store::Store;
use crate::vault::Vault;

pub use create::{create, safety_create, CreateReport};
pub use format::{FormatError, Part};
pub(crate) use leftovers::RESTORE_COPY_PREFIX;
pub use leftovers::{
    sweep_leftovers, take_restore_interrupted, RestoreMarker, LEFTOVER_AGE, RESTORE_MARKER,
};
pub use restore::{inspect, restore, RestoreReport};

/// Dateinamen im ZIP; andere Einträge werden beim Lesen ignoriert.
pub(crate) const SETTINGS_FILE: &str = "settings.toml";
pub(crate) const DB_FILE: &str = "hamterm.db";
pub(crate) const SECRETS_JSON: &str = "secrets.json";
pub(crate) const SECRETS_VAULT: &str = "secrets.vault";
/// Gruppenschlüssel (nur in verschlüsselten Backups mit Passwörtern, wie `secrets.json`).
pub(crate) const GROUP_KEYS_BIN: &str = "group_keys.bin";
/// Stationsschlüssel als Schlüsseldatei ohne Passwort (Teil `station_key`).
/// Nur noch zum Lesen alter Sicherungen (ein Schlüssel für das Hauptrufzeichen).
pub(crate) const STATION_KEY_FILE: &str = "station.hamterm-key";
/// Stationsschlüssel je Rufzeichen: `station-keys/{CALL}.hamterm-key`.
pub(crate) const STATION_KEYS_DIR: &str = "station-keys/";
const STATION_KEY_EXT: &str = ".hamterm-key";
const KNOWN_FILES: &[&str] = &[
    SETTINGS_FILE,
    DB_FILE,
    SECRETS_JSON,
    SECRETS_VAULT,
    GROUP_KEYS_BIN,
    STATION_KEY_FILE,
];

/// Dateiname eines Stationsschlüssels im ZIP.
pub(crate) fn station_key_name(call: &str) -> String {
    format!("{STATION_KEYS_DIR}{call}{STATION_KEY_EXT}")
}

/// Stationsschlüssel-Datei im ZIP (alte Einzeldatei oder je Rufzeichen).
pub(crate) fn is_station_key_file(name: &str) -> bool {
    name == STATION_KEY_FILE
        || name.strip_prefix(STATION_KEYS_DIR).is_some_and(|rest| {
            rest.len() > STATION_KEY_EXT.len()
                && rest.ends_with(STATION_KEY_EXT)
                && !rest.contains('/')
        })
}

/// Bekannte Datei im ZIP; andere Einträge werden beim Lesen ignoriert.
pub(crate) fn is_known_file(name: &str) -> bool {
    KNOWN_FILES.contains(&name) || is_station_key_file(name)
}

/// Präfix und Endung der Sicherungen vor dem Einspielen.
const SAFETY_PREFIX: &str = "vor-einspielen-";
const SAFETY_EXT: &str = ".htbak";
/// So viele Sicherungen vor dem Einspielen bleiben erhalten.
const SAFETY_KEEP: usize = 5;

/// Zugriff auf die Teile, die gesichert und ersetzt werden.
pub trait Target {
    /// Ordner mit `settings.toml`.
    fn settings_dir(&self) -> &Path;
    fn store(&self) -> Result<&Store, String>;
    /// `None`, wenn kein Tresor vorhanden ist.
    fn vault(&mut self) -> Option<&mut Vault>;
    /// Gibt den Tresor wieder frei (nach `vault`); der nächste Zugriff
    /// sperrt ihn erneut. Lange Schritte laufen ohne gehaltenen Tresor.
    fn release_vault(&mut self) {}
    /// Wartet, bis das Journal alle anstehenden Schreibvorgänge erledigt hat.
    fn flush_journal(&self) -> Result<(), String>;
    /// Nach dem Ersetzen des Protokolls: Zuordnungen Sitzung → Eintrag verwerfen.
    fn reset_journal(&self) -> Result<(), String>;
    /// Speichert und übernimmt die Einstellungen (wie `save_settings`).
    fn apply_settings(&mut self, s: Settings) -> Result<(), String>;
    fn app_version(&self) -> &str;
    /// Aktuelle lokale Zeit mit Zeitzone.
    fn now(&self) -> chrono::DateTime<chrono::FixedOffset>;
}

/// Kurzinfo einer Sicherung für die Anzeige vor dem Einspielen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BackupInfo {
    pub encrypted: bool,
    pub created: String,
    pub app_version: String,
    pub parts: Vec<Part>,
}

/// Fehler beim Prüfen: Passwort nötig, Formatfehler (falsches Passwort,
/// beschädigt, keine Sicherung) oder sonstiger Grund.
#[derive(Debug, PartialEq)]
pub enum InspectError {
    NeedsPassword,
    Format(FormatError),
    Other(String),
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InspectError::NeedsPassword => {
                write!(
                    f,
                    "Die Sicherung ist mit Passwort geschützt, bitte Passwort eingeben"
                )
            }
            InspectError::Format(e) => write!(f, "{e}"),
            InspectError::Other(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for InspectError {}

/// Eintrag der Liste „Sicherungen vor dem Einspielen“.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SafetyEntry {
    pub path: String,
    pub created: String,
    pub size: u64,
}

/// Anzeigename eines Teils in Meldungen.
pub(crate) fn part_name(p: Part) -> &'static str {
    match p {
        Part::Settings => "Einstellungen",
        Part::Stations => "Stationen",
        Part::Log => "Protokoll",
        Part::Aprs => "APRS-Nachrichten",
        Part::Secrets => "Passwörter",
        Part::StationKey => "Stationsschlüssel",
    }
}

/// Teile ohne Doppelte, in fester Reihenfolge.
pub(crate) fn normalize_parts(parts: &[Part]) -> Vec<Part> {
    [
        Part::Settings,
        Part::Stations,
        Part::Log,
        Part::Aprs,
        Part::Secrets,
        Part::StationKey,
    ]
    .into_iter()
    .filter(|p| parts.contains(p))
    .collect()
}

pub(crate) fn is_db_part(p: &Part) -> bool {
    matches!(p, Part::Stations | Part::Log | Part::Aprs)
}

/// Eindeutiger Name (Prozess, Zeit, Zähler) für Zwischendateien.
pub(crate) fn unique_suffix() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{t}-{n}", std::process::id())
}

/// Privater Arbeitsordner, der beim Verlassen samt Inhalt gelöscht wird.
pub(crate) struct WorkDir(PathBuf);

impl WorkDir {
    /// Legt einen neuen, eindeutig benannten Unterordner von `parent` an
    /// (schlägt fehl, wenn er schon existiert).
    pub(crate) fn create(parent: &Path) -> Result<WorkDir, String> {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Arbeitsordner nicht anlegbar: {e}"))?;
        let dir = parent.join(format!("{}{}", leftovers::WORK_PREFIX, unique_suffix()));
        std::fs::create_dir(&dir).map_err(|e| format!("Arbeitsordner nicht anlegbar: {e}"))?;
        Ok(WorkDir(dir))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Zerlegt `vor-einspielen-JJJJ-MM-TT-HHMMSS[-N].htbak` in (Zeitstempel, N).
fn safety_key(name: &str) -> Option<(String, u32)> {
    let rest = name.strip_prefix(SAFETY_PREFIX)?.strip_suffix(SAFETY_EXT)?;
    let (stamp, n) = match rest.get(17..) {
        Some("") => (rest, 1),
        Some(tail) => (&rest[..17], tail.strip_prefix('-')?.parse::<u32>().ok()?),
        None => return None,
    };
    let ok = stamp.len() == 17
        && stamp.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 | 10 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    ok.then(|| (stamp.to_string(), n))
}

/// Sicherungen vor dem Einspielen in `dir`, neueste zuerst.
fn safety_files(dir: &Path) -> Vec<(PathBuf, (String, u32))> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<_> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let key = safety_key(e.file_name().to_str()?)?;
            Some((e.path(), key))
        })
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    v
}

/// Behält `newest` (die gerade geschriebene Sicherung) und die `keep - 1`
/// neuesten übrigen. `newest` wird nie gelöscht, auch wenn sie nach dem
/// Namen älter wirkt (z. B. weil die Uhr zurückgestellt wurde). `protect`
/// (die gerade eingespielte Sicherung) wird ebenfalls nie gelöscht; sie zählt
/// nicht mit, es bleibt dann vorübergehend eine Sicherung mehr erhalten.
pub(crate) fn prune(dir: &Path, keep: usize, newest: &Path, protect: Option<&Path>) {
    let newest = newest.file_name();
    let protect = protect.map(path_key);
    safety_files(dir)
        .into_iter()
        .filter(|(path, _)| path.file_name() != newest)
        .filter(|(path, _)| protect.as_ref() != Some(&path_key(path)))
        .skip(keep.saturating_sub(1))
        .for_each(|(path, _)| {
            let _ = std::fs::remove_file(path);
        });
}

/// Vergleichsschlüssel für Pfade: kanonisch (falls möglich), unter Windows
/// zusätzlich ohne Groß-/Kleinschreibung.
pub(crate) fn path_key(p: &Path) -> PathBuf {
    let p = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p
    }
}

/// Liest nur das Manifest einer unverschlüsselten Sicherung.
fn read_manifest(path: &Path) -> Option<format::Manifest> {
    use std::io::Read;
    let f = std::fs::File::open(path).ok()?;
    let mut ar = zip::ZipArchive::new(f).ok()?;
    let entry = ar.by_name("manifest.json").ok()?;
    let mut buf = Vec::new();
    entry.take(64 * 1024).read_to_end(&mut buf).ok()?;
    serde_json::from_slice(&buf).ok()
}

/// Sicherungen vor dem Einspielen, neueste zuerst.
pub fn list_safety(dir: &Path) -> Vec<SafetyEntry> {
    safety_files(dir)
        .into_iter()
        .map(|(path, (stamp, _))| {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            let created = read_manifest(&path).map(|m| m.created).unwrap_or_else(|| {
                // Ersatz aus dem Dateinamen: JJJJ-MM-TTTHH:MM:SS
                format!(
                    "{}T{}:{}:{}",
                    &stamp[..10],
                    &stamp[11..13],
                    &stamp[13..15],
                    &stamp[15..17]
                )
            });
            SafetyEntry {
                path: path.to_string_lossy().into_owned(),
                created,
                size,
            }
        })
        .collect()
}
