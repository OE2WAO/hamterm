//! Protokolldatei `logs/hamterm.log` über `tracing`: Stufe zur Laufzeit
//! umschaltbar, Wechsel auf `hamterm.1.log` … `hamterm.4.log` bei 5 MB.
//! Schreibfehler legen hamterm nie lahm (einmal auf stderr gemeldet).

use std::cell::Cell;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::Subscriber;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::time::FormatTime;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{reload, Registry};

use crate::settings::LogLevel;

/// Name der laufenden Protokolldatei im Ordner `logs/`.
pub const LOG_FILE: &str = "hamterm.log";
/// Größe, ab der auf eine neue Datei gewechselt wird.
pub const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Anzahl Dateien insgesamt (`hamterm.log` und `hamterm.1.log` … `hamterm.4.log`).
pub const LOG_KEEP: usize = 5;

impl From<LogLevel> for LevelFilter {
    fn from(l: LogLevel) -> Self {
        match l {
            LogLevel::Error => LevelFilter::ERROR,
            LogLevel::Warn => LevelFilter::WARN,
            LogLevel::Info => LevelFilter::INFO,
            LogLevel::Debug => LevelFilter::DEBUG,
        }
    }
}

/// Datei mit Größenwechsel. Vor dem Umbenennen wird das Handle geschlossen
/// (unter Windows lässt sich eine offene Datei sonst nicht umbenennen).
pub struct RotatingFile {
    dir: PathBuf,
    max_bytes: u64,
    keep: usize,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    /// Öffnet (oder legt an) `dir/hamterm.log` zum Anhängen; legt `dir` an.
    pub fn new(dir: &Path, max_bytes: u64, keep: usize) -> io::Result<Self> {
        let mut f = RotatingFile {
            dir: dir.to_path_buf(),
            max_bytes,
            keep: keep.max(1),
            file: None,
            size: 0,
        };
        fs::create_dir_all(dir)?;
        f.open()?;
        Ok(f)
    }

    /// `hamterm.log` (n = 0) bzw. `hamterm.n.log`.
    fn path(&self, n: usize) -> PathBuf {
        if n == 0 {
            self.dir.join(LOG_FILE)
        } else {
            self.dir.join(format!("hamterm.{n}.log"))
        }
    }

    fn open(&mut self) -> io::Result<()> {
        let f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(0))?;
        self.size = f.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(f);
        Ok(())
    }

    /// Schiebt die Dateien eine Nummer weiter (älteste fällt weg) und öffnet
    /// eine neue `hamterm.log`. Fehler beim Umbenennen werden übergangen:
    /// dann wird an die bisherige Datei angehängt.
    fn rotate(&mut self) -> io::Result<()> {
        // Handle schließen, bevor umbenannt wird.
        self.file = None;
        if self.keep == 1 {
            let f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(self.path(0))?;
            drop(f);
            return self.open();
        }
        let renamed = self.shift();
        self.open()?;
        if !renamed {
            // Umbenennen ging nicht (z. B. Datei von einem anderen Programm
            // gesperrt): weiter anhängen, nächster Versuch erst nach weiteren
            // `max_bytes`, nicht bei jeder Zeile.
            self.size = 0;
        }
        Ok(())
    }
}

impl RotatingFile {
    /// Älteste löschen, dann von oben nach unten je eine Nummer weiter
    /// (das Ziel ist dabei immer gerade frei geworden), zuletzt
    /// `hamterm.log` → `hamterm.1.log`. Beim ersten Fehler wird
    /// aufgehört: so geht keine Datei verloren (z. B. `hamterm.1.log`, wenn
    /// eine Datei weiter oben gesperrt ist). `false` = nicht gewechselt.
    fn shift(&self) -> bool {
        let last = self.path(self.keep - 1);
        if last.exists() && fs::remove_file(&last).is_err() {
            return false;
        }
        for n in (1..self.keep - 1).rev() {
            let from = self.path(n);
            if from.exists() && fs::rename(&from, self.path(n + 1)).is_err() {
                return false;
            }
        }
        fs::rename(self.path(0), self.path(1)).is_ok()
    }
}

impl Write for RotatingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.file.is_none() {
            // Nach einem Fehler erneut versuchen.
            self.open()?;
        }
        if self.size > 0 && self.size + buf.len() as u64 > self.max_bytes {
            self.rotate()?;
        }
        let Some(f) = self.file.as_mut() else {
            return Err(io::Error::other("Protokolldatei nicht offen"));
        };
        match f.write(buf) {
            Ok(n) => {
                self.size += n as u64;
                Ok(n)
            }
            Err(e) => {
                self.file = None;
                Err(e)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self.file.as_mut() {
            Some(f) => f.flush(),
            None => Ok(()),
        }
    }
}

thread_local! {
    /// Dieser Thread schreibt gerade ins Protokoll (hält die Sperre). Der
    /// Panic-Hook schreibt dann nicht ins Protokoll (sonst Verklemmung).
    static IN_LOG_WRITE: Cell<bool> = const { Cell::new(false) };
}

/// Schreibt dieser Thread gerade ins Protokoll?
pub(crate) fn in_log_write() -> bool {
    IN_LOG_WRITE.with(Cell::get)
}

/// Setzt `IN_LOG_WRITE` und löscht es wieder, auch beim Abwickeln (Panic).
struct InLogWrite;

impl InLogWrite {
    fn enter() -> Self {
        IN_LOG_WRITE.with(|f| f.set(true));
        InLogWrite
    }
}

impl Drop for InLogWrite {
    fn drop(&mut self) {
        IN_LOG_WRITE.with(|f| f.set(false));
    }
}

/// Empfänger der Meldung „Protokolldatei nicht beschreibbar“ (Monitor).
type Notifier = Arc<dyn Fn(String) + Send + Sync>;

#[derive(Default)]
struct NoteState {
    notifier: Option<Notifier>,
    /// Fehler, bevor ein Empfänger gesetzt war: wird beim Setzen nachgereicht.
    pending: Option<String>,
}

/// Meldet Schreibfehler einmal je Fehlerserie (bis zum nächsten
/// erfolgreichen Schreiben): stderr und Empfänger.
#[derive(Default)]
struct ErrorReport {
    /// In der laufenden Fehlerserie schon gemeldet. Wird gesetzt, bevor der
    /// Empfänger läuft: schreibt dieser selbst ins Protokoll und scheitert
    /// das wieder, entsteht keine Schleife.
    reported: AtomicBool,
    state: Mutex<NoteState>,
}

impl ErrorReport {
    fn failed(&self, e: &io::Error) {
        if self.reported.swap(true, Ordering::SeqCst) {
            return;
        }
        let msg = format!("Protokolldatei nicht beschreibbar: {e}");
        eprintln!("hamterm: {msg}");
        let notifier = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            match &st.notifier {
                Some(n) => Some(n.clone()),
                None => {
                    st.pending = Some(msg.clone());
                    None
                }
            }
        };
        // Ohne gehaltene Sperre aufrufen.
        if let Some(n) = notifier {
            n(msg);
        }
    }

    fn succeeded(&self) {
        if self.reported.load(Ordering::Relaxed) {
            self.reported.store(false, Ordering::SeqCst);
        }
    }

    fn set_notifier(&self, n: Notifier) {
        let pending = {
            let mut st = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            st.notifier = Some(n.clone());
            st.pending.take()
        };
        if let Some(msg) = pending {
            n(msg);
        }
    }
}

/// Gemeinsames Protokollziel für alle Threads (`MakeWriter`). Fehler
/// werden verschluckt und über `ErrorReport` gemeldet.
struct Sink<W> {
    inner: Arc<Mutex<W>>,
    errors: Arc<ErrorReport>,
}

struct SinkWriter<'a, W> {
    sink: &'a Sink<W>,
}

impl<'a, W: Write + Send + 'static> MakeWriter<'a> for Sink<W> {
    type Writer = SinkWriter<'a, W>;

    fn make_writer(&'a self) -> Self::Writer {
        SinkWriter { sink: self }
    }
}

impl<W: Write> Write for SinkWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let res = {
            let _mark = InLogWrite::enter();
            let mut w = self
                .sink
                .inner
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            w.write_all(buf)
        };
        // Sperre ist frei: der Empfänger darf selbst protokollieren.
        match res {
            Ok(()) => self.sink.errors.succeeded(),
            Err(e) => self.sink.errors.failed(&e),
        }
        // Immer Erfolg melden: ein Protokollfehler hält nichts an.
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Zeit RFC3339 mit lokaler Abweichung, Millisekunden.
struct LocalTime;

impl FormatTime for LocalTime {
    fn format_time(&self, w: &mut Writer<'_>) -> fmt::Result {
        write!(
            w,
            "{}",
            chrono::Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z")
        )
    }
}

/// Zeile `2026-11-23T21:01:30.216+01:00 INFO  engine: text`.
struct LineFormat;

impl<S, N> FormatEvent<S, N> for LineFormat
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &tracing::Event<'_>,
    ) -> fmt::Result {
        LocalTime.format_time(&mut writer)?;
        let m = event.metadata();
        write!(writer, " {:<5} {}: ", m.level().as_str(), m.target())?;
        ctx.field_format().format_fields(writer.by_ref(), event)?;
        writeln!(writer)
    }
}

/// Stellt die Stufe des Protokolls zur Laufzeit um.
pub struct LogControl {
    handle: reload::Handle<LevelFilter, Registry>,
    errors: Arc<ErrorReport>,
}

impl LogControl {
    /// Empfänger für „Protokolldatei nicht beschreibbar“ (einmal je
    /// Fehlerserie). Ein Fehler von vorher wird sofort nachgereicht. Der
    /// Empfänger darf nicht blockieren (er läuft im schreibenden Thread).
    pub fn set_error_notifier(&self, f: Box<dyn Fn(String) + Send + Sync>) {
        self.errors.set_notifier(Arc::from(f));
    }

    pub fn set_level(&self, l: LogLevel) {
        // Fehler nur, wenn der Subscriber nicht mehr existiert.
        let _ = self.handle.modify(|f| *f = l.into());
    }
}

/// Subscriber mit Stufenfilter und Zeilenformat, schreibt nach `writer`.
pub fn subscriber<W: Write + Send + 'static>(
    writer: W,
    level: LogLevel,
) -> (impl Subscriber + Send + Sync + 'static, LogControl) {
    let (filter, handle) = reload::Layer::new(LevelFilter::from(level));
    let errors = Arc::new(ErrorReport::default());
    let sink = Sink {
        inner: Arc::new(Mutex::new(writer)),
        errors: errors.clone(),
    };
    let fmt = tracing_subscriber::fmt::layer()
        .event_format(LineFormat)
        .log_internal_errors(false)
        .with_writer(sink);
    let sub = Registry::default().with(filter).with(fmt);
    (sub, LogControl { handle, errors })
}

/// Startet das Protokoll in `logs_dir` als globalen Subscriber. Ist die
/// Datei nicht nutzbar, kommt `Err` und hamterm läuft ohne Protokolldatei.
pub fn init_logging(logs_dir: &Path, level: LogLevel) -> Result<LogControl, String> {
    let file = RotatingFile::new(logs_dir, LOG_MAX_BYTES, LOG_KEEP).map_err(|e| {
        format!(
            "Protokolldatei in {} nicht nutzbar: {e}",
            logs_dir.display()
        )
    })?;
    let (sub, ctl) = subscriber(file, level);
    tracing::subscriber::set_global_default(sub)
        .map_err(|e| format!("Protokoll nicht gestartet: {e}"))?;
    Ok(ctl)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostics::testing::Capture;
    use std::sync::atomic::AtomicUsize;

    fn log_files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn rotates_at_limit_and_keeps_five() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = RotatingFile::new(dir.path(), 100, LOG_KEEP).unwrap();
        // 40 Zeilen zu 25 Byte: vier Zeilen je Datei, viele Wechsel bei offener Datei.
        for i in 0..40 {
            f.write_all(format!("Zeile {i:02} xxxxxxxxxxxxxx\n").as_bytes())
                .unwrap();
        }
        drop(f);
        assert_eq!(
            log_files(dir.path()),
            vec![
                "hamterm.1.log",
                "hamterm.2.log",
                "hamterm.3.log",
                "hamterm.4.log",
                "hamterm.log"
            ]
        );
        for name in log_files(dir.path()) {
            let len = fs::metadata(dir.path().join(&name)).unwrap().len();
            assert!(len <= 100, "{name}: {len} Byte");
        }
        let read = |n: &str| fs::read_to_string(dir.path().join(n)).unwrap();
        // Neueste Zeilen in hamterm.log, davor hamterm.1.log …
        assert!(read("hamterm.log").contains("Zeile 39"));
        assert!(read("hamterm.1.log").contains("Zeile 35"));
        assert!(read("hamterm.4.log").contains("Zeile 20"));
        assert!(!read("hamterm.4.log").contains("Zeile 19"));
        // Neu geöffnet: Größe der vorhandenen Datei zählt.
        let mut f = RotatingFile::new(dir.path(), 100, LOG_KEEP).unwrap();
        f.write_all(&[b'x'; 90]).unwrap();
        assert_eq!(read("hamterm.log").len(), 90);
        assert!(read("hamterm.1.log").contains("Zeile 39"));
    }

    /// Schreibziel, das immer fehlschlägt, und zählt, wie oft es versucht wurde.
    struct Failing(Arc<AtomicUsize>);

    impl Write for Failing {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err(io::Error::other("Datenträger voll"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("Datenträger voll"))
        }
    }

    #[test]
    fn write_error_does_not_panic() {
        let tries = Arc::new(AtomicUsize::new(0));
        let (sub, _ctl) = subscriber(Failing(tries.clone()), LogLevel::Info);
        tracing::subscriber::with_default(sub, || {
            for i in 0..3 {
                tracing::info!(target: "t", "Zeile {i}");
            }
        });
        // Jede Zeile wurde versucht: der erste Fehler hält nichts an.
        assert_eq!(tries.load(Ordering::Relaxed), 3);

        // Windows: Umbenennen scheitert, weil ein anderes Programm die
        // Zieldatei ohne Freigabe offen hält. Es wird weiter angehängt.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let dir = tempfile::tempdir().unwrap();
            fs::write(dir.path().join("hamterm.1.log"), "alt\n").unwrap();
            let lock = OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(dir.path().join("hamterm.1.log"))
                .unwrap();
            let mut f = RotatingFile::new(dir.path(), 50, LOG_KEEP).unwrap();
            for i in 0..10 {
                f.write_all(format!("Zeile {i} xxxxxxxxxx\n").as_bytes())
                    .unwrap();
            }
            drop(lock);
            let text = fs::read_to_string(dir.path().join(LOG_FILE)).unwrap();
            assert!(
                text.contains("Zeile 0") && text.contains("Zeile 9"),
                "{text}"
            );
            // Gesperrt: wieder freigegeben, klappt der Wechsel beim nächsten Mal.
            for i in 10..30 {
                f.write_all(format!("Zeile {i} xxxxxxxxxx\n").as_bytes())
                    .unwrap();
            }
            let one = fs::read_to_string(dir.path().join("hamterm.1.log")).unwrap();
            assert!(!one.contains("alt"), "{one}");
        }
    }

    /// Schreibziel, das nach Schalter fehlschlägt.
    struct Toggle(Arc<AtomicBool>);

    impl Write for Toggle {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.0.load(Ordering::SeqCst) {
                Err(io::Error::other("Datenträger voll"))
            } else {
                Ok(buf.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn write_error_notifier_gets_one_message_per_streak() {
        let fail = Arc::new(AtomicBool::new(true));
        let (sub, ctl) = subscriber(Toggle(fail.clone()), LogLevel::Debug);
        let got = Arc::new(Mutex::new(Vec::<String>::new()));
        tracing::subscriber::with_default(sub, || {
            // Fehler vor dem Setzen des Empfängers: wird nachgereicht.
            tracing::info!(target: "t", "eins");
            tracing::info!(target: "t", "zwei");
            let g = got.clone();
            ctl.set_error_notifier(Box::new(move |m| {
                g.lock().unwrap().push(m.clone());
                // Wie die Engine: die Meldung landet wieder im Protokoll und
                // scheitert erneut, ohne Schleife.
                tracing::debug!(target: "t", "{m}");
            }));
            assert_eq!(got.lock().unwrap().len(), 1);
            for i in 0..5 {
                tracing::info!(target: "t", "weiter {i}");
            }
            assert_eq!(got.lock().unwrap().len(), 1, "einmal je Fehlerserie");
            // Nach erfolgreichem Schreiben gilt ein neuer Fehler als neue Serie.
            fail.store(false, Ordering::SeqCst);
            tracing::info!(target: "t", "geht wieder");
            fail.store(true, Ordering::SeqCst);
            tracing::info!(target: "t", "wieder kaputt");
            tracing::info!(target: "t", "noch kaputt");
        });
        let got = got.lock().unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[0].contains("Datenträger voll"), "{}", got[0]);
    }

    /// Windows: eine gesperrte Datei in der Mitte stoppt das Weiterschieben;
    /// `hamterm.1.log` geht dabei nicht verloren.
    #[cfg(windows)]
    #[test]
    fn locked_middle_file_keeps_first_rotation() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("hamterm.1.log"), "eins\n").unwrap();
        fs::write(dir.path().join("hamterm.2.log"), "zwei\n").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(dir.path().join("hamterm.2.log"))
            .unwrap();
        let mut f = RotatingFile::new(dir.path(), 50, LOG_KEEP).unwrap();
        for i in 0..10 {
            f.write_all(format!("Zeile {i} xxxxxxxxxx\n").as_bytes())
                .unwrap();
        }
        let read = |n: &str| fs::read_to_string(dir.path().join(n)).unwrap();
        assert_eq!(read("hamterm.1.log"), "eins\n");
        let text = read(LOG_FILE);
        assert!(
            text.contains("Zeile 0") && text.contains("Zeile 9"),
            "{text}"
        );
        drop(lock);
        assert_eq!(read("hamterm.2.log"), "zwei\n");
    }

    #[test]
    fn level_filter_switches_at_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let file = RotatingFile::new(dir.path(), LOG_MAX_BYTES, LOG_KEEP).unwrap();
        let (sub, ctl) = subscriber(file, LogLevel::Info);
        tracing::subscriber::with_default(sub, || {
            tracing::debug!(target: "t", "eins");
            tracing::info!(target: "t", "zwei");
            ctl.set_level(LogLevel::Debug);
            tracing::debug!(target: "t", "drei");
            ctl.set_level(LogLevel::Error);
            tracing::warn!(target: "t", "vier");
            tracing::error!(target: "t", "fünf");
        });
        let text = fs::read_to_string(dir.path().join(LOG_FILE)).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(lines[0].ends_with(" INFO  t: zwei"), "{text}");
        assert!(lines[1].ends_with(" DEBUG t: drei"), "{text}");
        assert!(lines[2].ends_with(" ERROR t: fünf"), "{text}");
        // RFC3339 mit Millisekunden und Abweichung: 2026-11-23T21:01:30.216+01:00
        let time = lines[0].split(' ').next().unwrap();
        assert!(chrono::DateTime::parse_from_rfc3339(time).is_ok(), "{time}");
        assert_eq!(time.len(), 29, "{time}");
    }

    #[test]
    fn capture_sees_lines() {
        let cap = Capture::default();
        let (sub, _ctl) = subscriber(cap.clone(), LogLevel::Info);
        tracing::subscriber::with_default(sub, || tracing::info!(target: "t", "hallo"));
        assert!(cap.text().ends_with(" INFO  t: hallo\n"), "{}", cap.text());
    }
}
