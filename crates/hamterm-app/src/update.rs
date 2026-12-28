//! Hinweis auf neue Versionen: fragt die Releases von hamterm auf GitHub ab.
//!
//! Es wird nur nachgesehen, nie heruntergeladen oder installiert. Ohne
//! Bestätigung des Hinweises beim ersten Start gibt es keine selbsttätige
//! Abfrage. Gesendet werden weder Rufzeichen noch Version.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

use crate::tiles::{Clock, Fetch, FetchError};

pub const UPDATE_FILE: &str = "update.json";
/// Neuestes Release (ohne Entwürfe und Vorabversionen).
pub const LATEST_URL: &str = "https://api.github.com/repos/OE2WAO/hamterm/releases/latest";
/// Seite eines Releases; das Tag kommt dahinter.
const RELEASE_PAGE: &str = "https://github.com/OE2WAO/hamterm/releases/tag/";
/// Mindestabstand selbsttätiger Abfragen.
pub const CHECK_INTERVAL_MS: i64 = 24 * 60 * 60 * 1000;
/// Obergrenze für den Text der Neuerungen (Zeichen).
const NOTES_MAX: usize = 20_000;

/// Fehler einer Abfrage (Schlüssel der Oberflächentexte).
pub const ERR_OFFLINE: &str = "upd_err_offline";
pub const ERR_ANSWER: &str = "upd_err_answer";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Ohne „v“, z. B. „0.10.0“.
    pub version: String,
    /// Neuerungen (Abschnitt aus dem CHANGELOG, Markdown).
    pub notes: String,
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    acknowledged: bool,
    last_ok_ms: Option<i64>,
    latest: Option<Release>,
    skipped: Option<String>,
}

/// Stand für die Oberfläche.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpdateStatus {
    /// Hinweis zur Abfrage beim ersten Start beantwortet.
    pub acknowledged: bool,
    pub last_ok_ms: Option<i64>,
    /// Neuere Version als die laufende; sonst `None`.
    pub newer: Option<Release>,
    /// `newer` wurde übersprungen (kein Hinweis in der Titelleiste).
    pub skipped: bool,
}

struct Inner {
    saved: Saved,
    /// Letzter Versuch seit dem Programmstart, auch ein gescheiterter.
    last_try_ms: Option<i64>,
}

pub struct Updates {
    path: PathBuf,
    current: String,
    fetch: Box<dyn Fetch>,
    clock: Box<dyn Clock>,
    inner: Mutex<Inner>,
    /// Nur eine Abfrage zugleich; der Stand bleibt dabei lesbar.
    running: Mutex<()>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// „v0.10.0“ oder „0.10.0“; alles andere ist keine Version.
fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
    let mut out = [0; 3];
    for o in &mut out {
        let p = parts.next()?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *o = p.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Antwort von GitHub. Die Adresse wird aus dem geprüften Tag gebildet und
/// nie aus der Antwort übernommen.
fn parse_release(body: &[u8]) -> Option<Release> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        #[serde(default)]
        body: Option<String>,
    }
    let a: Answer = serde_json::from_slice(body).ok()?;
    let [x, y, z] = parse_version(&a.tag_name)?;
    Some(Release {
        version: format!("{x}.{y}.{z}"),
        notes: a
            .body
            .unwrap_or_default()
            .replace("\r\n", "\n")
            .chars()
            .take(NOTES_MAX)
            .collect(),
        url: format!("{RELEASE_PAGE}{}", a.tag_name),
    })
}

/// Seit `last` ist der Mindestabstand um (oder die Uhr wurde zurückgestellt).
fn due(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|l| !(0..CHECK_INTERVAL_MS).contains(&(now - l)))
}

impl Updates {
    pub fn new(
        data_dir: &Path,
        current: &str,
        fetch: Box<dyn Fetch>,
        clock: Box<dyn Clock>,
    ) -> Self {
        let path = data_dir.join(UPDATE_FILE);
        let saved = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Updates {
            path,
            current: current.to_string(),
            fetch,
            clock,
            inner: Mutex::new(Inner {
                saved,
                last_try_ms: None,
            }),
            running: Mutex::new(()),
        }
    }

    fn now_ms(&self) -> i64 {
        self.clock
            .now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    pub fn status(&self) -> UpdateStatus {
        let g = lock(&self.inner);
        let newer = g
            .saved
            .latest
            .clone()
            .filter(|r| is_newer(&r.version, &self.current));
        UpdateStatus {
            acknowledged: g.saved.acknowledged,
            last_ok_ms: g.saved.last_ok_ms,
            skipped: newer
                .as_ref()
                .is_some_and(|r| g.saved.skipped.as_ref() == Some(&r.version)),
            newer,
        }
    }

    /// Hinweis zur Abfrage beantwortet.
    pub fn acknowledge(&self) -> UpdateStatus {
        self.change(|s| s.acknowledged = true)
    }

    /// Version überspringen bzw. (`None`) wieder anzeigen.
    pub fn skip(&self, version: Option<String>) -> UpdateStatus {
        self.change(|s| s.skipped = version)
    }

    fn change(&self, f: impl FnOnce(&mut Saved)) -> UpdateStatus {
        {
            let mut g = lock(&self.inner);
            f(&mut g.saved);
            // Nicht gespeichert: gilt trotzdem bis zum Programmende.
            let written = serde_json::to_vec(&g.saved)
                .map_err(|e| e.to_string())
                .and_then(|j| crate::tabs::write_atomic(&self.path, &j));
            if let Err(e) = written {
                tracing::warn!("Stand der Updateprüfung nicht gespeichert: {e}");
            }
        }
        self.status()
    }

    /// Selbsttätige Abfrage: nur nach bestätigtem Hinweis, wenn eingeschaltet
    /// und fällig. Fehler bleiben still (ohne Internet oder nur im HAMNET).
    pub fn check_auto(&self, enabled: bool) -> UpdateStatus {
        let now = self.now_ms();
        let wanted = {
            let g = lock(&self.inner);
            enabled
                && g.saved.acknowledged
                && due(g.saved.last_ok_ms, now)
                && due(g.last_try_ms, now)
        };
        if wanted {
            if let Err(e) = self.check_now() {
                tracing::info!("Updateprüfung nicht möglich ({e})");
            }
        }
        self.status()
    }

    /// Abfrage auf Wunsch („Jetzt prüfen“).
    pub fn check_now(&self) -> Result<UpdateStatus, String> {
        let _one = lock(&self.running);
        let now = self.now_ms();
        lock(&self.inner).last_try_ms = Some(now);
        let body = self.fetch.fetch(LATEST_URL).map_err(|e| {
            tracing::info!("Abfrage der Releases gescheitert: {e:?}");
            match e {
                FetchError::Http(_) | FetchError::TooLarge => ERR_ANSWER,
                FetchError::Timeout | FetchError::Other(_) => ERR_OFFLINE,
            }
        })?;
        let release = parse_release(&body).ok_or(ERR_ANSWER)?;
        Ok(self.change(|s| {
            s.last_ok_ms = Some(now);
            s.latest = Some(release);
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    const DAY: u64 = 24 * 60 * 60;

    #[derive(Clone)]
    struct Net {
        calls: Arc<AtomicUsize>,
        answer: Arc<Mutex<Result<Vec<u8>, FetchError>>>,
    }
    impl Fetch for Net {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            assert_eq!(url, LATEST_URL);
            self.calls.fetch_add(1, Ordering::SeqCst);
            lock(&self.answer).clone()
        }
    }
    #[derive(Clone)]
    struct Time(Arc<Mutex<u64>>);
    impl Clock for Time {
        fn now(&self) -> SystemTime {
            UNIX_EPOCH + Duration::from_secs(*lock(&self.0))
        }
    }

    fn release(tag: &str) -> Result<Vec<u8>, FetchError> {
        Ok(serde_json::to_vec(&serde_json::json!({
            "tag_name": tag,
            "html_url": "https://example.org/falsch",
            "body": "### Neu\r\n- **Eins:** Text"
        }))
        .unwrap())
    }

    struct Setup {
        dir: tempfile::TempDir,
        net: Net,
        time: Time,
    }
    impl Setup {
        fn new(tag: &str) -> Self {
            Setup {
                dir: tempfile::tempdir().unwrap(),
                net: Net {
                    calls: Arc::default(),
                    answer: Arc::new(Mutex::new(release(tag))),
                },
                time: Time(Arc::new(Mutex::new(1_000 * DAY))),
            }
        }
        fn start(&self, current: &str) -> Updates {
            Updates::new(
                self.dir.path(),
                current,
                Box::new(self.net.clone()),
                Box::new(self.time.clone()),
            )
        }
        fn calls(&self) -> usize {
            self.net.calls.load(Ordering::SeqCst)
        }
        fn later(&self, secs: u64) {
            *lock(&self.time.0) += secs;
        }
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("v1.0.0", "0.99.9"));
        assert!(!is_newer("0.9.9", "0.10.0"));
        assert!(!is_newer("0.10.0", "0.10.0"));
        for bad in ["", "1.0", "1.0.0.0", "1.0.0-rc1", "1.+2.0", "x"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn no_automatic_query_before_the_notice_is_answered_or_when_off() {
        let s = Setup::new("v0.11.0");
        let u = s.start("0.10.0");
        assert!(!u.check_auto(true).acknowledged);
        assert_eq!(s.calls(), 0);
        u.acknowledge();
        u.check_auto(false);
        assert_eq!(s.calls(), 0);
        let st = u.check_auto(true);
        assert_eq!(s.calls(), 1);
        let r = st.newer.unwrap();
        assert_eq!(r.version, "0.11.0");
        assert_eq!(r.notes, "### Neu\n- **Eins:** Text");
        // Adresse nie aus der Antwort.
        assert_eq!(
            r.url,
            "https://github.com/OE2WAO/hamterm/releases/tag/v0.11.0"
        );
    }

    #[test]
    fn at_most_one_query_per_day_across_restarts() {
        let s = Setup::new("v0.11.0");
        let u = s.start("0.10.0");
        u.acknowledge();
        u.check_auto(true);
        s.later(DAY - 1);
        u.check_auto(true);
        // Neustart: Stand, Bestätigung und Zeitpunkt bleiben.
        let u = s.start("0.10.0");
        assert!(u.check_auto(true).newer.is_some());
        assert_eq!(s.calls(), 1);
        s.later(1);
        u.check_auto(true);
        assert_eq!(s.calls(), 2);
        // Uhr zurückgestellt: nicht für immer still.
        *lock(&s.time.0) = 10 * DAY;
        u.check_auto(true);
        assert_eq!(s.calls(), 3);
    }

    #[test]
    fn failed_automatic_query_is_silent_and_waits_until_next_start() {
        let s = Setup::new("v0.11.0");
        *lock(&s.net.answer) = Err(FetchError::Timeout);
        let u = s.start("0.10.0");
        u.acknowledge();
        assert_eq!(u.check_auto(true).last_ok_ms, None);
        s.later(3600);
        u.check_auto(true);
        assert_eq!(s.calls(), 1);
        *lock(&s.net.answer) = release("v0.11.0");
        assert!(s.start("0.10.0").check_auto(true).newer.is_some());
        assert_eq!(s.calls(), 2);
    }

    #[test]
    fn manual_query_reports_errors_and_keeps_the_known_release() {
        let s = Setup::new("v0.11.0");
        let u = s.start("0.10.0");
        // Auf Wunsch auch ohne bestätigten Hinweis.
        assert!(u.check_now().unwrap().newer.is_some());
        for (answer, key) in [
            (Err(FetchError::Other("dns".into())), ERR_OFFLINE),
            (Err(FetchError::Http(403)), ERR_ANSWER),
            (Ok(b"<html>".to_vec()), ERR_ANSWER),
            (release("../../x"), ERR_ANSWER),
        ] {
            *lock(&s.net.answer) = answer;
            assert_eq!(u.check_now().unwrap_err(), key);
            assert!(u.status().newer.is_some());
        }
    }

    #[test]
    fn skipping_covers_one_version_and_can_be_undone() {
        let s = Setup::new("v0.11.0");
        let u = s.start("0.10.0");
        u.check_now().unwrap();
        assert!(u.skip(Some("0.11.0".into())).skipped);
        assert!(s.start("0.10.0").status().skipped);
        assert!(!u.skip(None).skipped);
        u.skip(Some("0.11.0".into()));
        *lock(&s.net.answer) = release("v0.12.0");
        let st = u.check_now().unwrap();
        assert!(!st.skipped && st.newer.is_some());
        // Nach dem Aktualisieren ist nichts mehr offen.
        assert_eq!(s.start("0.12.0").status().newer, None);
    }

    #[test]
    fn damaged_state_file_starts_fresh() {
        let s = Setup::new("v0.11.0");
        std::fs::write(s.dir.path().join(UPDATE_FILE), "{kaputt").unwrap();
        assert!(!s.start("0.10.0").status().acknowledged);
    }
}
