//! `init_logging` setzt den globalen Subscriber: eigener Testprozess, damit
//! die übrigen Tests davon unberührt bleiben.

use hamterm_app::diagnostics::{init_logging, LogLevel, LOG_FILE};

#[test]
fn init_logging_twice_is_err_without_panic() {
    let dir = tempfile::tempdir().unwrap();
    let logs = dir.path().join("logs");
    let ctl = init_logging(&logs, LogLevel::Info).expect("erster Start");
    tracing::info!(target: "app", "erste Zeile");
    let second = init_logging(&logs, LogLevel::Debug);
    assert!(second.is_err(), "zweiter Start muss Err liefern");
    // Das erste Protokoll läuft weiter.
    ctl.set_level(LogLevel::Debug);
    tracing::debug!(target: "app", "zweite Zeile");
    let text = std::fs::read_to_string(logs.join(LOG_FILE)).unwrap();
    assert!(text.contains("INFO  app: erste Zeile"), "{text}");
    assert!(text.contains("DEBUG app: zweite Zeile"), "{text}");
    // Die Datei bleibt bis Prozessende offen: unter Windows scheitert das
    // Aufräumen des Ordners still (TempDir übergeht den Fehler).
}
