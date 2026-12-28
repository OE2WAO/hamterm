//! Offene Terminal-Tabs für den nächsten Start (`tabs.json` im Datenordner).
//!
//! Den Inhalt (JSON) bestimmt die Oberfläche; hier wird er nur geprüft,
//! zwischengehalten und gedrosselt geschrieben: [`TabStore::put`] merkt sich
//! den neuesten Schnappschuss, [`TabStore::flush`] schreibt ihn (alle 30 s aus
//! einem Hintergrund-Thread und beim Programmende). Die Datei ist nur für den
//! Benutzer lesbar (0600 unter Unix), da Verläufe eingetippte Texte enthalten.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub const TABS_FILE: &str = "tabs.json";
/// Abstand der Schreibvorgänge aus dem Hintergrund-Thread.
pub const FLUSH_INTERVAL: Duration = Duration::from_secs(30);
/// Obergrenze eines Schnappschusses (Schutz vor Unsinn, weit über 20000 Einträgen je Tab).
pub const MAX_SNAPSHOT_BYTES: usize = 64 * 1024 * 1024;

pub struct TabStore {
    path: PathBuf,
    inner: Mutex<Inner>,
    write_lock: Mutex<()>,
}

struct Inner {
    enabled: bool,
    /// Noch nicht geschriebener Schnappschuss.
    pending: Option<String>,
}

impl TabStore {
    pub fn new(data_dir: &Path, enabled: bool) -> TabStore {
        let path = data_dir.join(TABS_FILE);
        // Reste eines abgebrochenen Schreibvorgangs entfernen.
        remove_quiet(&tmp_path(&path));
        TabStore {
            path,
            inner: Mutex::new(Inner {
                enabled,
                pending: None,
            }),
            write_lock: Mutex::new(()),
        }
    }

    /// Gespeicherter Schnappschuss, falls eingeschaltet und gültig.
    pub fn load(&self) -> Option<String> {
        if !self.lock().enabled {
            return None;
        }
        let s = match fs::read_to_string(&self.path) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(e) => {
                tracing::warn!("Tabs nicht lesbar ({}): {e}", self.path.display());
                return None;
            }
        };
        match check(&s) {
            Ok(()) => Some(s),
            Err(e) => {
                tracing::warn!("Tabs ignoriert ({}): {e}", self.path.display());
                None
            }
        }
    }

    /// Merkt sich den neuesten Schnappschuss (geschrieben wird mit [`flush`](Self::flush)).
    /// Ausgeschaltet: ohne Wirkung.
    pub fn put(&self, json: String) -> Result<(), String> {
        check(&json)?;
        let mut g = self.lock();
        if g.enabled {
            g.pending = Some(json);
        }
        Ok(())
    }

    /// Schreibt einen offenen Schnappschuss atomar. Bei einem Fehler bleibt
    /// er offen (nächster Versuch beim nächsten Aufruf).
    pub fn flush(&self) -> Result<(), String> {
        // Nur ein Schreibvorgang zugleich; `put` wartet dabei nicht (eigene Sperre).
        let _w = self.write_lock.lock().unwrap_or_else(|p| p.into_inner());
        let Some(json) = self.lock().pending.take() else {
            return Ok(());
        };
        if let Err(e) = write_atomic(&self.path, json.as_bytes()) {
            let mut g = self.lock();
            if g.pending.is_none() && g.enabled {
                g.pending = Some(json);
            }
            return Err(e);
        }
        // Inzwischen ausgeschaltet: gerade Geschriebenes wieder entfernen.
        if !self.lock().enabled {
            remove_quiet(&self.path);
        }
        Ok(())
    }

    /// Ein-/Ausschalten (Einstellung). Aus: offenen Schnappschuss verwerfen
    /// und die Datei löschen.
    pub fn set_enabled(&self, on: bool) {
        let mut g = self.lock();
        g.enabled = on;
        if !on {
            g.pending = None;
            remove_quiet(&self.path);
            remove_quiet(&tmp_path(&self.path));
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Muss ein JSON-Objekt sein und darf die Obergrenze nicht überschreiten.
fn check(json: &str) -> Result<(), String> {
    if json.len() > MAX_SNAPSHOT_BYTES {
        return Err("Tabs zu groß".into());
    }
    if !json.trim_start().starts_with('{') {
        return Err("Tabs: kein JSON-Objekt".into());
    }
    serde_json::from_str::<serde::de::IgnoredAny>(json)
        .map(|_| ())
        .map_err(|e| format!("Tabs: ungültiges JSON: {e}"))
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    PathBuf::from(tmp)
}

fn remove_quiet(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("Datei nicht gelöscht ({}): {e}", path.display()),
    }
}

pub(crate) fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Tabs nicht gespeichert: {e}"))?;
    }
    let tmp = tmp_path(path);
    crate::vault::write_private(&tmp, data).map_err(|e| format!("Tabs nicht gespeichert: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Tabs nicht gespeichert: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn put_writes_only_on_flush_and_load_reads_back() {
        let dir = tempfile::tempdir().unwrap();
        let st = TabStore::new(dir.path(), true);
        assert_eq!(st.load(), None);
        st.put(r#"{"v":1,"tabs":[]}"#.into()).unwrap();
        assert!(!dir.path().join(TABS_FILE).exists());
        st.flush().unwrap();
        assert_eq!(st.load().as_deref(), Some(r#"{"v":1,"tabs":[]}"#));
        // Nichts offen: flush ändert nichts.
        st.flush().unwrap();
        assert_eq!(st.load().as_deref(), Some(r#"{"v":1,"tabs":[]}"#));
    }

    #[test]
    fn invalid_input_is_rejected_and_broken_file_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let st = TabStore::new(dir.path(), true);
        assert!(st.put("[1,2]".into()).is_err());
        assert!(st.put("nicht json".into()).is_err());
        fs::write(dir.path().join(TABS_FILE), "{kaputt").unwrap();
        assert_eq!(st.load(), None);
    }

    #[test]
    fn disabling_deletes_file_and_ignores_puts() {
        let dir = tempfile::tempdir().unwrap();
        let st = TabStore::new(dir.path(), true);
        st.put("{}".into()).unwrap();
        st.flush().unwrap();
        assert!(dir.path().join(TABS_FILE).exists());
        std::fs::write(dir.path().join("tabs.json.tmp"), "{\"rest\":1}").unwrap();
        st.set_enabled(false);
        assert!(!dir.path().join(TABS_FILE).exists());
        assert!(!dir.path().join("tabs.json.tmp").exists());
        st.put(r#"{"a":1}"#.into()).unwrap();
        st.flush().unwrap();
        assert!(!dir.path().join(TABS_FILE).exists());
        assert_eq!(st.load(), None);
        st.set_enabled(true);
        assert_eq!(st.load(), None);
    }

    #[test]
    fn stale_tmp_is_removed_at_start() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("tabs.json.tmp"), "{}").unwrap();
        let _st = TabStore::new(dir.path(), true);
        assert!(!dir.path().join("tabs.json.tmp").exists());
    }

    #[test]
    fn disabled_at_start_does_not_load_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(TABS_FILE), "{}").unwrap();
        assert_eq!(TabStore::new(dir.path(), false).load(), None);
        assert_eq!(
            TabStore::new(dir.path(), true).load().as_deref(),
            Some("{}")
        );
    }

    #[cfg(unix)]
    #[test]
    fn file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let st = TabStore::new(dir.path(), true);
        st.put("{}".into()).unwrap();
        st.flush().unwrap();
        let mode = fs::metadata(dir.path().join(TABS_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
}
