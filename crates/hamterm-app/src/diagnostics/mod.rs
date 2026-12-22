//! Diagnose: Protokolldatei (`logs/hamterm.log`, Stufen, Wechsel bei
//! 5 MB) und Absturzberichte (`logs/crash-JJJJ-MM-TT-HHMMSS.txt`).
//!
//! Kennt keine Tauri-Typen; `src-tauri` ruft beim Start `init_logging`,
//! `install_panic_hook`, `crashes_since_last_start` und `mark_start`.

pub mod crash;
pub mod logfile;
pub mod package;

pub use crate::settings::LogLevel;
pub use crash::{
    crashes_since_last_start, install_panic_hook, mark_start, write_crash_report, CRASH_KEEP,
    START_MARKER,
};
pub use logfile::{init_logging, LogControl, RotatingFile, LOG_FILE, LOG_KEEP, LOG_MAX_BYTES};
pub use package::{build_package, scrub_user, PackageInput, CAPTURE_DAYS, CAPTURE_MAX_BYTES};

/// Ziel (`target`) der Engine-Meldungen im Protokoll.
pub const TARGET_ENGINE: &str = "engine";
/// Ziel der Meldungen von Programmstart und -ende.
pub const TARGET_APP: &str = "app";

/// Gemeinsamer Puffer als Protokollziel für Tests (Engine-Tests lesen damit
/// mit, was im Protokoll landen würde).
#[cfg(test)]
pub(crate) mod testing {
    use std::io;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    pub struct Capture(pub Arc<Mutex<Vec<u8>>>);

    impl Capture {
        pub fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
        }
    }

    impl io::Write for Capture {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// Vor `set_default`/`with_default` in Tests aufrufen. Ist nur ein
    /// Subscriber angemeldet, fragt `tracing` beim ersten Durchlauf einer
    /// Meldestelle nur den des laufenden Threads: Ein paralleler Test ohne
    /// Subscriber schaltet sie so für alle ab. Ein zweiter, dauerhaft
    /// angemeldeter Subscriber verhindert das.
    pub fn keep_callsites_enabled() {
        static KEEP: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
        KEEP.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    }

    #[test]
    fn callsite_first_hit_without_subscriber_stays_enabled() {
        fn emit() {
            tracing::info!(target: "t", "Meldestelle");
        }
        keep_callsites_enabled();
        let cap = Capture::default();
        let (sub, _ctl) = super::logfile::subscriber(cap.clone(), super::LogLevel::Debug);
        let _g = tracing::subscriber::set_default(sub);
        // Anderer Thread ohne Subscriber trifft die Meldestelle zuerst.
        std::thread::spawn(emit).join().unwrap();
        emit();
        assert!(cap.text().contains("Meldestelle"), "{}", cap.text());
    }
}
