//! Gemeinsame Hilfen der Integrationstests mit zwei Engines über AXUDP
//! auf 127.0.0.1 (Download-Ordner je Test im Temp-Ordner).

// Nicht jede Testdatei nutzt jede Hilfe.
#![allow(dead_code)]

use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use hamterm_app::settings::{PortKind, PortSettings, Settings};
use hamterm_app::vault::SecretKind;
use hamterm_app::{
    start_with, Command, CommandReply, Credentials, EngineHandle, EngineOptions, Event, PortStatus,
    SessionId, TransferState,
};
use hamterm_ax25::{LinkParams, LinkState};
use hamterm_transport::PortId;
use tokio::sync::broadcast::{error::RecvError, Receiver};
use tokio::time::timeout;

pub const P1: PortId = PortId(1);
pub const WAIT: Duration = Duration::from_secs(20);

pub fn settings(call: &str, ssid: u8, local_port: u16, remote_port: u16, dl: &Path) -> Settings {
    let mut s = Settings::default();
    s.transfer.download_dir = dl.to_string_lossy().into_owned();
    s.ports.push(PortSettings {
        id: P1,
        name: "test".into(),
        enabled: true,
        kind: PortKind::Axudp {
            remote_host: "127.0.0.1".into(),
            remote_port,
            local_port,
            keepalive: true,
        },
        link: LinkParams::default(),
        tx_charset: Default::default(),
    });
    s.set_single_call(call, ssid);
    s
}

pub struct Eng {
    pub h: EngineHandle,
    pub rx: Receiver<Event>,
}

impl Eng {
    pub fn start(s: Settings, timeout_ms: Option<u64>) -> Eng {
        Eng::start_opts(
            s,
            EngineOptions {
                transfer_timeout_ms: timeout_ms,
                ..Default::default()
            },
        )
    }

    pub fn start_opts(s: Settings, opts: EngineOptions) -> Eng {
        let h = start_with(s, opts);
        let rx = h.subscribe();
        Eng { h, rx }
    }

    pub fn cmd(&self, c: Command) -> Result<CommandReply, String> {
        self.h.command(c)
    }

    pub async fn until(&mut self, what: &str, pred: impl FnMut(&Event) -> bool) -> Vec<Event> {
        self.until_within(what, WAIT, pred).await
    }

    /// Wie `until` mit eigener Frist (langsame Funkstrecke).
    pub async fn until_within(
        &mut self,
        what: &str,
        wait: Duration,
        mut pred: impl FnMut(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        let r = timeout(wait, async {
            loop {
                match self.rx.recv().await {
                    Ok(e) => {
                        let hit = pred(&e);
                        seen.push(e);
                        if hit {
                            return;
                        }
                    }
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => panic!("Ereigniskanal geschlossen"),
                }
            }
        })
        .await;
        if r.is_err() {
            let short: Vec<&Event> = seen
                .iter()
                .filter(|e| !matches!(e, Event::Monitor(_) | Event::SessionStats { .. }))
                .collect();
            panic!("Zeitüberschreitung beim Warten auf {what}; gesehen: {short:#?}");
        }
        seen
    }

    pub async fn collect_for(&mut self, d: Duration) -> Vec<Event> {
        let mut seen = Vec::new();
        let _ = timeout(d, async {
            loop {
                match self.rx.recv().await {
                    Ok(e) => seen.push(e),
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                }
            }
        })
        .await;
        seen
    }

    /// Wartet auf das Ende (done/failed/aborted) der Übertragung.
    pub async fn until_end(&mut self, what: &str, sid: SessionId) -> Vec<Event> {
        self.until(what, |e| {
            matches!(e, Event::Transfer { id, transfer } if *id == sid && is_end(transfer.state))
        })
        .await
    }

    pub async fn wait_up(&mut self) {
        self.until("Port bereit", |e| {
            matches!(
                e,
                Event::Port {
                    status: PortStatus::Up,
                    ..
                }
            )
        })
        .await;
    }
}

pub fn is_end(s: TransferState) -> bool {
    matches!(
        s,
        TransferState::Done | TransferState::Failed | TransferState::Aborted
    )
}

pub struct Pair {
    pub a: Eng,
    pub b: Eng,
    pub sa: SessionId,
    pub sb: SessionId,
    /// Quellordner (A) und Download-Ordner von A und B.
    pub tmp: tempfile::TempDir,
    /// Nachgebildete Funkstrecke (nur bei `radio_pair`).
    pub radio: Option<Radio>,
}

impl Pair {
    pub fn dl_b(&self) -> PathBuf {
        self.tmp.path().join("dl-b")
    }
    pub fn src(&self, name: &str, data: &[u8]) -> PathBuf {
        let p = self.tmp.path().join("src").join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        p
    }
}

/// Verbundenes Paar ohne hamterm-Modus (Verfahren AutoBIN, DIDADIT, YAPP
/// laufen wie zu anderen Programmen).
pub async fn pair(base: u16, b_receive: bool, timeout_ms: Option<u64>) -> Pair {
    pair_with(base, b_receive, timeout_ms, false).await
}

/// Wie `pair`; `hamterm_mode` = Einstellung beider Seiten.
pub async fn pair_with(
    base: u16,
    b_receive: bool,
    timeout_ms: Option<u64>,
    hamterm_mode: bool,
) -> Pair {
    let tmp = tempfile::tempdir().unwrap();
    let mut sa = settings("OE2WAO", 1, base, base + 1, &tmp.path().join("dl-a"));
    sa.advanced.hamterm_mode = hamterm_mode;
    let mut sb = settings("OE5DXL", 0, base + 1, base, &tmp.path().join("dl-b"));
    sb.transfer.autobin_receive = b_receive;
    sb.advanced.hamterm_mode = hamterm_mode;
    connect(sa, sb, timeout_ms, tmp, None).await
}

/// Startet beide Engines, A ruft B; liefert das verbundene Paar.
async fn connect(
    sa: Settings,
    sb: Settings,
    timeout_ms: Option<u64>,
    tmp: tempfile::TempDir,
    radio: Option<Radio>,
) -> Pair {
    let opts = || EngineOptions {
        transfer_timeout_ms: timeout_ms,
        ..Default::default()
    };
    connect_opts(sa, sb, opts(), opts(), tmp, radio, "OE5DXL").await
}

/// Wie `connect` mit eigenen Engine-Optionen je Seite.
async fn connect_opts(
    sa: Settings,
    sb: Settings,
    oa: EngineOptions,
    ob: EngineOptions,
    tmp: tempfile::TempDir,
    radio: Option<Radio>,
    remote: &str,
) -> Pair {
    let mut a = Eng::start_opts(sa, oa);
    let mut b = Eng::start_opts(sb, ob);
    a.wait_up().await;
    b.wait_up().await;
    let sa = match a
        .cmd(Command::Connect {
            port: P1,
            profile: 1,
            remote: remote.into(),
            via: vec![],
        })
        .unwrap()
    {
        CommandReply::Session(id) => id,
        r => panic!("{r:?}"),
    };
    let ev = b
        .until("SessionOpened", |e| {
            matches!(e, Event::SessionOpened { .. })
        })
        .await;
    let sb = match ev.last() {
        Some(Event::SessionOpened { id, .. }) => *id,
        _ => unreachable!(),
    };
    a.until(
        "verbunden",
        |e| matches!(e, Event::SessionState { id, state: LinkState::Connected, .. } if *id == sa),
    )
    .await;
    Pair {
        a,
        b,
        sa,
        sb,
        tmp,
        radio,
    }
}

/// AX.25-Parameter für die nachgebildete 1200-Baud-Strecke.
///
/// Ein volles Paket (Paclen 256 + 16 Byte Kopf + 2 Byte FCS = 274 Byte)
/// braucht bei 1200 Bit/s ≈ 1,83 s; die Bestätigung kommt frühestens
/// T2 (200 ms) + RR (≈ 0,1 s) danach, steckt die Gegenrichtung gerade selbst
/// in einem vollen Paket, noch bis zu 1,83 s später (≈ 4 s). Vor dem ersten
/// Messwert über ein volles Paket (nach SABM/UA mit wenigen Byte wäre der
/// adaptive T1 = 2·RTT+500 nur ≈ 1 s) käme es so zu unnötigen
/// Wiederholungen; deshalb `t1_min_ms` = 5 s und `t1_init_ms` = 6 s.
/// Paclen, Maxframe und N2 bleiben auf den Vorgaben (256, 4, 10),
/// T1-Höchstwert 30 s.
pub fn radio_link_params() -> LinkParams {
    LinkParams {
        t1_init_ms: 6_000,
        t1_min_ms: 5_000,
        ..LinkParams::default()
    }
}

/// Wie `pair_with(.., true)` (hamterm-Modus an, B nimmt Dateien an), aber
/// mit einer nachgebildeten Funkstrecke dazwischen: je Richtung ein
/// UDP-Relay, das Datagramme nacheinander mit der Sendedauer
/// `len × 8 / bps` verzögert und mit `loss_percent` (Zufall mit `seed`)
/// verwirft. Belegt die Ports `base` (A), `base+1` (B), `base+2` (Relay
/// zu A) und `base+3` (Relay zu B).
pub async fn radio_pair(base: u16, bps: u32, loss_percent: u8, seed: u64) -> Pair {
    radio_pair_with(base, bps, loss_percent, seed, radio_link_params()).await
}

/// Wie `radio_pair` mit eigenen AX.25-Parametern beider Seiten.
pub async fn radio_pair_with(
    base: u16,
    bps: u32,
    loss_percent: u8,
    seed: u64,
    link: LinkParams,
) -> Pair {
    radio_pair_duplex(base, bps, loss_percent, seed, link, false).await
}

/// Wie `radio_pair_with`; mit `half_duplex` teilen sich beide Richtungen
/// einen Kanal (Simplex-Funk): Eine Aussendung beginnt erst, wenn die
/// vorige – gleich welcher Richtung – zu Ende ist.
pub async fn radio_pair_duplex(
    base: u16,
    bps: u32,
    loss_percent: u8,
    seed: u64,
    link: LinkParams,
    half_duplex: bool,
) -> Pair {
    radio_pair_mode(base, bps, loss_percent, seed, link, half_duplex, true).await
}

/// Wie `radio_pair_duplex`; `hamterm_mode` = Einstellung beider Seiten
/// (aus: gewöhnliche Verbindung, //COMP wie zu anderen Programmen).
pub async fn radio_pair_mode(
    base: u16,
    bps: u32,
    loss_percent: u8,
    seed: u64,
    link: LinkParams,
    half_duplex: bool,
    hamterm_mode: bool,
) -> Pair {
    let tmp = tempfile::tempdir().unwrap();
    let radio = Radio::start(base, bps, loss_percent, seed, half_duplex);
    let mut sa = settings("OE2WAO", 1, base, base + 2, &tmp.path().join("dl-a"));
    sa.advanced.hamterm_mode = hamterm_mode;
    sa.ports[0].link = link.clone();
    let mut sb = settings("OE5DXL", 0, base + 1, base + 3, &tmp.path().join("dl-b"));
    sb.transfer.autobin_receive = true;
    sb.advanced.hamterm_mode = hamterm_mode;
    sb.ports[0].link = link;
    connect(sa, sb, None, tmp, Some(radio)).await
}

/// Tresor mit nur dem Stationsschlüssel (Seed, Format wie im Tresor).
struct TestKey(zeroize::Zeroizing<String>);

impl Credentials for TestKey {
    fn secret(
        &self,
        _call: &str,
        kind: SecretKind,
    ) -> Result<Option<zeroize::Zeroizing<String>>, String> {
        Ok((kind == SecretKind::StationKey).then(|| self.0.clone()))
    }
}

/// Engine-Optionen mit frischem Stationsschlüssel und leerem Speicher.
fn keyed_options() -> EngineOptions {
    use base64::Engine as _;
    let key = hamterm_app::hmode::sec::StationKey::generate();
    let seed = base64::engine::general_purpose::STANDARD.encode(key.to_bytes().as_slice());
    let json = format!(r#"{{"sk":"{seed}","created_ms":0}}"#);
    EngineOptions {
        directory: Some(Box::new(hamterm_app::store::Store::open_memory().unwrap())),
        credentials: Some(Box::new(TestKey(zeroize::Zeroizing::new(json)))),
        ..Default::default()
    }
}

/// Wie `radio_pair_mode` (hamterm-Modus an); `a_keys`/`b_keys` = Seite hat
/// einen Stationsschlüssel (Version 3), sonst höchstens Version 2;
/// `emergency` = Notfallfunktionen beider Seiten freigeschaltet.
pub async fn radio_pair_sec(
    base: u16,
    bps: u32,
    loss_percent: u8,
    seed: u64,
    link: LinkParams,
    (a_keys, b_keys): (bool, bool),
    emergency: bool,
) -> Pair {
    let tmp = tempfile::tempdir().unwrap();
    let radio = Radio::start(base, bps, loss_percent, seed, false);
    let mut sa = settings("OE2WAO", 1, base, base + 2, &tmp.path().join("dl-a"));
    let mut sb = settings("OE5DXL", 0, base + 1, base + 3, &tmp.path().join("dl-b"));
    for (s, l) in [(&mut sa, link.clone()), (&mut sb, link)] {
        s.advanced.hamterm_mode = true;
        s.ports[0].link = l;
        s.advanced.emergency.enabled = emergency;
        s.advanced.emergency.legal_ack_at = emergency.then_some(1);
    }
    sb.transfer.autobin_receive = true;
    let opt = |keys: bool| {
        if keys {
            keyed_options()
        } else {
            EngineOptions::default()
        }
    };
    connect_opts(sa, sb, opt(a_keys), opt(b_keys), tmp, Some(radio), "OE5DXL").await
}

/// Tresor mit je einem Stationsschlüssel pro Rufzeichen (Seed, Format wie im Tresor).
struct KeysPerCall(Vec<(String, zeroize::Zeroizing<String>)>);

impl Credentials for KeysPerCall {
    fn secret(
        &self,
        call: &str,
        kind: SecretKind,
    ) -> Result<Option<zeroize::Zeroizing<String>>, String> {
        if kind != SecretKind::StationKey {
            return Ok(None);
        }
        Ok(self
            .0
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(call))
            .map(|(_, k)| k.clone()))
    }
}

/// Paar im hamterm-Modus (Version 3) über AXUDP: A = OE5DXL ruft `remote`;
/// B hat zwei Rufzeichen derselben Station (OE2WAO, OE2XKL), jedes mit
/// eigenem Stationsschlüssel. Liefert das Paar und die öffentlichen
/// Schlüssel von B (OE2WAO, OE2XKL).
pub async fn pair_two_calls(base: u16, remote: &str) -> (Pair, [u8; 32], [u8; 32]) {
    use base64::Engine as _;
    use hamterm_app::settings::{CallSettings, SsidProfile};
    let tmp = tempfile::tempdir().unwrap();
    let mut sa = settings("OE5DXL", 0, base, base + 1, &tmp.path().join("dl-a"));
    let mut sb = settings("OE2WAO", 0, base + 1, base, &tmp.path().join("dl-b"));
    sb.calls.push(CallSettings {
        call: "OE2XKL".into(),
        profiles: vec![SsidProfile {
            id: 2,
            label: String::new(),
            ssids: (0..=15).collect(),
            ports: vec![P1.0],
        }],
        ..CallSettings::default()
    });
    sa.advanced.hamterm_mode = true;
    sb.advanced.hamterm_mode = true;
    let mut keys = Vec::new();
    let mut pubs = Vec::new();
    for call in ["OE2WAO", "OE2XKL"] {
        let key = hamterm_app::hmode::sec::StationKey::generate();
        pubs.push(key.public());
        let seed = base64::engine::general_purpose::STANDARD.encode(key.to_bytes().as_slice());
        let json = format!(r#"{{"sk":"{seed}","created_ms":0}}"#);
        keys.push((call.to_string(), zeroize::Zeroizing::new(json)));
    }
    let ob = EngineOptions {
        directory: Some(Box::new(hamterm_app::store::Store::open_memory().unwrap())),
        credentials: Some(Box::new(KeysPerCall(keys))),
        ..Default::default()
    };
    let pair = connect_opts(sa, sb, keyed_options(), ob, tmp, None, remote).await;
    (pair, pubs[0], pubs[1])
}

/// Richtung auf der nachgebildeten Funkstrecke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    AtoB,
    BtoA,
}

/// Ein Datagramm auf der Strecke (Zeiten ab Start der Strecke).
#[derive(Clone, Debug)]
pub struct Air {
    pub way: Way,
    /// Vom Sender abgegeben.
    pub sent: Duration,
    /// Beim Empfänger angekommen (bzw. Ende der Aussendung, wenn verloren).
    pub arrive: Duration,
    /// AXUDP-Datagramm (Frame + FCS).
    pub data: Vec<u8>,
    pub lost: bool,
}

impl Air {
    /// Dekodiertes AX.25-Frame.
    pub fn frame(&self) -> Option<hamterm_ax25::Frame> {
        let raw = hamterm_transport::decode(&self.data).ok()?;
        hamterm_ax25::Frame::decode(&raw).ok()
    }
}

/// Nachgebildete Funkstrecke: zwei Relay-Richtungen mit Mitschrift.
pub struct Radio {
    pub start: Instant,
    log: Arc<Mutex<Vec<Air>>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Radio {
    pub fn start(base: u16, bps: u32, loss_percent: u8, seed: u64, half_duplex: bool) -> Radio {
        let local = |p: u16| SocketAddr::from(([127, 0, 0, 1], p));
        let to_a = Arc::new(UdpSocket::bind(local(base + 2)).unwrap());
        let to_b = Arc::new(UdpSocket::bind(local(base + 3)).unwrap());
        let start = Instant::now();
        let log = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let mut threads = Vec::new();
        // Kanal belegt bis: gemeinsam (Simplex) oder je Richtung.
        let shared = Arc::new(Mutex::new(start));
        for (way, from, to, peer, dest, salt) in [
            (Way::AtoB, &to_a, &to_b, local(base), local(base + 1), 1u64),
            (Way::BtoA, &to_b, &to_a, local(base + 1), local(base), 2u64),
        ] {
            let lane = Lane {
                way,
                from: Arc::clone(from),
                to: Arc::clone(to),
                peer,
                dest,
                bps,
                loss: u64::from(loss_percent),
                rng: (seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1,
                start,
                busy: if half_duplex {
                    Arc::clone(&shared)
                } else {
                    Arc::new(Mutex::new(start))
                },
                log: Arc::clone(&log),
                stop: Arc::clone(&stop),
            };
            lane.spawn(&mut threads);
        }
        Radio {
            start,
            log,
            stop,
            threads,
        }
    }

    /// Mitschrift bis jetzt.
    pub fn air(&self) -> Vec<Air> {
        self.log.lock().unwrap().clone()
    }

    /// Zeit seit Start der Strecke.
    pub fn now(&self) -> Duration {
        self.start.elapsed()
    }
}

impl Drop for Radio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Eine Richtung: Der Empfangs-Thread rechnet die Ankunftszeit (Kanal belegt
/// bis zum Ende der vorigen Aussendung – bei Simplex auch der Gegenrichtung –,
/// dann `len × 8 / bps`) und entscheidet
/// über Verlust (auch ein verlorenes Paket belegt den Kanal); der
/// Sende-Thread gibt zur Ankunftszeit weiter.
struct Lane {
    way: Way,
    from: Arc<UdpSocket>,
    to: Arc<UdpSocket>,
    /// Erwarteter Absender (Engine dieser Richtung).
    peer: SocketAddr,
    dest: SocketAddr,
    bps: u32,
    loss: u64,
    rng: u64,
    start: Instant,
    /// Kanal belegt bis (bei Simplex mit der Gegenrichtung geteilt).
    busy: Arc<Mutex<Instant>>,
    log: Arc<Mutex<Vec<Air>>>,
    stop: Arc<AtomicBool>,
}

impl Lane {
    fn spawn(mut self, threads: &mut Vec<JoinHandle<()>>) {
        let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>)>();
        let (to, dest, stop) = (Arc::clone(&self.to), self.dest, Arc::clone(&self.stop));
        threads.push(std::thread::spawn(move || loop {
            // Mit Frist, damit das Stopp-Flag geprüft wird.
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok((at, data)) => {
                    loop {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let now = Instant::now();
                        if at <= now {
                            break;
                        }
                        std::thread::sleep((at - now).min(Duration::from_millis(50)));
                    }
                    let _ = to.send_to(&data, dest);
                }
                Err(mpsc::RecvTimeoutError::Timeout) if !stop.load(Ordering::Relaxed) => {}
                Err(_) => return,
            }
        }));
        threads.push(std::thread::spawn(move || {
            self.from
                .set_read_timeout(Some(Duration::from_millis(50)))
                .unwrap();
            let mut buf = [0u8; 2048];
            while !self.stop.load(Ordering::Relaxed) {
                let Ok((n, src)) = self.from.recv_from(&mut buf) else {
                    continue;
                };
                if src != self.peer {
                    continue;
                }
                let now = Instant::now();
                let air = Duration::from_micros(n as u64 * 8_000_000 / u64::from(self.bps));
                let arrive = {
                    let mut busy = self.busy.lock().unwrap();
                    *busy = (*busy).max(now) + air;
                    *busy
                };
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                let lost = self.rng % 100 < self.loss;
                self.log.lock().unwrap().push(Air {
                    way: self.way,
                    sent: now - self.start,
                    arrive: arrive - self.start,
                    data: buf[..n].to_vec(),
                    lost,
                });
                if !lost && tx.send((arrive, buf[..n].to_vec())).is_err() {
                    return;
                }
            }
        }));
    }
}

/// Zufallsdaten (fest) mit eingestreuten Steuerzeilen.
pub fn payload(len: usize) -> Vec<u8> {
    let mut x: u32 = 0x1234_5678;
    let mut v: Vec<u8> = (0..len)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    for (at, s) in [
        (100, &b"\r#BIN#9\r"[..]),
        (1500, b"//COMP 1\r"),
        (3000, b"\r#OK#\r//COMP 0\r"),
    ] {
        if at + s.len() <= len {
            v[at..at + s.len()].copy_from_slice(s);
        }
    }
    v
}
