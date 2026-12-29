//! Kartenkacheln: Ablage `root/<map>/<z>/<x>/<y>.<ext>` und Abruf von den
//! eingeschalteten Quellen einer Karte (der Reihe nach). Alles blockierend
//! (std-Threads); die Brücke ruft es über `spawn_blocking` auf.
//!
//! Rücksicht auf fremde Kachelserver: höchstens zwei gleichzeitige Abrufe je
//! Server, eigene Programmkennung, Ablage wird genutzt, Neuladen höchstens
//! 400 Kacheln auf einmal. Ein Server mit Zeitüberschreitung oder
//! Verbindungsfehler wird zwei Minuten übersprungen.
//!
//! Zeiten: Änderungszeit (mtime) = Zeitpunkt des Ladens (für „älter als
//! `refresh_days`“), Zugriffszeit (atime) = letzte Benutzung (für das
//! Aufräumen); beide setzt hamterm selbst über die eingestellte Uhr.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, FileTimes, OpenOptions};
use std::io::{Read, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, Weak};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::aprs_settings::{MapDef, MapSettings};

/// Höchstens so viele gleichzeitige Abrufe je Server.
pub const HOST_PARALLEL: u32 = 2;
/// So lange wird ein Server nach Zeitüberschreitung/Verbindungsfehler übersprungen.
pub const SKIP_FOR: Duration = Duration::from_secs(120);
/// So lange wird eine Kachel, die eine Quelle nicht hat (404/410), dort nicht
/// erneut angefragt (außer über „Neu laden“).
pub const ABSENT_FOR: Duration = Duration::from_secs(600);
/// Höchstzahl gemerkter fehlender Kacheln; darüber wird die Liste geleert.
const ABSENT_MAX: usize = 20_000;
/// Höchstzahl Kacheln je Neuladen.
pub const RELOAD_MAX: u64 = 400;
/// Verbindungsaufbau bzw. gesamter Abruf.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(10);
/// Meldung, wenn schon ein Neuladen läuft.
pub const RELOAD_BUSY: &str = "Neuladen läuft bereits";

/// Größte angenommene Kachel.
const BODY_MAX: u64 = 4 * 1024 * 1024;
/// Größte Zoomstufe überhaupt (Schutz vor unsinnigen Einstellungen).
const ZOOM_LIMIT: u8 = 22;
/// Zugriffszeit nur auffrischen, wenn sie älter ist (spart Schreibzugriffe).
const TOUCH_AFTER: Duration = Duration::from_secs(3600);
/// Weitere Versuche, eine Kachel zu ersetzen, und Pause dazwischen.
const REPLACE_TRIES: u32 = 5;
const REPLACE_WAIT: Duration = Duration::from_millis(20);
/// Höchstzahl wartender Hintergrund-Erneuerungen.
const QUEUE_MAX: usize = 1000;
/// Gleichzeitige Abrufe beim Neuladen.
const RELOAD_WORKERS: usize = 2;

/// Eine Kachel einer Karte.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub map: String,
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

/// `Miss` = keine Kachel in der Ablage und keine Quelle lieferte sie.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileResult {
    Hit(Vec<u8>),
    Miss,
}

/// Zustand für die Kartenleiste (angezeigte Karte).
#[derive(Clone, Debug, Serialize)]
pub struct TileStatus {
    pub map: String,
    /// Server, von dem zuletzt eine Kachel kam.
    pub source: Option<String>,
    /// Abrufe in Arbeit plus wartende Erneuerungen.
    pub pending: u32,
    /// Keine eingeschaltete Quelle oder alle gerade übersprungen.
    pub offline: bool,
}

/// Fehler eines Abrufs. `Timeout`, `Other` (Verbindungsfehler) und die
/// Überlastmeldungen `Http(429)`/`Http(503)` sperren den Server für
/// [`SKIP_FOR`], andere `Http` (auch abgelehnte Weiterleitung) und
/// `TooLarge` nicht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Timeout,
    Http(u16),
    /// Antwort größer als die größte angenommene Kachel.
    TooLarge,
    Other(String),
}

/// Lädt eine URL (blockierend).
pub trait Fetch: Send + Sync {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, FetchError>;
}

/// Uhr (für Tests austauschbar).
pub trait Clock: Send + Sync {
    fn now(&self) -> SystemTime;
}

/// Systemuhr.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

/// Höchstzahl gefolgter Weiterleitungen (nur zum selben Server).
const REDIRECTS_MAX: usize = 2;

/// Abruf über HTTP(S) mit `ureq` (rustls). Weiterleitungen folgt hamterm
/// selbst und nur zum selben Server (Wechsel http → https erlaubt), damit
/// Grenze je Server, Sperre und ausgeschaltete Quellen nicht umgangen werden.
pub struct UreqFetch {
    agent: ureq::Agent,
}

impl UreqFetch {
    pub fn new(version: &str) -> Self {
        Self::with_user_agent(&format!("hamterm/{version}"))
    }

    pub fn with_user_agent(user_agent: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(CONNECT_TIMEOUT)
            .timeout(TOTAL_TIMEOUT)
            .redirects(0)
            .user_agent(user_agent)
            .build();
        UreqFetch { agent }
    }
}

fn is_timeout(e: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur = Some(e);
    while let Some(err) = cur {
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
            ) {
                return true;
            }
        }
        cur = err.source();
    }
    false
}

/// Weiterleitung erlaubt: gleicher Server (Host und angegebener Port),
/// Schema http oder https.
fn same_server(from: &url::Url, to: &url::Url) -> bool {
    matches!(to.scheme(), "http" | "https")
        && from.host_str().is_some()
        && from.host_str() == to.host_str()
        && from.port() == to.port()
}

impl Fetch for UreqFetch {
    fn fetch(&self, url: &str) -> Result<Vec<u8>, FetchError> {
        let mut current = url::Url::parse(url).map_err(|e| FetchError::Other(e.to_string()))?;
        // Gesamtzeit gilt über alle Weiterleitungen.
        let deadline = Instant::now() + TOTAL_TIMEOUT;
        let mut redirects = 0;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|d| !d.is_zero())
                .ok_or(FetchError::Timeout)?;
            let resp = match self.agent.request_url("GET", &current).timeout(left).call() {
                Ok(resp) => resp,
                Err(ureq::Error::Status(code, _)) => return Err(FetchError::Http(code)),
                Err(ureq::Error::Transport(t)) => {
                    return Err(if is_timeout(&t) {
                        FetchError::Timeout
                    } else {
                        FetchError::Other(t.to_string())
                    });
                }
            };
            let status = resp.status();
            if (300..400).contains(&status) {
                let next = resp
                    .header("location")
                    .and_then(|l| current.join(l).ok())
                    .filter(|n| same_server(&current, n));
                match next {
                    Some(n) if redirects < REDIRECTS_MAX => {
                        redirects += 1;
                        current = n;
                        continue;
                    }
                    _ => {
                        tracing::debug!(
                            "Weiterleitung von {current} nicht gefolgt (HTTP {status})"
                        );
                        return Err(FetchError::Http(status));
                    }
                }
            }
            let mut body = Vec::new();
            resp.into_reader()
                .take(BODY_MAX + 1)
                .read_to_end(&mut body)
                .map_err(|e| {
                    if is_timeout(&e) {
                        FetchError::Timeout
                    } else {
                        FetchError::Other(e.to_string())
                    }
                })?;
            if body.len() as u64 > BODY_MAX {
                return Err(FetchError::TooLarge);
            }
            return Ok(body);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Karten-Id: `[a-z0-9_-]+`.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// PNG- oder JPEG-Signatur.
fn is_image(b: &[u8]) -> bool {
    b.starts_with(b"\x89PNG\r\n\x1a\n") || b.starts_with(&[0xff, 0xd8, 0xff])
}

/// Server einer URL-Vorlage (`host`, mit Port nur wenn angegeben).
fn host_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    let host = u
        .host_str()
        .filter(|h| !h.is_empty() && !h.contains(['{', '}']))?;
    Some(match u.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    })
}

fn fill(template: &str, z: u8, x: u32, y: u32) -> String {
    template
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string())
}

/// Belegte Abrufplätze je Server.
struct HostSlots {
    busy: Mutex<HashMap<String, u32>>,
    cv: Condvar,
}

struct SlotGuard<'a> {
    slots: &'a HostSlots,
    host: String,
}

impl HostSlots {
    fn acquire(&self, host: &str) -> SlotGuard<'_> {
        let mut busy = lock(&self.busy);
        while busy.get(host).copied().unwrap_or(0) >= HOST_PARALLEL {
            busy = self.cv.wait(busy).unwrap_or_else(|e| e.into_inner());
        }
        *busy.entry(host.to_string()).or_insert(0) += 1;
        SlotGuard {
            slots: self,
            host: host.to_string(),
        }
    }
}

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        let mut busy = lock(&self.slots.busy);
        if let Some(n) = busy.get_mut(&self.host) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                busy.remove(&self.host);
            }
        }
        self.slots.cv.notify_all();
    }
}

/// Zählt laufende Abrufe.
struct InFlight<'a>(&'a AtomicU32);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Sperre für „nur ein Neuladen gleichzeitig“.
struct ReloadGuard<'a>(&'a AtomicBool);

impl Drop for ReloadGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Warteschlange der Hintergrund-Erneuerungen (ohne Doppelte; `queued`
/// enthält auch die gerade bearbeitete Kachel).
#[derive(Default)]
struct QueueState {
    items: VecDeque<TileKey>,
    queued: HashSet<TileKey>,
    closed: bool,
}

#[derive(Default)]
struct RefreshQueue {
    state: Mutex<QueueState>,
    cv: Condvar,
}

/// Aufgelöste Karte für eine Zoomstufe (geprüft).
struct MapCtx {
    id: String,
    z: u8,
    ext: String,
    /// Eingeschaltete URL-Vorlagen in Reihenfolge.
    sources: Vec<String>,
    refresh_days: u32,
}

impl MapCtx {
    /// Pfad der Kachel; `None`, wenn x oder y außerhalb der Zoomstufe liegen.
    fn path(&self, root: &Path, x: u32, y: u32) -> Option<PathBuf> {
        let n = 1u64 << self.z;
        if u64::from(x) >= n || u64::from(y) >= n {
            return None;
        }
        Some(
            root.join(&self.id)
                .join(self.z.to_string())
                .join(x.to_string())
                .join(format!("{y}.{}", self.ext)),
        )
    }
}

/// Kachelablage mit Abruf. Über `Arc` zwischen Threads teilbar.
pub struct Tiles {
    root: PathBuf,
    settings: RwLock<MapSettings>,
    fetcher: Arc<dyn Fetch>,
    clock: Arc<dyn Clock>,
    slots: HostSlots,
    /// Server -> übersprungen bis.
    skipped: Mutex<HashMap<String, SystemTime>>,
    /// Kachel-URL, die die Quelle nicht hat -> nicht erneut anfragen bis.
    absent: Mutex<HashMap<String, SystemTime>>,
    /// Karten-Id -> Server der zuletzt geladenen Kachel.
    last_source: Mutex<HashMap<String, String>>,
    in_flight: AtomicU32,
    reloading: AtomicBool,
    queue: Arc<RefreshQueue>,
}

impl Tiles {
    /// Mit HTTP-Abruf (`User-Agent: hamterm/<version>`) und Systemuhr.
    pub fn new(root: PathBuf, settings: MapSettings, version: &str) -> Arc<Tiles> {
        Self::with_parts(
            root,
            settings,
            Arc::new(UreqFetch::new(version)),
            Arc::new(SystemClock),
        )
    }

    /// Mit eigenem Abruf und eigener Uhr; startet den Erneuerungs-Thread.
    pub fn with_parts(
        root: PathBuf,
        settings: MapSettings,
        fetcher: Arc<dyn Fetch>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Tiles> {
        let queue = Arc::new(RefreshQueue::default());
        let tiles = Arc::new(Tiles {
            root,
            settings: RwLock::new(settings),
            fetcher,
            clock,
            slots: HostSlots {
                busy: Mutex::new(HashMap::new()),
                cv: Condvar::new(),
            },
            skipped: Mutex::new(HashMap::new()),
            absent: Mutex::new(HashMap::new()),
            last_source: Mutex::new(HashMap::new()),
            in_flight: AtomicU32::new(0),
            reloading: AtomicBool::new(false),
            queue: queue.clone(),
        });
        let weak = Arc::downgrade(&tiles);
        let spawned = std::thread::Builder::new()
            .name("hamterm-tiles".into())
            .spawn(move || refresh_worker(queue, weak));
        if let Err(e) = spawned {
            tracing::warn!("Kachel-Erneuerung nicht gestartet: {e}");
        }
        tiles
    }

    pub fn set_settings(&self, s: MapSettings) {
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = s;
    }

    fn settings(&self) -> MapSettings {
        self.settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Karte `map` in Zoomstufe `z`, nur wenn Id gültig, Karte vorhanden,
    /// Endung png/jpg und `z` erlaubt.
    fn lookup(&self, map: &str, z: u8) -> Option<MapCtx> {
        if !valid_id(map) {
            return None;
        }
        let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
        let def: &MapDef = s.maps.iter().find(|m| m.id == map)?;
        if (def.ext != "png" && def.ext != "jpg") || z > def.max_zoom || z > ZOOM_LIMIT {
            return None;
        }
        Some(MapCtx {
            id: def.id.clone(),
            z,
            ext: def.ext.clone(),
            sources: def
                .sources
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.url.clone())
                .collect(),
            refresh_days: s.refresh_days,
        })
    }

    /// Blockierend: aus der Ablage, sonst von den Quellen der Reihe nach.
    pub fn get(&self, key: &TileKey) -> TileResult {
        let Some(ctx) = self.lookup(&key.map, key.z) else {
            return TileResult::Miss;
        };
        let Some(path) = ctx.path(&self.root, key.x, key.y) else {
            return TileResult::Miss;
        };
        if let Some((bytes, loaded)) = self.read_cached(&path) {
            let max_age = Duration::from_secs(u64::from(ctx.refresh_days) * 86_400);
            let old = self
                .clock
                .now()
                .duration_since(loaded)
                .is_ok_and(|age| age > max_age);
            if ctx.refresh_days > 0 && !ctx.sources.is_empty() && old {
                self.enqueue(key.clone());
            }
            return TileResult::Hit(bytes);
        }
        match self.fetch_sources(&ctx, key.x, key.y, false) {
            Some(bytes) => {
                self.store(&path, &bytes);
                TileResult::Hit(bytes)
            }
            None => TileResult::Miss,
        }
    }

    /// Lädt alle Kacheln `xs` × `ys` in Zoomstufe `z` neu; überschreibt nur bei
    /// Erfolg. Liefert (neu, fehlgeschlagen).
    pub fn reload(
        &self,
        map: &str,
        z: u8,
        xs: RangeInclusive<u32>,
        ys: RangeInclusive<u32>,
    ) -> Result<(u32, u32), String> {
        let span = |r: &RangeInclusive<u32>| {
            if r.is_empty() {
                0
            } else {
                u64::from(*r.end() - *r.start()) + 1
            }
        };
        let count = span(&xs).saturating_mul(span(&ys));
        if count > RELOAD_MAX {
            return Err(format!(
                "Ausschnitt zu groß: {count} Kacheln (höchstens {RELOAD_MAX})"
            ));
        }
        let ctx = self
            .lookup(map, z)
            .ok_or_else(|| format!("Karte „{map}“ in Zoomstufe {z} nicht vorhanden"))?;
        if self
            .reloading
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(RELOAD_BUSY.into());
        }
        let _guard = ReloadGuard(&self.reloading);
        let coords: Vec<(u32, u32)> = xs.flat_map(|x| ys.clone().map(move |y| (x, y))).collect();
        let next = AtomicUsize::new(0);
        let (new, failed) = (AtomicU32::new(0), AtomicU32::new(0));
        std::thread::scope(|sc| {
            for _ in 0..RELOAD_WORKERS {
                sc.spawn(|| {
                    while let Some(&(x, y)) = coords.get(next.fetch_add(1, Ordering::SeqCst)) {
                        let done = ctx.path(&self.root, x, y).and_then(|p| {
                            let bytes = self.fetch_sources(&ctx, x, y, true)?;
                            self.store(&p, &bytes);
                            Some(())
                        });
                        match done {
                            Some(()) => new.fetch_add(1, Ordering::SeqCst),
                            None => failed.fetch_add(1, Ordering::SeqCst),
                        };
                    }
                });
            }
        });
        Ok((new.into_inner(), failed.into_inner()))
    }

    /// Lädt Kachel 0/0/0 der URL-Vorlage; liefert die Dauer in ms.
    pub fn check_source(&self, url: &str) -> Result<u32, String> {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("URL braucht http:// oder https://".into());
        }
        let host = host_of(url).ok_or_else(|| format!("URL „{url}“ ungültig"))?;
        let _slot = self.slots.acquire(&host);
        let start = Instant::now();
        let res = self.fetcher.fetch(&fill(url, 0, 0, 0));
        let ms = u32::try_from(start.elapsed().as_millis()).unwrap_or(u32::MAX);
        match res {
            Ok(b) if is_image(&b) => Ok(ms),
            Ok(_) => Err("Antwort ist kein Bild (PNG/JPEG)".into()),
            Err(FetchError::Timeout) => Err("Zeitüberschreitung".into()),
            Err(FetchError::Http(c)) => Err(format!("HTTP {c}")),
            Err(FetchError::TooLarge) => Err("Kachel zu groß".into()),
            Err(FetchError::Other(e)) => Err(e),
        }
    }

    /// Größe der Ablage in Bytes.
    pub fn usage_bytes(&self) -> u64 {
        let mut files = Vec::new();
        walk(&self.root, &mut files);
        files.iter().map(|f| f.size).sum()
    }

    /// Leert die Ablage einer Karte oder (`None`) ganz.
    pub fn clear(&self, map: Option<&str>) -> Result<(), String> {
        let err = |e: std::io::Error| format!("Ablage leeren: {e}");
        match map {
            Some(id) => {
                if !valid_id(id) {
                    return Err(format!("Karten-Id „{id}“ ungültig"));
                }
                let dir = self.root.join(id);
                if dir.is_dir() {
                    fs::remove_dir_all(&dir).map_err(err)?;
                }
            }
            None => {
                let Ok(entries) = fs::read_dir(&self.root) else {
                    return Ok(());
                };
                for e in entries.flatten() {
                    let p = e.path();
                    match e.file_type() {
                        Ok(t) if t.is_dir() => fs::remove_dir_all(&p).map_err(err)?,
                        Ok(_) => fs::remove_file(&p).map_err(err)?,
                        Err(e) => return Err(err(e)),
                    }
                }
            }
        }
        Ok(())
    }

    /// Hält die Größengrenze ein: löscht die am längsten nicht benutzten
    /// Kacheln (Zugriffszeit, ersatzweise Ladezeit).
    pub fn cleanup(&self) {
        let limit = u64::from(self.settings().cache_max_mb) * 1024 * 1024;
        if limit == 0 {
            return;
        }
        let mut files = Vec::new();
        walk(&self.root, &mut files);
        let mut total: u64 = files.iter().map(|f| f.size).sum();
        if total <= limit {
            return;
        }
        files.sort_by_key(|f| f.used);
        for f in files {
            if total <= limit {
                break;
            }
            match fs::remove_file(&f.path) {
                Ok(()) => total = total.saturating_sub(f.size),
                Err(e) => tracing::debug!("Kachel {:?} nicht gelöscht: {e}", f.path),
            }
        }
    }

    /// Zustand der angezeigten Karte.
    pub fn status(&self) -> TileStatus {
        let s = self.settings();
        let enabled: Vec<String> = s
            .maps
            .iter()
            .find(|m| m.id == s.active)
            .map(|m| {
                m.sources
                    .iter()
                    .filter(|x| x.enabled)
                    .map(|x| x.url.clone())
                    .collect()
            })
            .unwrap_or_default();
        let offline = enabled
            .iter()
            .all(|u| host_of(u).is_none_or(|h| self.is_skipped(&h)));
        let queued = lock(&self.queue.state).items.len();
        TileStatus {
            source: lock(&self.last_source).get(&s.active).cloned(),
            map: s.active,
            pending: self
                .in_flight
                .load(Ordering::SeqCst)
                .saturating_add(u32::try_from(queued).unwrap_or(u32::MAX)),
            offline,
        }
    }

    fn is_skipped(&self, host: &str) -> bool {
        let now = self.clock.now();
        let mut sk = lock(&self.skipped);
        match sk.get(host) {
            Some(until) if *until > now => true,
            Some(_) => {
                sk.remove(host);
                false
            }
            None => false,
        }
    }

    fn skip(&self, host: &str) {
        let until = self.clock.now() + SKIP_FOR;
        lock(&self.skipped).insert(host.to_string(), until);
        tracing::info!(
            "Kachelserver {host} wird {} s übersprungen",
            SKIP_FOR.as_secs()
        );
    }

    /// Ist die URL-Vorlage in den aktuellen Einstellungen noch eingeschaltet?
    /// (Während eines Neuladens kann sie ausgeschaltet werden.)
    fn still_enabled(&self, map: &str, tpl: &str) -> bool {
        let s = self.settings.read().unwrap_or_else(|e| e.into_inner());
        s.maps
            .iter()
            .filter(|m| m.id == map)
            .flat_map(|m| &m.sources)
            .any(|src| src.enabled && src.url == tpl)
    }

    /// Hat die Quelle diese Kachel-URL vor Kurzem nicht gehabt?
    fn is_absent(&self, url: &str) -> bool {
        let now = self.clock.now();
        let mut a = lock(&self.absent);
        match a.get(url) {
            Some(until) if *until > now => true,
            Some(_) => {
                a.remove(url);
                false
            }
            None => false,
        }
    }

    fn mark_absent(&self, url: String) {
        let until = self.clock.now() + ABSENT_FOR;
        let mut a = lock(&self.absent);
        if a.len() >= ABSENT_MAX {
            a.clear();
        }
        a.insert(url, until);
    }

    /// Eingeschaltete Quellen der Reihe nach; erste Antwort mit Bilddaten.
    /// `force` („Neu laden“) fragt auch Kacheln an, die als fehlend gemerkt sind.
    fn fetch_sources(&self, ctx: &MapCtx, x: u32, y: u32, force: bool) -> Option<Vec<u8>> {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let _count = InFlight(&self.in_flight);
        for tpl in &ctx.sources {
            let Some(host) = host_of(tpl) else {
                tracing::debug!("Kachelquelle „{tpl}“ ohne gültigen Server übergangen");
                continue;
            };
            let url = fill(tpl, ctx.z, x, y);
            if self.is_skipped(&host)
                || !self.still_enabled(&ctx.id, tpl)
                || (!force && self.is_absent(&url))
            {
                continue;
            }
            let res = {
                let _slot = self.slots.acquire(&host);
                // Während des Wartens kann der Server gesperrt oder die
                // Quelle ausgeschaltet worden sein.
                if self.is_skipped(&host) || !self.still_enabled(&ctx.id, tpl) {
                    continue;
                }
                self.fetcher.fetch(&url)
            };
            match res {
                Ok(b) if is_image(&b) => {
                    lock(&self.last_source).insert(ctx.id.clone(), host);
                    return Some(b);
                }
                // Überlastet (zu viele Anfragen, nicht verfügbar): schonen.
                Err(FetchError::Timeout | FetchError::Other(_) | FetchError::Http(429 | 503)) => {
                    self.skip(&host)
                }
                // Hat die Kachel nicht: eine Weile nicht erneut fragen.
                Err(FetchError::Http(404 | 410)) => self.mark_absent(url),
                Ok(_) | Err(FetchError::Http(_) | FetchError::TooLarge) => {}
            }
        }
        None
    }

    /// Liest eine abgelegte Kachel samt Ladezeit; frischt die Zugriffszeit auf.
    /// Keine Bilddaten (z. B. abgebrochen geschrieben) zählt als fehlend.
    fn read_cached(&self, path: &Path) -> Option<(Vec<u8>, SystemTime)> {
        let meta = fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        if !is_image(&bytes) {
            return None;
        }
        let loaded = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let now = self.clock.now();
        let used = meta.accessed().unwrap_or(loaded).max(loaded);
        if now.duration_since(used).is_ok_and(|d| d > TOUCH_AFTER) {
            let touched = OpenOptions::new()
                .write(true)
                .open(path)
                .and_then(|f| f.set_times(FileTimes::new().set_accessed(now)));
            if let Err(e) = touched {
                tracing::debug!("Zugriffszeit {path:?} nicht gesetzt: {e}");
            }
        }
        Some((bytes, loaded))
    }

    /// Schreibt über eine Temp-Datei und Umbenennen; Lade- und Zugriffszeit = jetzt.
    fn store(&self, path: &Path, bytes: &[u8]) {
        let res = (|| -> std::io::Result<()> {
            let dir = path
                .parent()
                .ok_or_else(|| std::io::Error::other("kein Ordner"))?;
            fs::create_dir_all(dir)?;
            let mut tmp = tempfile::Builder::new()
                .prefix(".tile")
                .suffix(".tmp")
                .tempfile_in(dir)?;
            tmp.write_all(bytes)?;
            let now = self.clock.now();
            tmp.as_file()
                .set_times(FileTimes::new().set_modified(now).set_accessed(now))?;
            // Windows: Das Ersetzen scheitert, solange jemand die alte Kachel
            // gerade liest (Karte, Virenscanner); kurz darauf klappt es.
            for _ in 0..REPLACE_TRIES {
                match tmp.persist(path) {
                    Ok(_) => return Ok(()),
                    Err(e) if e.error.kind() == std::io::ErrorKind::PermissionDenied => {
                        tmp = e.file;
                        std::thread::sleep(REPLACE_WAIT);
                    }
                    Err(e) => return Err(e.error),
                }
            }
            tmp.persist(path).map_err(|e| e.error)?;
            Ok(())
        })();
        if let Err(e) = res {
            tracing::warn!("Kachel {path:?} nicht abgelegt: {e}");
        }
    }

    fn enqueue(&self, key: TileKey) {
        let mut st = lock(&self.queue.state);
        if st.closed || st.items.len() >= QUEUE_MAX || st.queued.contains(&key) {
            return;
        }
        st.queued.insert(key.clone());
        st.items.push_back(key);
        self.queue.cv.notify_one();
    }

    /// Hintergrund: Kachel neu holen; bei Fehler bleibt die alte.
    fn refresh_one(&self, key: &TileKey) {
        let Some(ctx) = self.lookup(&key.map, key.z) else {
            return;
        };
        let Some(path) = ctx.path(&self.root, key.x, key.y) else {
            return;
        };
        if let Some(bytes) = self.fetch_sources(&ctx, key.x, key.y, false) {
            self.store(&path, &bytes);
        }
    }
}

impl Drop for Tiles {
    fn drop(&mut self) {
        lock(&self.queue.state).closed = true;
        self.queue.cv.notify_all();
    }
}

/// Erneuerungs-Thread: eine Kachel nach der anderen, endet mit `Tiles`.
fn refresh_worker(queue: Arc<RefreshQueue>, tiles: Weak<Tiles>) {
    loop {
        let key = {
            let mut st = lock(&queue.state);
            loop {
                if st.closed {
                    return;
                }
                if let Some(k) = st.items.pop_front() {
                    break k;
                }
                st = queue.cv.wait(st).unwrap_or_else(|e| e.into_inner());
            }
        };
        let Some(t) = tiles.upgrade() else { return };
        t.refresh_one(&key);
        drop(t);
        lock(&queue.state).queued.remove(&key);
    }
}

/// Eine Datei der Ablage.
struct CachedFile {
    path: PathBuf,
    size: u64,
    /// Letzte Benutzung: Zugriffszeit, mindestens Ladezeit.
    used: SystemTime,
}

/// Alle Dateien unter `dir` (ohne Verknüpfungen zu folgen).
fn walk(dir: &Path, out: &mut Vec<CachedFile>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            walk(&e.path(), out);
        } else if t.is_file() {
            let Ok(m) = e.metadata() else { continue };
            let loaded = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(CachedFile {
                path: e.path(),
                size: m.len(),
                used: m.accessed().unwrap_or(loaded).max(loaded),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aprs_settings::{MapDef, MapSource};
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nOLD-TILE";
    const PNG_NEW: &[u8] = b"\x89PNG\r\n\x1a\nNEW-TILE";
    const JPG: &[u8] = b"\xff\xd8\xff\xe0JPEG-TILE";

    // ---- Test-HTTP-Server -------------------------------------------------

    struct TestServer {
        addr: SocketAddr,
        hits: Arc<AtomicUsize>,
        agents: Arc<Mutex<Vec<String>>>,
    }

    impl TestServer {
        fn url(&self) -> String {
            format!("http://{}/{{z}}/{{x}}/{{y}}.png", self.addr)
        }
    }

    /// Antwortet je Pfad mit (Status, Inhalt); zählt Anfragen, merkt sich User-Agent.
    /// Bei 3xx ist der Inhalt der `Location`-Kopf (Antwort ohne Inhalt).
    fn server(route: impl Fn(&str) -> (u16, Vec<u8>) + Send + 'static) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let agents = Arc::new(Mutex::new(Vec::new()));
        let (h, a) = (hits.clone(), agents.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut s) = stream else { continue };
                s.set_read_timeout(Some(Duration::from_secs(2))).ok();
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    match s.read(&mut b) {
                        Ok(1) => head.push(b[0]),
                        _ => break,
                    }
                }
                let text = String::from_utf8_lossy(&head).to_string();
                let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
                for line in text.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("user-agent") {
                            a.lock().unwrap().push(v.trim().to_string());
                        }
                    }
                }
                h.fetch_add(1, Ordering::SeqCst);
                let (code, mut body) = route(&path);
                let mut location = String::new();
                if (300..400).contains(&code) {
                    location = format!("Location: {}\r\n", String::from_utf8_lossy(&body));
                    body.clear();
                }
                let resp = format!(
                    "HTTP/1.1 {code} X\r\n{location}Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                s.write_all(resp.as_bytes()).ok();
                s.write_all(&body).ok();
                s.flush().ok();
            }
        });
        TestServer { addr, hits, agents }
    }

    /// URL einer Quelle, an der niemand lauscht.
    fn dead_url() -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        format!("http://{addr}/{{z}}/{{x}}/{{y}}.png")
    }

    // ---- Fake-Abruf und Fake-Uhr ------------------------------------------

    type Responder = Arc<dyn Fn(&str) -> Result<Vec<u8>, FetchError> + Send + Sync>;

    struct FakeFetch {
        respond: Mutex<Responder>,
        calls: Mutex<Vec<String>>,
    }

    impl FakeFetch {
        fn new(
            f: impl Fn(&str) -> Result<Vec<u8>, FetchError> + Send + Sync + 'static,
        ) -> Arc<Self> {
            Arc::new(FakeFetch {
                respond: Mutex::new(Arc::new(f)),
                calls: Mutex::new(Vec::new()),
            })
        }
        fn set(&self, f: impl Fn(&str) -> Result<Vec<u8>, FetchError> + Send + Sync + 'static) {
            *self.respond.lock().unwrap() = Arc::new(f);
        }
        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Fetch for FakeFetch {
        fn fetch(&self, url: &str) -> Result<Vec<u8>, FetchError> {
            self.calls.lock().unwrap().push(url.to_string());
            // Sperre nicht während des Abrufs halten (sonst nie gleichzeitig).
            let r = self.respond.lock().unwrap().clone();
            r(url)
        }
    }

    struct FakeClock(Mutex<SystemTime>);

    impl FakeClock {
        fn at(t: SystemTime) -> Arc<Self> {
            Arc::new(FakeClock(Mutex::new(t)))
        }
        fn advance(&self, d: Duration) {
            *self.0.lock().unwrap() += d;
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> SystemTime {
            *self.0.lock().unwrap()
        }
    }

    // ---- Hilfen -------------------------------------------------------------

    fn map_settings(sources: &[(&str, bool)]) -> MapSettings {
        MapSettings {
            maps: vec![MapDef {
                id: "t".into(),
                name: "Test".into(),
                ext: "png".into(),
                max_zoom: 18,
                attribution: String::new(),
                sources: sources
                    .iter()
                    .map(|(u, e)| MapSource {
                        url: u.to_string(),
                        enabled: *e,
                    })
                    .collect(),
            }],
            active: "t".into(),
            cache_max_mb: 1024,
            track_filter: true,
            refresh_days: 30,
            look: Default::default(),
        }
    }

    fn key(z: u8, x: u32, y: u32) -> TileKey {
        TileKey {
            map: "t".into(),
            z,
            x,
            y,
        }
    }

    fn tile_path(root: &std::path::Path, z: u8, x: u32, y: u32) -> PathBuf {
        root.join("t")
            .join(z.to_string())
            .join(x.to_string())
            .join(format!("{y}.png"))
    }

    fn fake_tiles(
        root: &std::path::Path,
        s: MapSettings,
        f: &Arc<FakeFetch>,
        c: &Arc<FakeClock>,
    ) -> Arc<Tiles> {
        Tiles::with_parts(root.to_path_buf(), s, f.clone(), c.clone())
    }

    const A: &str = "http://a.invalid/{z}/{x}/{y}.png";
    const B: &str = "http://b.invalid/{z}/{x}/{y}.png";

    // ---- Tests --------------------------------------------------------------

    #[test]
    fn missing_tile_not_requested_again_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Err(FetchError::Http(404)));
        let c = FakeClock::at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000));
        let t = fake_tiles(dir.path(), map_settings(&[(A, true), (B, true)]), &f, &c);
        assert_eq!(t.get(&key(17, 1, 1)), TileResult::Miss);
        assert_eq!(f.calls().len(), 2);
        // Gleich wieder: beide Quellen gemerkt, keine Anfrage.
        assert_eq!(t.get(&key(17, 1, 1)), TileResult::Miss);
        assert_eq!(f.calls().len(), 2);
        // Andere Kachel wird angefragt.
        assert_eq!(t.get(&key(17, 1, 2)), TileResult::Miss);
        assert_eq!(f.calls().len(), 4);
        // Nach Ablauf der Merkzeit wieder.
        c.advance(ABSENT_FOR + Duration::from_secs(1));
        assert_eq!(t.get(&key(17, 1, 1)), TileResult::Miss);
        assert_eq!(f.calls().len(), 6);
        // „Neu laden“ fragt trotz Merkliste und nimmt die Kachel, wenn es sie inzwischen gibt.
        f.set(|_| Ok(PNG.to_vec()));
        assert_eq!(t.reload("t", 17, 1..=1, 1..=1), Ok((1, 0)));
        assert_eq!(f.calls().len(), 7);
        assert_eq!(t.get(&key(17, 1, 1)), TileResult::Hit(PNG.to_vec()));
    }

    #[test]
    fn only_not_found_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Err(FetchError::Http(500)));
        let c = FakeClock::at(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000));
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert_eq!(t.get(&key(5, 1, 1)), TileResult::Miss);
        assert_eq!(t.get(&key(5, 1, 1)), TileResult::Miss);
        assert_eq!(f.calls().len(), 2);
    }

    #[test]
    fn tiles_is_send_and_sync() {
        fn ok<T: Send + Sync>() {}
        ok::<Tiles>();
    }

    #[test]
    fn fetch_and_store_then_hit_from_disk() {
        let dir = tempfile::tempdir().unwrap();
        let srv = server(|_| (200, PNG.to_vec()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&srv.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(3, 4, 5)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(srv.hits.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(tile_path(dir.path(), 3, 4, 5)).unwrap(), PNG);
        // Zweiter Abruf aus der Ablage, ohne Anfrage.
        assert_eq!(t.get(&key(3, 4, 5)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(srv.hits.load(Ordering::SeqCst), 1);
        assert!(t.usage_bytes() >= PNG.len() as u64);
    }

    #[test]
    fn cached_tile_served_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let p = tile_path(dir.path(), 2, 1, 1);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, PNG).unwrap();
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&dead_url(), true), (&dead_url(), true)]),
            "0.9.5",
        );
        let start = Instant::now();
        assert_eq!(t.get(&key(2, 1, 1)), TileResult::Hit(PNG.to_vec()));
        assert!(start.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn falls_back_to_second_source_on_404() {
        let dir = tempfile::tempdir().unwrap();
        let s1 = server(|_| (404, b"not found".to_vec()));
        let s2 = server(|_| (200, PNG.to_vec()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&s1.url(), true), (&s2.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(s1.hits.load(Ordering::SeqCst), 1);
        assert_eq!(s2.hits.load(Ordering::SeqCst), 1);
        // 404 sperrt die Quelle nicht.
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(s1.hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn disabled_source_never_requested() {
        let dir = tempfile::tempdir().unwrap();
        let off = server(|_| (200, PNG.to_vec()));
        let on = server(|_| (200, PNG.to_vec()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&off.url(), false), (&on.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        t.reload("t", 1, 0..=1, 0..=1).unwrap();
        assert_eq!(off.hits.load(Ordering::SeqCst), 0);
        assert!(on.hits.load(Ordering::SeqCst) >= 5);
        // Nur ausgeschaltete Quellen: offline, kein Abruf.
        t.set_settings(map_settings(&[(&off.url(), false)]));
        assert_eq!(t.get(&key(1, 1, 1)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(t.get(&key(4, 1, 1)), TileResult::Miss);
        assert!(t.status().offline);
        assert_eq!(off.hits.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn failing_source_skipped_for_two_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|u| {
            if u.contains("a.invalid") {
                Err(FetchError::Timeout)
            } else {
                Ok(PNG.to_vec())
            }
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true), (B, true)]), &f, &c);
        let a_calls = || f.calls().iter().filter(|u| u.contains("a.invalid")).count();
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(a_calls(), 1);
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(a_calls(), 1, "A muss übersprungen werden");
        assert_eq!(t.status().source.as_deref(), Some("b.invalid"));
        c.advance(Duration::from_secs(119));
        assert_eq!(t.get(&key(1, 0, 1)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(a_calls(), 1);
        c.advance(Duration::from_secs(2));
        assert_eq!(t.get(&key(1, 1, 1)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(a_calls(), 2, "nach 2 Minuten wieder versucht");
        // Verbindungsfehler sperrt ebenso.
        f.set(|u| {
            if u.contains("a.invalid") {
                Err(FetchError::Other("Verbindung abgelehnt".into()))
            } else {
                Ok(PNG.to_vec())
            }
        });
        c.advance(Duration::from_secs(121));
        assert_eq!(t.get(&key(2, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(t.get(&key(2, 1, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(a_calls(), 3);
    }

    #[test]
    fn all_sources_skipped_means_offline() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Err(FetchError::Timeout));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert!(!t.status().offline);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Miss);
        let st = t.status();
        assert!(st.offline);
        assert_eq!((st.map.as_str(), st.pending), ("t", 0));
    }

    #[test]
    fn reload_overwrites_on_success_keeps_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Hit(PNG.to_vec()));
        f.set(|u| {
            if u.ends_with("/1/0/0.png") {
                Ok(PNG_NEW.to_vec())
            } else {
                Err(FetchError::Http(404))
            }
        });
        assert_eq!(t.reload("t", 1, 0..=1, 0..=0), Ok((1, 1)));
        assert_eq!(
            std::fs::read(tile_path(dir.path(), 1, 0, 0)).unwrap(),
            PNG_NEW
        );
        assert_eq!(std::fs::read(tile_path(dir.path(), 1, 1, 0)).unwrap(), PNG);
        assert!(t.reload("x", 1, 0..=0, 0..=0).is_err());
        assert!(t.reload("t", 19, 0..=0, 0..=0).is_err());
    }

    #[test]
    fn reload_rejects_more_than_400_tiles() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert!(t.reload("t", 10, 0..=20, 0..=19).is_err());
        assert!(f.calls().is_empty());
        assert_eq!(t.reload("t", 10, 0..=19, 0..=19), Ok((400, 0)));
        assert_eq!(f.calls().len(), 400);
    }

    #[test]
    fn reload_only_one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let release = Arc::new(AtomicBool::new(false));
        let r = release.clone();
        let f = FakeFetch::new(move |_| {
            while !r.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(PNG.to_vec())
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        let t2 = t.clone();
        let h = std::thread::spawn(move || t2.reload("t", 1, 0..=0, 0..=0));
        let start = Instant::now();
        while f.calls().is_empty() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            t.reload("t", 1, 1..=1, 0..=0),
            Err("Neuladen läuft bereits".to_string())
        );
        release.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap(), Ok((1, 0)));
        assert_eq!(t.reload("t", 1, 1..=1, 0..=0), Ok((1, 0)));
    }

    #[test]
    fn old_tile_refreshed_in_background() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        f.set(|_| Ok(PNG_NEW.to_vec()));
        // Noch frisch: kein neuer Abruf.
        c.advance(Duration::from_secs(29 * 86_400));
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(f.calls().len(), 1);
        // Alt: alte Kachel sofort, neue im Hintergrund.
        c.advance(Duration::from_secs(2 * 86_400));
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        let p = tile_path(dir.path(), 1, 0, 0);
        let start = Instant::now();
        while std::fs::read(&p).unwrap() != PNG_NEW && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(std::fs::read(&p).unwrap(), PNG_NEW);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG_NEW.to_vec()));
    }

    #[test]
    fn old_tile_kept_when_refresh_fails() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        f.set(|_| Err(FetchError::Timeout));
        c.advance(Duration::from_secs(31 * 86_400));
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        let start = Instant::now();
        while f.calls().len() < 2 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(f.calls().len(), 2);
        assert_eq!(std::fs::read(tile_path(dir.path(), 1, 0, 0)).unwrap(), PNG);
    }

    #[test]
    fn cleanup_respects_limit_oldest_first() {
        let dir = tempfile::tempdir().unwrap();
        let mut big = PNG.to_vec();
        big.resize(400 * 1024, 0);
        let b2 = big.clone();
        let f = FakeFetch::new(move |_| Ok(b2.clone()));
        // Weit in der Zukunft, damit vom System gesetzte Zugriffszeiten älter sind.
        let c = FakeClock::at(SystemTime::now() + Duration::from_secs(10 * 86_400));
        let mut s = map_settings(&[(A, true)]);
        s.cache_max_mb = 1;
        let t = fake_tiles(dir.path(), s, &f, &c);
        let hour = Duration::from_secs(3600);
        assert!(matches!(t.get(&key(1, 0, 0)), TileResult::Hit(_)));
        c.advance(2 * hour);
        assert!(matches!(t.get(&key(1, 1, 0)), TileResult::Hit(_)));
        c.advance(2 * hour);
        assert!(matches!(t.get(&key(1, 0, 1)), TileResult::Hit(_)));
        c.advance(2 * hour);
        // Lesen frischt die Zugriffszeit auf: 1/0/0 ist jetzt die jüngste.
        assert!(matches!(t.get(&key(1, 0, 0)), TileResult::Hit(_)));
        assert_eq!(f.calls().len(), 3);
        assert_eq!(t.usage_bytes(), 3 * 400 * 1024);
        t.cleanup();
        assert!(tile_path(dir.path(), 1, 0, 0).exists());
        assert!(!tile_path(dir.path(), 1, 1, 0).exists());
        assert!(tile_path(dir.path(), 1, 0, 1).exists());
        assert_eq!(t.usage_bytes(), 2 * 400 * 1024);
        // Grenze 0 = unbegrenzt.
        let mut s = map_settings(&[(A, true)]);
        s.cache_max_mb = 0;
        t.set_settings(s);
        t.cleanup();
        assert_eq!(t.usage_bytes(), 2 * 400 * 1024);
    }

    #[test]
    fn rejects_non_image_body() {
        let dir = tempfile::tempdir().unwrap();
        let html = server(|_| (200, b"<html>Fehler</html>".to_vec()));
        let empty = server(|_| (200, Vec::new()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&html.url(), true), (&empty.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Miss);
        assert!(!tile_path(dir.path(), 1, 0, 0).exists());
        assert_eq!(html.hits.load(Ordering::SeqCst), 1);
        assert_eq!(empty.hits.load(Ordering::SeqCst), 1);
        // JPEG zählt als Bild.
        let jpg = server(|_| (200, JPG.to_vec()));
        t.set_settings(map_settings(&[(&jpg.url(), true)]));
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(JPG.to_vec()));
    }

    #[test]
    fn redirect_to_other_server_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let foreign = server(|_| (200, PNG.to_vec()));
        let target = format!("http://{}/1/0/0.png", foreign.addr);
        let redirecting = server(move |_| (302, target.clone().into_bytes()));
        let next = server(|_| (200, PNG_NEW.to_vec()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&redirecting.url(), true), (&next.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG_NEW.to_vec()));
        assert_eq!(redirecting.hits.load(Ordering::SeqCst), 1);
        assert_eq!(foreign.hits.load(Ordering::SeqCst), 0);
        assert_eq!(next.hits.load(Ordering::SeqCst), 1);
        // Abgelehnte Weiterleitung sperrt den Server nicht.
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Hit(PNG_NEW.to_vec()));
        assert_eq!(redirecting.hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn redirect_on_same_server_followed_at_most_twice() {
        let dir = tempfile::tempdir().unwrap();
        // Relative Weiterleitung auf denselben Server; `loop` leitet endlos weiter.
        let srv = server(|p| {
            if p.starts_with("/moved") && !p.contains("loop") {
                (200, PNG.to_vec())
            } else {
                (301, format!("/moved{p}").into_bytes())
            }
        });
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&srv.url(), true)]),
            "0.9.5",
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(srv.hits.load(Ordering::SeqCst), 2);
        // Endlose Weiterleitung: höchstens 2 gefolgt (3 Anfragen), dann Fehler.
        let looping = format!("http://{}/loop/{{z}}/{{x}}/{{y}}.png", srv.addr);
        t.set_settings(map_settings(&[(&looping, true)]));
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Miss);
        assert_eq!(srv.hits.load(Ordering::SeqCst), 5);
    }

    #[test]
    fn same_server_rule() {
        let u = |s: &str| url::Url::parse(s).unwrap();
        let from = u("http://osm.example.hamnet.radio/osm/tiles/1/0/0.png");
        assert!(same_server(
            &from,
            &u("https://osm.example.hamnet.radio/x.png")
        ));
        assert!(same_server(
            &from,
            &u("http://osm.example.hamnet.radio/y.png")
        ));
        assert!(!same_server(&from, &u("http://other.example/x.png")));
        assert!(!same_server(
            &from,
            &u("http://osm.example.hamnet.radio:8080/x.png")
        ));
        assert!(!same_server(
            &from,
            &u("ftp://osm.example.hamnet.radio/x.png")
        ));
    }

    #[test]
    fn at_most_two_parallel_fetches_per_host() {
        let dir = tempfile::tempdir().unwrap();
        let (cur, max) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (c2, m2) = (cur.clone(), max.clone());
        let f = FakeFetch::new(move |_| {
            let n = c2.fetch_add(1, Ordering::SeqCst) + 1;
            m2.fetch_max(n, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(10));
            c2.fetch_sub(1, Ordering::SeqCst);
            Ok(PNG.to_vec())
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        let mut handles = Vec::new();
        let t2 = t.clone();
        handles.push(std::thread::spawn(move || {
            assert_eq!(t2.reload("t", 5, 0..=3, 0..=4), Ok((20, 0)));
        }));
        for i in 0..6u32 {
            let t3 = t.clone();
            handles.push(std::thread::spawn(move || {
                assert!(matches!(t3.get(&key(6, i, 0)), TileResult::Hit(_)));
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(f.calls().len(), 26);
        assert_eq!(max.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn reload_stops_requesting_disabled_source() {
        let dir = tempfile::tempdir().unwrap();
        let release = Arc::new(AtomicBool::new(false));
        let r = release.clone();
        let f = FakeFetch::new(move |_| {
            while !r.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(PNG.to_vec())
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        let t2 = t.clone();
        let h = std::thread::spawn(move || t2.reload("t", 5, 0..=3, 0..=4));
        let start = Instant::now();
        while f.calls().len() < 2 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        t.set_settings(map_settings(&[(A, false)]));
        release.store(true, Ordering::SeqCst);
        assert_eq!(h.join().unwrap(), Ok((2, 18)));
        assert_eq!(f.calls().len(), 2);
    }

    #[test]
    fn busy_server_429_503_skipped_other_http_not() {
        for code in [429u16, 503] {
            let dir = tempfile::tempdir().unwrap();
            let f = FakeFetch::new(move |u| {
                if u.contains("a.invalid") {
                    Err(FetchError::Http(code))
                } else {
                    Ok(PNG.to_vec())
                }
            });
            let c = FakeClock::at(SystemTime::now());
            let t = fake_tiles(dir.path(), map_settings(&[(A, true), (B, true)]), &f, &c);
            let a_calls = || f.calls().iter().filter(|u| u.contains("a.invalid")).count();
            assert_eq!(t.get(&key(3, 0, 0)), TileResult::Hit(PNG.to_vec()));
            assert_eq!(t.get(&key(3, 1, 0)), TileResult::Hit(PNG.to_vec()));
            assert_eq!(a_calls(), 1, "HTTP {code}: Server geschont");
            c.advance(Duration::from_secs(121));
            assert_eq!(t.get(&key(3, 2, 0)), TileResult::Hit(PNG.to_vec()));
            assert_eq!(a_calls(), 2, "HTTP {code}: nach 2 Minuten wieder");
        }
        // 404 sperrt nicht (nur diese Kachel fehlt).
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|u| {
            if u.contains("a.invalid") {
                Err(FetchError::Http(404))
            } else {
                Ok(PNG.to_vec())
            }
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true), (B, true)]), &f, &c);
        t.get(&key(4, 0, 0));
        t.get(&key(4, 1, 0));
        assert_eq!(
            f.calls().iter().filter(|u| u.contains("a.invalid")).count(),
            2
        );
    }

    #[test]
    fn too_large_does_not_skip_server() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|u| {
            if u.ends_with("/1/0/0.png") {
                Err(FetchError::TooLarge)
            } else {
                Ok(PNG.to_vec())
            }
        });
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Miss);
        assert_eq!(t.get(&key(1, 1, 0)), TileResult::Hit(PNG.to_vec()));
        assert!(!t.status().offline);
    }

    #[test]
    fn source_without_host_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(
            dir.path(),
            map_settings(&[("http://{s}.x/{z}/{x}/{y}.png", true), (A, true)]),
            &f,
            &c,
        );
        assert_eq!(t.get(&key(1, 0, 0)), TileResult::Hit(PNG.to_vec()));
        assert_eq!(f.calls(), vec!["http://a.invalid/1/0/0.png".to_string()]);
    }

    #[test]
    fn user_agent_sent() {
        let dir = tempfile::tempdir().unwrap();
        let srv = server(|_| (200, PNG.to_vec()));
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&srv.url(), true)]),
            "0.9.5",
        );
        assert!(matches!(t.get(&key(1, 0, 0)), TileResult::Hit(_)));
        assert_eq!(
            *srv.agents.lock().unwrap(),
            vec!["hamterm/0.9.5".to_string()]
        );
    }

    #[test]
    fn invalid_keys_miss_without_request() {
        let dir = tempfile::tempdir().unwrap();
        let f = FakeFetch::new(|_| Ok(PNG.to_vec()));
        let c = FakeClock::at(SystemTime::now());
        let t = fake_tiles(dir.path(), map_settings(&[(A, true)]), &f, &c);
        let bad = [
            TileKey {
                map: "../t".into(),
                z: 1,
                x: 0,
                y: 0,
            },
            TileKey {
                map: "nope".into(),
                z: 1,
                x: 0,
                y: 0,
            },
            key(19, 0, 0),
            key(1, 2, 0),
            key(1, 0, 2),
            key(0, 1, 0),
        ];
        for k in &bad {
            assert_eq!(t.get(k), TileResult::Miss, "{k:?}");
        }
        assert!(f.calls().is_empty());
        assert!(t.clear(Some("../t")).is_err());
        assert!(t.clear(Some("")).is_err());
    }

    #[test]
    fn check_source_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let srv = server(|p| {
            if p == "/0/0/0.png" {
                (200, PNG.to_vec())
            } else {
                (404, Vec::new())
            }
        });
        let t = Tiles::new(
            dir.path().to_path_buf(),
            map_settings(&[(&srv.url(), true)]),
            "0.9.5",
        );
        assert!(t.check_source(&srv.url()).is_ok());
        let e404 = format!("http://{}/x/{{z}}/{{x}}/{{y}}.png", srv.addr);
        assert!(t.check_source(&e404).unwrap_err().contains("404"));
        assert!(t.check_source("ftp://h/{z}/{x}/{y}").is_err());
        assert!(t.check_source(&dead_url()).is_err());
        // Ablage leeren.
        assert!(matches!(t.get(&key(0, 0, 0)), TileResult::Hit(_)));
        assert!(t.usage_bytes() > 0);
        t.clear(Some("t")).unwrap();
        assert_eq!(t.usage_bytes(), 0);
        assert!(matches!(t.get(&key(0, 0, 0)), TileResult::Hit(_)));
        t.clear(None).unwrap();
        assert_eq!(t.usage_bytes(), 0);
    }
}
