//! Absturzberichte: Panic-Hook (alle Threads) schreibt
//! `logs/crash-JJJJ-MM-TT-HHMMSS.txt`; beim nächsten Start meldet
//! `crashes_since_last_start` neue Berichte (neuer als `logs/last-start`).

use std::backtrace::Backtrace;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

/// Höchstzahl behaltener Absturzberichte.
pub const CRASH_KEEP: usize = 10;
/// Marker-Datei: Änderungszeit = letzter Programmstart.
pub const START_MARKER: &str = "last-start";

/// Inhalt eines Absturzberichts.
pub struct CrashInfo<'a> {
    pub app_version: &'a str,
    pub thread: &'a str,
    pub message: &'a str,
    pub location: &'a str,
    pub backtrace: &'a str,
    pub time: DateTime<Local>,
}

fn is_crash_file(name: &str) -> bool {
    name.starts_with("crash-") && name.ends_with(".txt")
}

/// Alle Absturzberichte in `logs_dir`, nach Namen (= Zeit) sortiert.
fn crash_files(logs_dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(logs_dir) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .filter(|e| is_crash_file(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    v.sort();
    v
}

/// Schreibt den Bericht nach `logs_dir/crash-JJJJ-MM-TT-HHMMSS.txt` (zwei
/// Abstürze in derselben Sekunde landen in derselben Datei) und behält nur
/// die `CRASH_KEEP` neuesten.
pub fn write_crash_report(logs_dir: &Path, info: &CrashInfo<'_>) -> io::Result<PathBuf> {
    fs::create_dir_all(logs_dir)?;
    let path = logs_dir.join(format!("crash-{}.txt", info.time.format("%Y-%m-%d-%H%M%S")));
    let mut f = OpenOptions::new().create(true).append(true).open(&path)?;
    write!(
        f,
        "hamterm {version} – Absturzbericht\n\
         Zeit: {time}\n\
         Betriebssystem: {os} ({arch})\n\
         Thread: {thread}\n\
         Meldung: {message}\n\
         Ort: {location}\n\
         \n\
         Backtrace:\n{backtrace}\n",
        version = info.app_version,
        time = info.time.format("%Y-%m-%dT%H:%M:%S%.3f%:z"),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        thread = info.thread,
        message = info.message,
        location = info.location,
        backtrace = info.backtrace,
    )?;
    drop(f);
    let files = crash_files(logs_dir);
    if files.len() > CRASH_KEEP {
        for old in &files[..files.len() - CRASH_KEEP] {
            let _ = fs::remove_file(old);
        }
    }
    Ok(path)
}

/// Text einer Panic-Meldung (`&str` oder `String`, sonst Platzhalter).
fn panic_message(info: &std::panic::PanicHookInfo<'_>) -> String {
    let p = info.payload();
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "(keine Textmeldung)".into()
    }
}

/// Setzt den Panic-Hook für alle Threads: Bericht schreiben, eine Zeile ins
/// Protokoll, danach der bisherige Hook (Ausgabe auf stderr).
pub fn install_panic_hook(logs_dir: PathBuf, app_version: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = panic_message(info);
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unbekannt".into());
        let current = std::thread::current();
        let thread = current.name().unwrap_or("(ohne Namen)");
        let backtrace = Backtrace::force_capture().to_string();
        let written = write_crash_report(
            &logs_dir,
            &CrashInfo {
                app_version,
                thread,
                message: &message,
                location: &location,
                backtrace: &backtrace,
                time: Local::now(),
            },
        );
        // Nicht ins Protokoll, wenn dieser Thread gerade selbst hineinschreibt
        // (die Sperre ist gehalten: Verklemmung).
        if !super::logfile::in_log_write() {
            match &written {
                Ok(p) => tracing::error!(
                    target: super::TARGET_APP,
                    "Absturz in Thread {thread}: {message} ({location}), Bericht {}",
                    p.display()
                ),
                Err(e) => tracing::error!(
                    target: super::TARGET_APP,
                    "Absturz in Thread {thread}: {message} ({location}), Bericht nicht geschrieben: {e}"
                ),
            }
        }
        previous(info);
    }));
}

/// Absturzberichte, die neuer sind als der letzte Start (Änderungszeit von
/// `last-start`). Ohne Marker zählen alle vorhandenen Berichte.
pub fn crashes_since_last_start(logs_dir: &Path) -> Vec<PathBuf> {
    let since = fs::metadata(logs_dir.join(START_MARKER))
        .and_then(|m| m.modified())
        .ok();
    crash_files(logs_dir)
        .into_iter()
        .filter(|p| {
            let Some(since) = since else {
                return true;
            };
            fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t > since)
        })
        .collect()
}

/// Merkt den Programmstart (`logs/last-start` neu schreiben). Fehler werden
/// übergangen: dann erscheint ein Hinweis höchstens noch einmal.
pub fn mark_start(logs_dir: &Path) {
    let _ = fs::create_dir_all(logs_dir);
    let _ = fs::write(
        logs_dir.join(START_MARKER),
        Local::now().to_rfc3339().as_bytes(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn info(time: DateTime<Local>) -> CrashInfo<'static> {
        CrashInfo {
            app_version: "9.8.7",
            thread: "engine",
            message: "Index außerhalb",
            location: "src/engine/state.rs:12:5",
            backtrace: "   0: hamterm::main",
            time,
        }
    }

    #[test]
    fn crash_report_written_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..12 {
            fs::write(
                dir.path().join(format!("crash-2026-01-01-0000{i:02}.txt")),
                "alt",
            )
            .unwrap();
        }
        fs::write(dir.path().join("hamterm.log"), "x").unwrap();
        let t = chrono::TimeZone::with_ymd_and_hms(&Local, 2026, 11, 23, 21, 1, 30).unwrap();
        let p = write_crash_report(dir.path(), &info(t)).unwrap();
        assert_eq!(
            p.file_name().unwrap().to_string_lossy(),
            "crash-2026-11-23-210130.txt"
        );
        let text = fs::read_to_string(&p).unwrap();
        for part in [
            "9.8.7",
            std::env::consts::OS,
            "Thread: engine",
            "Index außerhalb",
            "src/engine/state.rs:12:5",
            "hamterm::main",
        ] {
            assert!(text.contains(part), "{part} fehlt in {text}");
        }
        let files = crash_files(dir.path());
        assert_eq!(files.len(), CRASH_KEEP);
        assert!(files.contains(&p));
        // Die ältesten drei fallen weg, andere Dateien bleiben.
        assert!(!dir.path().join("crash-2026-01-01-000002.txt").exists());
        assert!(dir.path().join("crash-2026-01-01-000003.txt").exists());
        assert!(dir.path().join("hamterm.log").exists());
    }

    fn set_mtime(p: &Path, t: SystemTime) {
        fs::File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    #[test]
    fn crashes_since_last_start_uses_marker() {
        let dir = tempfile::tempdir().unwrap();
        let now = SystemTime::now();
        // Ohne Ordner: nichts, kein Fehler.
        assert!(crashes_since_last_start(&dir.path().join("fehlt")).is_empty());

        let old = dir.path().join("crash-2026-11-20-100000.txt");
        fs::write(&old, "alt").unwrap();
        set_mtime(&old, now - Duration::from_secs(3600));
        // Ohne Marker zählen alle.
        assert_eq!(crashes_since_last_start(dir.path()), vec![old.clone()]);

        mark_start(dir.path());
        set_mtime(
            &dir.path().join(START_MARKER),
            now - Duration::from_secs(60),
        );
        assert!(crashes_since_last_start(dir.path()).is_empty());

        let new = dir.path().join("crash-2026-11-23-210130.txt");
        fs::write(&new, "neu").unwrap();
        set_mtime(&new, now);
        assert_eq!(crashes_since_last_start(dir.path()), vec![new]);

        // Nach dem nächsten Start: Hinweis nur einmal.
        mark_start(dir.path());
        set_mtime(&dir.path().join(START_MARKER), now + Duration::from_secs(1));
        assert!(crashes_since_last_start(dir.path()).is_empty());
    }
}
