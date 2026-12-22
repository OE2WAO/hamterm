//! Reste eines unterbrochenen Einspielens: Arbeitsordner und
//! Datenbank-Zwischendateien aufräumen, Marke „Einspielen läuft“.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Marke im Datenordner, solange ein Einspielen läuft.
pub const RESTORE_MARKER: &str = "restore-running";

/// Ab diesem Alter gelten Reste als verwaist.
pub const LEFTOVER_AGE: Duration = Duration::from_secs(60 * 60);

/// Namensanfang der privaten Arbeitsordner (`WorkDir`).
pub(crate) const WORK_PREFIX: &str = ".hamterm-work-";
/// Namensanfang der Datenbank-Zwischenkopien beim Einspielen.
pub(crate) const RESTORE_COPY_PREFIX: &str = "hamterm-restore-";
/// Namensanfang und Endung der Zwischendateien beim Schreiben einer Sicherung.
pub(crate) const BACKUP_TMP_PREFIX: &str = ".hamterm-backup-";
pub(crate) const BACKUP_TMP_EXT: &str = ".tmp";

/// Ob `name` ein Rest von Backup oder Einspielen ist: Arbeitsordner,
/// Datenbank-Zwischenkopie (samt `-wal`/`-shm`/`-journal`) oder
/// Zwischendatei einer Sicherung.
fn is_leftover(name: &str, is_dir: bool) -> bool {
    if is_dir {
        return name.starts_with(WORK_PREFIX);
    }
    let copy = name.starts_with(RESTORE_COPY_PREFIX)
        && ["", "-wal", "-shm", "-journal"]
            .iter()
            .any(|ext| name.ends_with(&format!(".db{ext}")));
    let tmp = name.starts_with(BACKUP_TMP_PREFIX) && name.ends_with(BACKUP_TMP_EXT);
    copy || tmp
}

/// Löscht in `dirs` (nicht rekursiv) alle Reste, die älter als `max_age`
/// (gemessen an `now`) sind. Nur beim Start aufrufen, wenn kein Einspielen
/// läuft. Fehler werden übergangen; liefert die gelöschten Pfade.
pub fn sweep_leftovers(dirs: &[&Path], max_age: Duration, now: SystemTime) -> Vec<PathBuf> {
    let mut gone = Vec::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in rd.flatten() {
            // Verknüpfungen nie verfolgen: `file_type` folgt ihnen nicht.
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if !is_leftover(name, ft.is_dir()) {
                continue;
            }
            // Zu jung oder Zeit in der Zukunft: könnte noch in Arbeit sein.
            let old = e
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age >= max_age);
            if !old {
                continue;
            }
            let path = e.path();
            let ok = if ft.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            if ok.is_ok() {
                gone.push(path);
            }
        }
    }
    gone
}

/// Setzt die Marke „Einspielen läuft“; sie wird beim Verlassen gelöscht.
/// Bricht das Programm ab, bleibt sie stehen und wird beim nächsten Start
/// gemeldet. Ohne schreibbaren Ordner läuft das Einspielen trotzdem.
pub struct RestoreMarker(PathBuf);

impl RestoreMarker {
    pub fn begin(data_dir: &Path) -> RestoreMarker {
        let path = data_dir.join(RESTORE_MARKER);
        let written = std::fs::create_dir_all(data_dir)
            .and_then(|_| std::fs::write(&path, b"hamterm restore\n"));
        if let Err(e) = written {
            tracing::warn!(
                target: crate::diagnostics::TARGET_APP,
                "Marke fürs Einspielen nicht schreibbar: {e}"
            );
        }
        RestoreMarker(path)
    }
}

impl Drop for RestoreMarker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Ob beim letzten Lauf ein Einspielen unterbrochen wurde; löscht die Marke,
/// damit der Hinweis nur einmal erscheint.
pub fn take_restore_interrupted(data_dir: &Path) -> bool {
    let path = data_dir.join(RESTORE_MARKER);
    if !path.is_file() {
        return false;
    }
    let _ = std::fs::remove_file(&path);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const HOUR: Duration = Duration::from_secs(3600);

    fn later() -> SystemTime {
        SystemTime::now() + 2 * HOUR
    }

    /// Legt alle Arten von Resten und fremde Dateien in `dir` an.
    fn fill(dir: &Path) {
        fs::create_dir_all(dir.join(".hamterm-work-1-2-3")).unwrap();
        fs::write(dir.join(".hamterm-work-1-2-3").join("hamterm.db"), b"x").unwrap();
        fs::write(dir.join("hamterm-restore-1-2-3.db"), b"x").unwrap();
        fs::write(dir.join("hamterm-restore-1-2-3.db-wal"), b"x").unwrap();
        fs::write(dir.join(".hamterm-backup-1-2-3.tmp"), b"x").unwrap();
        // Fremdes bleibt.
        fs::write(dir.join("hamterm.db"), b"x").unwrap();
        fs::write(dir.join("settings.toml"), b"x").unwrap();
        fs::write(dir.join(".hamterm-work-datei"), b"x").unwrap();
        fs::create_dir_all(dir.join("hamterm-restore-ordner.db")).unwrap();
        fs::write(dir.join("vor-einspielen-2026-11-23-210130.htbak"), b"x").unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn sweep_removes_only_old_leftovers_by_name() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        fill(a.path());
        fill(b.path());
        let gone = sweep_leftovers(&[a.path(), b.path()], LEFTOVER_AGE, later());
        assert_eq!(gone.len(), 8, "{gone:?}");
        for d in [a.path(), b.path()] {
            assert_eq!(
                names(d),
                vec![
                    ".hamterm-work-datei",
                    "hamterm-restore-ordner.db",
                    "hamterm.db",
                    "settings.toml",
                    "vor-einspielen-2026-11-23-210130.htbak",
                ]
            );
        }
    }

    #[test]
    fn sweep_keeps_young_leftovers() {
        let a = tempfile::tempdir().unwrap();
        fill(a.path());
        let before = names(a.path());
        let gone = sweep_leftovers(&[a.path()], LEFTOVER_AGE, SystemTime::now());
        assert!(gone.is_empty(), "{gone:?}");
        assert_eq!(names(a.path()), before);
        // Knapp unter der Grenze: bleibt ebenfalls.
        let gone = sweep_leftovers(
            &[a.path()],
            LEFTOVER_AGE,
            SystemTime::now() + LEFTOVER_AGE - Duration::from_secs(60),
        );
        assert!(gone.is_empty(), "{gone:?}");
    }

    #[test]
    fn sweep_ignores_missing_dir() {
        let a = tempfile::tempdir().unwrap();
        let missing = a.path().join("fehlt");
        assert!(sweep_leftovers(&[&missing], LEFTOVER_AGE, later()).is_empty());
    }

    #[test]
    fn marker_set_during_restore_and_removed_after() {
        let d = tempfile::tempdir().unwrap();
        {
            let _m = RestoreMarker::begin(d.path());
            assert!(d.path().join(RESTORE_MARKER).exists());
        }
        assert!(!d.path().join(RESTORE_MARKER).exists());
        assert!(!take_restore_interrupted(d.path()));
    }

    #[test]
    fn interrupted_restore_reported_once() {
        let d = tempfile::tempdir().unwrap();
        let m = RestoreMarker::begin(d.path());
        // Programmabbruch: kein Drop.
        std::mem::forget(m);
        assert!(take_restore_interrupted(d.path()));
        assert!(!d.path().join(RESTORE_MARKER).exists());
        assert!(!take_restore_interrupted(d.path()));
    }

    #[test]
    fn marker_without_writable_dir_does_not_panic() {
        let d = tempfile::tempdir().unwrap();
        let missing = d.path().join("fehlt").join("tiefer");
        let m = RestoreMarker::begin(&missing);
        drop(m);
        assert!(!take_restore_interrupted(&missing));
    }
}
