//! Tauri-Befehle für „Rufzeichen umziehen“: ein eigenes Rufzeichen mit
//! Passwort in eine Datei schreiben bzw. aus einer Datei übernehmen.

use std::io::Read;
use std::path::Path;

use hamterm_app::callmove::{self, Counts, ImportPreview, ImportReport, MAX_CALL_FILE};
use tauri::{AppHandle, Manager};
use zeroize::Zeroizing;

use crate::commands::{
    backup_call, check_backup_dest, checked_call, safety_dir, with_restore_guards, write_private,
    AppState, AppTarget,
};

/// Liest die Rufzeichen-Datei, höchstens `MAX_CALL_FILE` Byte.
fn read_call_file_bytes(path: &Path) -> Result<Vec<u8>, String> {
    let f = std::fs::File::open(path).map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    let mut data = Vec::new();
    f.take(MAX_CALL_FILE + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Datei nicht lesbar: {e}"))?;
    if data.len() as u64 > MAX_CALL_FILE {
        return Err("Datei ist zu groß".into());
    }
    Ok(data)
}

fn export_blocking(
    state: &AppState,
    call: &str,
    path: &Path,
    password: &str,
) -> Result<Counts, String> {
    let call = checked_call(state, call)?;
    check_backup_dest(
        path,
        &[state.config_dir.as_path(), state.data_dir.as_path()],
    )?;
    let (file, counts) = {
        let mut t = AppTarget::new(state)?;
        callmove::collect_call(&mut t, &call, password, &state.config_dir)?
    };
    // Datenbank und Tresor sind frei, bevor der langsame Passwortschutz läuft.
    let bytes = callmove::write_call_file(&file, password)?;
    drop(file);
    write_private(path, &bytes)?;
    Ok(counts)
}

fn preview_blocking(
    state: &AppState,
    path: &Path,
    password: &str,
) -> Result<ImportPreview, String> {
    let data = read_call_file_bytes(path)?;
    let staged = callmove::stage(&data, password, &state.config_dir)?;
    let mut t = AppTarget::new(state)?;
    callmove::preview(&mut t, &staged)
}

fn import_blocking(state: &AppState, path: &Path, password: &str) -> Result<ImportReport, String> {
    let data = read_call_file_bytes(path)?;
    with_restore_guards(state, |state| {
        let staged = callmove::stage(&data, password, &state.config_dir)?;
        let mut t = AppTarget::new(state)?;
        callmove::apply(&mut t, staged, &safety_dir(&state.data_dir))
    })
}

/// Schreibt das Rufzeichen `call` mit allen zugehörigen Daten in `path`.
#[tauri::command]
pub async fn export_call(
    app: AppHandle,
    call: String,
    path: String,
    password: String,
) -> Result<Counts, String> {
    let password = Zeroizing::new(password);
    backup_call(app, move |state| {
        export_blocking(state, &call, Path::new(&path), &password)
    })
    .await
}

/// Prüft eine Rufzeichen-Datei und vergleicht sie mit dem Bestand.
#[tauri::command]
pub async fn preview_call_import(
    app: AppHandle,
    path: String,
    password: String,
) -> Result<ImportPreview, String> {
    let password = Zeroizing::new(password);
    backup_call(app, move |state| {
        preview_blocking(state, Path::new(&path), &password)
    })
    .await
}

/// Übernimmt die Rufzeichen-Datei (die Datei wird dafür erneut gelesen).
#[tauri::command]
pub async fn import_call(
    app: AppHandle,
    path: String,
    password: String,
) -> Result<ImportReport, String> {
    let password = Zeroizing::new(password);
    let report = backup_call(app.clone(), move |state| {
        import_blocking(state, Path::new(&path), &password)
    })
    .await?;
    // Wie nach „Einstellungen speichern“: Mail-Stand je Rufzeichen neu melden
    // (Übersicht, Seitenleiste), der Läufer plant mit den neuen Einstellungen.
    let _ = tauri::async_runtime::spawn_blocking(move || {
        crate::mail::emit_status_blocking(&app);
        app.state::<AppState>().mail.nudge();
    })
    .await;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{run_guarded, RestoreLock, MSG_DISCONNECT_FIRST, MSG_RESTORE_RUNNING};
    use crate::mail::{begin_sync, MailShared, MSG_RESTORE_WHILE_SYNC};
    use hamterm_app::settings::Settings;
    use hamterm_app::store::Store;
    use hamterm_app::tabs::TabStore;
    use hamterm_app::vault::{KeyProtector, UnprotectError, Vault};
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    struct FakeLock {
        sessions: u32,
        calls: RefCell<Vec<bool>>,
    }
    impl RestoreLock for FakeLock {
        fn set_restoring(&self, on: bool) -> Result<u32, String> {
            self.calls.borrow_mut().push(on);
            Ok(self.sessions)
        }
    }

    fn guarded(
        running: &AtomicBool,
        mail: &MailShared,
        lock: &FakeLock,
        dir: &Path,
        ran: &mut bool,
    ) -> Result<(), String> {
        run_guarded(
            running,
            mail,
            lock,
            dir,
            || Ok(()),
            || {
                *ran = true;
                Ok(())
            },
        )
    }

    #[test]
    fn import_refused_with_open_session() {
        let d = tempfile::tempdir().unwrap();
        let lock = FakeLock {
            sessions: 1,
            calls: RefCell::new(vec![]),
        };
        let running = AtomicBool::new(false);
        let mut ran = false;
        let r = guarded(&running, &MailShared::default(), &lock, d.path(), &mut ran);
        assert_eq!(r, Err(MSG_DISCONNECT_FIRST.to_string()));
        assert!(!ran);
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        assert!(!running.load(Ordering::SeqCst));
    }

    #[test]
    fn import_refused_while_sync_runs() {
        let d = tempfile::tempdir().unwrap();
        let lock = FakeLock {
            sessions: 0,
            calls: RefCell::new(vec![]),
        };
        let running = AtomicBool::new(false);
        let mail = MailShared::default();
        let restoring = AtomicBool::new(false);
        let g = begin_sync(&mail.running, &restoring).unwrap();
        let mut ran = false;
        let r = guarded(&running, &mail, &lock, d.path(), &mut ran);
        assert_eq!(r, Err(MSG_RESTORE_WHILE_SYNC.to_string()));
        assert!(!ran);
        assert!(lock.calls.borrow().is_empty(), "Engine nicht gesperrt");
        drop(g);
        assert!(guarded(&running, &mail, &lock, d.path(), &mut ran).is_ok());
        assert!(ran);
    }

    #[test]
    fn import_lock_is_always_released() {
        let d = tempfile::tempdir().unwrap();
        let lock = FakeLock {
            sessions: 0,
            calls: RefCell::new(vec![]),
        };
        let running = AtomicBool::new(false);
        let mail = MailShared::default();
        // Fehler im Arbeitsschritt
        let r: Result<(), String> = run_guarded(
            &running,
            &mail,
            &lock,
            d.path(),
            || Ok(()),
            || Err("kaputt".into()),
        );
        assert_eq!(r, Err("kaputt".to_string()));
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        assert!(!running.load(Ordering::SeqCst));
        // Fehler beim Leeren des Protokolls
        lock.calls.borrow_mut().clear();
        let r: Result<(), String> = run_guarded(
            &running,
            &mail,
            &lock,
            d.path(),
            || Err("Protokoll".into()),
            || Ok(()),
        );
        assert_eq!(r, Err("Protokoll".to_string()));
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        // Panik
        lock.calls.borrow_mut().clear();
        let p = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _ = run_guarded(
                &running,
                &mail,
                &lock,
                d.path(),
                || Ok(()),
                || -> Result<(), String> { panic!("Absturz") },
            );
        }));
        assert!(p.is_err());
        assert_eq!(*lock.calls.borrow(), vec![true, false]);
        assert!(!running.load(Ordering::SeqCst));
        // Zweites Einspielen parallel wird abgelehnt
        running.store(true, Ordering::SeqCst);
        let mut ran = false;
        assert_eq!(
            guarded(&running, &mail, &lock, d.path(), &mut ran),
            Err(MSG_RESTORE_RUNNING.to_string())
        );
        assert!(!ran);
    }

    struct XorProtector;
    impl KeyProtector for XorProtector {
        fn protect(&self, key: &[u8]) -> Result<Vec<u8>, String> {
            Ok(key.iter().map(|b| b ^ 0x5A).collect())
        }
        fn unprotect(&self, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>, UnprotectError> {
            Ok(Zeroizing::new(blob.iter().map(|b| b ^ 0x5A).collect()))
        }
    }

    #[test]
    fn export_unknown_call_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.set_single_call("OE2WAO", 0);
        let engine = Arc::new(hamterm_app::engine::start(s.clone()));
        let state = AppState::new(
            engine,
            s,
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            Arc::new(Mutex::new(Vault::new(
                dir.path().to_path_buf(),
                Box::new(XorProtector),
            ))),
            Ok(Store::open_memory().unwrap()),
            None,
            None,
            Vec::new(),
            Arc::new(TabStore::new(dir.path(), false)),
        );
        let out = dir.path().join("x.hamterm-call");
        let r = export_blocking(&state, "OE2XYZ", &out, "passwort-lang-genug");
        assert!(r.unwrap_err().contains("OE2XYZ"));
        assert!(!out.exists(), "keine Datei für unbekanntes Rufzeichen");
    }
}
