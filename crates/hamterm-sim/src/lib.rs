//! Virtuelle Gegenstelle: eine kleine Test-Mailbox, die eine hamterm-Engine
//! als Serverseite über AXUDP betreibt. Für Handtests und automatische Tests
//! ohne Funkhardware.

use std::collections::HashMap;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hamterm_app::settings::{PortKind, PortSettings, Settings};
use hamterm_app::transfer::autobin::crc_thp;
use hamterm_app::transfer::didadit::md5_hex;
use hamterm_app::{
    start, Command, EngineHandle, Event, SessionId, TransferDirection, TransferInfo,
    TransferProtocol, TransferState, TxCompression,
};
use hamterm_ax25::{DisconnectReason, LinkParams, LinkState};
use hamterm_transport::PortId;
use tokio::sync::broadcast::error::RecvError;

#[derive(Clone, Debug)]
pub struct SimConfig {
    /// Rufzeichen der Sim, ggf. mit SSID (`OE0SIM-8`).
    pub call: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    /// Anteil verworfener Datagramme in beide Richtungen (0 = kein Verlust).
    pub loss_percent: u8,
    /// Startwert für die Zufallszahlen des Verlusts (`None` = zeitabhängig).
    pub seed: Option<u64>,
}

/// Laufende Sim. Beim Freigeben des Handles werden Relay-Threads und
/// Ereignis-Thread beendet, die Engine freigegeben und die UDP-Ports frei
/// (die Engine braucht dafür einen Moment, da sie in eigenem Thread endet).
pub struct SimHandle {
    engine: Option<Arc<EngineHandle>>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
    /// Eigener Ordner der Sim für empfangene und zu sendende Dateien
    /// (zufälliger Name, exklusiv angelegt; wird beim Freigeben gelöscht).
    dir: Option<tempfile::TempDir>,
}

impl SimHandle {
    /// Beendet die Sim (dasselbe wie das Freigeben des Handles).
    pub fn shutdown(self) {}
}

impl Drop for SimHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Der Ereignis-Thread hält nur einen Weak-Verweis; mit dem letzten
        // Arc endet die Engine, der Ereigniskanal schließt und der Thread endet.
        self.engine = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
        // Aufräumen nach Möglichkeit (Engine endet in eigenem Thread).
        if let Some(d) = self.dir.take() {
            let _ = d.close();
        }
    }
}

const PORT: PortId = PortId(1);

pub fn run(cfg: SimConfig) -> Result<SimHandle, String> {
    let (call, ssid) = split_call(&cfg.call)?;
    if cfg.loss_percent > 100 {
        return Err("--loss muss zwischen 0 und 100 liegen".into());
    }
    let sim_call = cfg.call.trim().to_uppercase();
    let mut s = Settings::default();
    // Die Sim spielt eine Mailbox: kein hamterm-Modus.
    s.advanced.hamterm_mode = false;
    // Zufälliger, exklusiv angelegter Ordner (kein vorhersagbarer Pfad, nichts
    // Fremdes wird gelöscht).
    let temp = tempfile::Builder::new()
        .prefix("hamterm-sim-")
        .tempdir()
        .map_err(|e| format!("Sim-Ordner: {e}"))?;
    let dir = temp.path().to_path_buf();
    s.transfer.download_dir = dir.to_string_lossy().into_owned();
    s.transfer.autobin_receive = true;
    let (mut remote_host, mut remote_port, mut local_port) =
        (cfg.remote_host.clone(), cfg.remote_port, cfg.local_port);
    let stop = Arc::new(AtomicBool::new(false));
    let mut threads = Vec::new();
    if cfg.loss_percent > 0 {
        let (engine_local, relay_port) = spawn_relay(&cfg, &stop, &mut threads)?;
        local_port = engine_local;
        remote_host = "127.0.0.1".into();
        remote_port = relay_port;
    }
    s.ports.push(PortSettings {
        id: PORT,
        name: "sim".into(),
        enabled: true,
        kind: PortKind::Axudp {
            remote_host,
            remote_port,
            local_port,
            keepalive: true,
        },
        link: LinkParams::default(),
        tx_charset: Default::default(),
    });
    s.set_single_call(&call, ssid);
    let engine = Arc::new(start(s));
    let mut rx = engine.subscribe();
    let weak = Arc::downgrade(&engine);
    let thread_dir = dir.clone();
    let spawned = std::thread::Builder::new()
        .name("hamterm-sim".into())
        .spawn(move || {
            let mut sessions: HashMap<SessionId, Session> = HashMap::new();
            loop {
                match rx.blocking_recv() {
                    Ok(e) => {
                        let Some(eng) = weak.upgrade() else { return };
                        handle_event(&eng, &sim_call, &thread_dir, &mut sessions, e);
                    }
                    Err(RecvError::Lagged(n)) => {
                        println!("Warnung: {n} Ereignisse verpasst");
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
    let t = match spawned {
        Ok(t) => t,
        Err(e) => {
            stop.store(true, Ordering::Relaxed);
            return Err(format!("Sim-Thread: {e}"));
        }
    };
    threads.push(t);
    Ok(SimHandle {
        engine: Some(engine),
        stop,
        threads,
        dir: Some(temp),
    })
}

fn split_call(s: &str) -> Result<(String, u8), String> {
    let s = s.trim().to_uppercase();
    match s.split_once('-') {
        Some((c, n)) => Ok((
            c.to_string(),
            n.parse().map_err(|_| format!("Ungültige SSID in {s}"))?,
        )),
        None if !s.is_empty() => Ok((s, 0)),
        None => Err("Rufzeichen fehlt".into()),
    }
}

/// Längste erlaubte Befehlszeile (Puffergröße je Sitzung).
const MAX_LINE: usize = 4096;

struct Session {
    remote: String,
    base: String,
    buf: String,
    /// Verfahren für `BIN` (`ALTER BINMODE`).
    binmode: TransferProtocol,
    /// Prüfsumme der Testdatei, solange `BIN` sendet.
    bin_tx: Option<BinTx>,
}

/// Prüfsumme der gesendeten Testdatei je Verfahren.
enum BinTx {
    AutoBin(u16),
    /// MD5 als Hex.
    Didadit(String),
    /// YAPP prüft blockweise (YAPP-C), keine Gesamtprüfsumme.
    Yapp,
}

fn handle_event(
    eng: &EngineHandle,
    sim_call: &str,
    dir: &Path,
    sessions: &mut HashMap<SessionId, Session>,
    e: Event,
) {
    match e {
        Event::SessionOpened {
            id,
            remote,
            incoming,
            ..
        } => {
            println!(
                "Sitzung {}: {remote} {}",
                id.0,
                if incoming {
                    "verbunden (eingehend)"
                } else {
                    "verbunden"
                }
            );
            if incoming {
                let base = remote.split('-').next().unwrap_or(&remote).to_string();
                send(eng, id, greeting(&base, sim_call));
                sessions.insert(
                    id,
                    Session {
                        remote,
                        base,
                        buf: String::new(),
                        binmode: TransferProtocol::AutoBin,
                        bin_tx: None,
                    },
                );
            }
        }
        Event::SessionState { id, state, reason } => {
            let who = sessions.get(&id).map(|s| s.remote.as_str()).unwrap_or("?");
            let what = match reason {
                Some(DisconnectReason::Local) => "getrennt (von hier)",
                Some(DisconnectReason::Remote) => "getrennt (Gegenstelle)",
                Some(DisconnectReason::Timeout) => "getrennt (Zeitüberschreitung)",
                Some(DisconnectReason::Refused) => "abgelehnt",
                None => match state {
                    LinkState::Disconnected => "getrennt",
                    LinkState::Connecting => "Verbindungsaufbau",
                    LinkState::Connected => "verbunden",
                    LinkState::TimerRecovery => "Wiederholung (Timer-Recovery)",
                    LinkState::Disconnecting => "Trennung läuft",
                },
            };
            println!("Sitzung {} ({who}): {what}", id.0);
            if reason.is_some() {
                sessions.remove(&id);
            }
        }
        Event::SessionData { id, text, .. } => {
            let Some(s) = sessions.get_mut(&id) else {
                return;
            };
            if s.buf.len() + text.len() > MAX_LINE {
                println!("Sitzung {} ({}): Zeile zu lang, verworfen", id.0, s.remote);
                s.buf.clear();
                send(
                    eng,
                    id,
                    format!("Zeile zu lang\n{}", prompt(&s.base, sim_call)),
                );
                return;
            }
            s.buf.push_str(&text);
            while let Some(pos) = s.buf.find('\n') {
                let line: String = s.buf.drain(..=pos).collect();
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                // Protokollzeilen (`#OK#`, `#DIDADIT#`, `#BIN#` …) sind
                // keine Befehle (wie OpenBCM).
                if line.starts_with('#') {
                    continue;
                }
                println!("Sitzung {} ({}): Befehl {line}", id.0, s.remote);
                if line.eq_ignore_ascii_case("BIN") {
                    let mode = s.binmode;
                    start_bin(eng, id, s, sim_call, dir, mode);
                    continue;
                }
                let mut words = line.split_whitespace();
                let cmd = words.next().unwrap_or("").to_ascii_uppercase();
                if cmd == "YGET" {
                    // Wie OpenBCM `FS YGET`: SI sofort, ohne Text davor. (Die
                    // echte Box schickt im Fileserver ein LF im selben Frame
                    // mit; das deckt der Engine-Test
                    // `yapp_si_after_line_ends_starts_receive` ab.)
                    start_bin(eng, id, s, sim_call, dir, TransferProtocol::Yapp);
                    continue;
                }
                if cmd == "YPUT" {
                    // Wie OpenBCM: erst diese Zeile, dann wartet die Box auf
                    // SI (der Empfang startet am Frame `05 01`).
                    let reply = match words.next() {
                        Some(name) => format!("Now waiting for YAPP-file {name}\n"),
                        None => format!("YPUT <datei>\n{}", prompt(&s.base, sim_call)),
                    };
                    send(eng, id, reply);
                    continue;
                }
                if let Some(mode) = parse_binmode(line) {
                    let reply = match mode {
                        Some(m) => {
                            s.binmode = m;
                            format!("Binmode {}\n", m.label().to_uppercase())
                        }
                        None => "Binmode: DIDADIT oder AUTOBIN\n".to_string(),
                    };
                    send(eng, id, format!("{reply}{}", prompt(&s.base, sim_call)));
                    continue;
                }
                if line.eq_ignore_ascii_case("DPUT") {
                    // Der Empfang startet ohnehin an der Zeile `#DIDADIT#`.
                    send(eng, id, "Waiting for DIDADIT file\n".into());
                    continue;
                }
                let (reply, quit) = answer(line, &s.base, sim_call);
                send(eng, id, reply);
                if quit {
                    let _ = eng.command(Command::Disconnect { session: id });
                    s.buf.clear();
                    break;
                }
            }
        }
        Event::Transfer { id, transfer } => {
            let Some(s) = sessions.get_mut(&id) else {
                return;
            };
            handle_transfer(eng, id, s, sim_call, &transfer);
        }
        _ => {}
    }
}

/// Name der Testdatei der Sim.
const BIN_NAME: &str = "test.bin";

/// Feste Testdatei: 4096 Bytes `i*7 mod 256` (enthält CR und LF), dazu
/// ein eingebettetes `#BIN#` hinter einem CR.
fn test_file() -> Vec<u8> {
    let mut v: Vec<u8> = (0..4096usize).map(|i| (i * 7 % 256) as u8).collect();
    let marker = b"\r#BIN#9\r";
    v[1000..1000 + marker.len()].copy_from_slice(marker);
    v
}

/// CRC-THP einer Datei, blockweise gelesen (nicht die ganze Datei im Speicher).
fn file_crc(path: &Path) -> std::io::Result<u16> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut crc = 0u16;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(crc);
        }
        crc = crc_thp(crc, &buf[..n]);
    }
}

fn bin_line(tag: &str, crc: u16) -> String {
    format!("{tag} OK {crc:05}/{crc:04X}h\n")
}

/// Erfolgsmeldung DIDADIT: erste 8 Zeichen der MD5 und Größe.
fn didadit_line(tag: &str, md5: &str, size: u64) -> String {
    format!("{tag} OK {}, {size} Bytes\n", &md5[..8.min(md5.len())])
}

/// `ALTER BINMODE <modus>` bzw. `A B <modus>` (Groß/klein egal):
/// `Some(None)` = Befehl ohne gültigen Modus.
fn parse_binmode(line: &str) -> Option<Option<TransferProtocol>> {
    let mut w = line.split_whitespace().map(str::to_ascii_uppercase);
    let cmd = w.next()?;
    let sub = w.next()?;
    if !(matches!(cmd.as_str(), "A" | "ALTER") && matches!(sub.as_str(), "B" | "BINMODE")) {
        return None;
    }
    Some(match w.next().as_deref() {
        Some("DIDADIT") => Some(TransferProtocol::Didadit),
        Some("AUTOBIN") => Some(TransferProtocol::AutoBin),
        _ => None,
    })
}

/// MD5 (Hex) einer Datei.
fn file_md5(path: &Path) -> std::io::Result<String> {
    std::fs::read(path).map(|d| md5_hex(&d))
}

fn start_bin(
    eng: &EngineHandle,
    id: SessionId,
    s: &mut Session,
    sim_call: &str,
    dir: &Path,
    protocol: TransferProtocol,
) {
    let data = test_file();
    let path = dir.join(BIN_NAME);
    let res = std::fs::write(&path, &data)
        .map_err(|e| e.to_string())
        .and_then(|()| {
            eng.command(Command::SendFile {
                session: id,
                path,
                compression: TxCompression::None,
                protocol,
            })
            .map_err(|e| e.to_string())
        });
    match res {
        Ok(_) => {
            s.bin_tx = Some(match protocol {
                TransferProtocol::Didadit => BinTx::Didadit(md5_hex(&data)),
                TransferProtocol::Yapp => BinTx::Yapp,
                _ => BinTx::AutoBin(crc_thp(0, &data)),
            })
        }
        Err(e) => send(
            eng,
            id,
            format!(
                "{}-TX Fehler: {e}\n{}",
                tag(protocol),
                prompt(&s.base, sim_call)
            ),
        ),
    }
}

fn handle_transfer(
    eng: &EngineHandle,
    id: SessionId,
    s: &mut Session,
    sim_call: &str,
    t: &TransferInfo,
) {
    let p = prompt(&s.base, sim_call);
    let didadit = t.protocol == TransferProtocol::Didadit;
    let yapp = t.protocol == TransferProtocol::Yapp;
    match (t.direction, t.state) {
        (TransferDirection::Rx, TransferState::Done) if yapp => {
            // Blöcke prüft YAPP-C selbst; `crc_ok` = Größe wie angekündigt.
            let reply = if t.crc_ok == Some(false) {
                "YAPP-RX Fehler\n"
            } else {
                "YAPP-RX OK\n"
            };
            println!(
                "Sitzung {} ({}): Datei {} empfangen (YAPP)",
                id.0, s.remote, t.name
            );
            send(eng, id, format!("{reply}{p}"));
        }
        (TransferDirection::Rx, TransferState::Done) if didadit => {
            let reply = if t.crc_ok == Some(false) {
                "DIDADIT-RX Fehler MD5\n".to_string()
            } else {
                match file_md5(Path::new(&t.path)) {
                    Ok(md5) => didadit_line("DIDADIT-RX", &md5, t.size),
                    Err(e) => format!("DIDADIT-RX Fehler: {e}\n"),
                }
            };
            println!(
                "Sitzung {} ({}): Datei {} empfangen (DIDADIT)",
                id.0, s.remote, t.name
            );
            send(eng, id, format!("{reply}{p}"));
        }
        (TransferDirection::Rx, TransferState::Done) => {
            let reply = if t.crc_ok == Some(false) {
                "CRC-Error\n".to_string()
            } else {
                match file_crc(Path::new(&t.path)) {
                    Ok(crc) => bin_line("BIN-RX", crc),
                    Err(e) => format!("BIN-RX Fehler: {e}\n"),
                }
            };
            println!(
                "Sitzung {} ({}): Datei {} empfangen",
                id.0, s.remote, t.name
            );
            send(eng, id, format!("{reply}{p}"));
        }
        (TransferDirection::Rx, TransferState::Failed | TransferState::Aborted) => {
            send(eng, id, format!("{}-RX Fehler\n{p}", tag(t.protocol)));
        }
        (TransferDirection::Tx, TransferState::Done) => match s.bin_tx.take() {
            Some(BinTx::AutoBin(crc)) => send(eng, id, format!("{}{p}", bin_line("BIN-TX", crc))),
            Some(BinTx::Didadit(md5)) => send(
                eng,
                id,
                format!("{}{p}", didadit_line("DIDADIT-TX", &md5, t.size)),
            ),
            Some(BinTx::Yapp) => send(eng, id, format!("YAPP-TX OK\n{p}")),
            None => {}
        },
        (TransferDirection::Tx, TransferState::Failed | TransferState::Aborted)
            if s.bin_tx.is_some() =>
        {
            s.bin_tx = None;
            send(eng, id, format!("{}-TX Fehler\n{p}", tag(t.protocol)));
        }
        _ => {}
    }
}

/// Kürzel in den Meldungen der Box.
fn tag(p: TransferProtocol) -> &'static str {
    match p {
        TransferProtocol::Didadit => "DIDADIT",
        TransferProtocol::Yapp => "YAPP",
        _ => "BIN",
    }
}

fn send(eng: &EngineHandle, id: SessionId, text: String) {
    if let Err(e) = eng.command(Command::Send { session: id, text }) {
        println!("Senden fehlgeschlagen: {e}");
    }
}

fn prompt(call: &str, sim_call: &str) -> String {
    format!("({call}) {sim_call} BBS >\n")
}

fn greeting(call: &str, sim_call: &str) -> String {
    format!(
        "OpenBCM-Sim V0.1 (hamterm-sim)\nHallo {call}, willkommen in der Test-Mailbox {sim_call}.\n\n{}",
        prompt(call, sim_call)
    )
}

/// Antwort auf eine Befehlszeile; `true` = danach Verbindung trennen.
fn answer(line: &str, call: &str, sim_call: &str) -> (String, bool) {
    let mut parts = line.split_whitespace();
    let cmd = parts.next().unwrap_or("").to_uppercase();
    let p = prompt(call, sim_call);
    match cmd.as_str() {
        "L" => (
            format!(
                "Nr    Von       Datum    Größe  Betreff\n\
                 4711  OE5DEF    19.11.   1.2k  Treffen Linz – Digi-Wartung\n\
                 4712  OE3ABC    20.11.    640  Re: AXUDP Test\n\
                 4713  DL1XYZ    20.11.   3.4k  Neuer Knoten JN58\n{p}"
            ),
            false,
        ),
        "R" => {
            let body = match parts.next() {
                Some("4711") => {
                    "Treffen Linz – Digi-Wartung\nWir treffen uns am Samstag zur Wartung des Digis.\n"
                }
                Some("4712") => "Re: AXUDP Test\nAXUDP läuft hier stabil, danke für den Test.\n",
                Some("4713") => "Neuer Knoten JN58\nDer neue Knoten ist ab sofort QRV.\n",
                _ => "Nachricht nicht gefunden.\n",
            };
            (format!("{body}{p}"), false)
        }
        "H" => (
            format!(
                "Befehle: L (Liste), R <nr> (lesen), BIN (Testdatei senden), \
                 ALTER BINMODE DIDADIT|AUTOBIN (Verfahren für BIN), \
                 DPUT (Datei per DIDADIT hochladen), YGET <datei> (Testdatei per YAPP), \
                 YPUT <datei> (Datei per YAPP hochladen), H (Hilfe), B (Ende)\n{p}"
            ),
            false,
        ),
        "B" | "Q" => ("73!\n".into(), true),
        _ => (format!("Unbekannter Befehl: {line}\n{p}"), false),
    }
}

/// Startet das UDP-Relay mit Verlust. Liefert (interner Engine-Port,
/// Relay-Port zur Engine hin).
fn spawn_relay(
    cfg: &SimConfig,
    stop: &Arc<AtomicBool>,
    threads: &mut Vec<JoinHandle<()>>,
) -> Result<(u16, u16), String> {
    let client: SocketAddr = (cfg.remote_host.as_str(), cfg.remote_port)
        .to_socket_addrs()
        .map_err(|e| format!("--remote: {e}"))?
        .min_by_key(|a| !a.is_ipv4())
        .ok_or("--remote nicht auflösbar")?;
    let bind_ip = if client.ip().is_loopback() {
        "127.0.0.1"
    } else {
        "0.0.0.0"
    };
    let outer = UdpSocket::bind((bind_ip, cfg.local_port))
        .map_err(|e| format!("Relay-Port {}: {e}", cfg.local_port))?;
    let inner = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| format!("Relay: {e}"))?;
    let inner_port = inner.local_addr().map_err(|e| e.to_string())?.port();
    let engine_port = {
        let t = UdpSocket::bind(("127.0.0.1", 0)).map_err(|e| format!("Relay: {e}"))?;
        t.local_addr().map_err(|e| e.to_string())?.port()
    };
    for s in [&outer, &inner] {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .map_err(|e| format!("Relay: {e}"))?;
    }
    let seed = cfg.seed.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
    });
    let loss = u64::from(cfg.loss_percent);
    let outer = Arc::new(outer);
    let inner = Arc::new(inner);
    let engine_addr = SocketAddr::from(([127, 0, 0, 1], engine_port));
    let rng = |salt: u64| (seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) | 1;
    // Client -> Engine
    let a = Relay {
        from: Arc::clone(&outer),
        to: Arc::clone(&inner),
        dest: engine_addr,
        peer: client,
        loss,
        rng: rng(1),
        stop: Arc::clone(stop),
    };
    // Engine -> Client
    let b = Relay {
        from: inner,
        to: outer,
        dest: client,
        peer: engine_addr,
        loss,
        rng: rng(2),
        stop: Arc::clone(stop),
    };
    threads.push(std::thread::spawn(move || a.run()));
    threads.push(std::thread::spawn(move || b.run()));
    Ok((engine_port, inner_port))
}

/// Eine Richtung des Relays: liest von `from`, verwirft mit `loss` Prozent,
/// sendet über `to` an `dest`. Endet, sobald `stop` gesetzt ist.
struct Relay {
    from: Arc<UdpSocket>,
    to: Arc<UdpSocket>,
    dest: SocketAddr,
    /// Erwartete Quelle; Datagramme von anderen Absendern werden verworfen.
    peer: SocketAddr,
    loss: u64,
    rng: u64,
    stop: Arc<AtomicBool>,
}

impl Relay {
    fn run(mut self) {
        let mut buf = [0u8; 2048];
        let mut backoff = Duration::from_millis(10);
        while !self.stop.load(Ordering::Relaxed) {
            let (n, src) = match self.from.recv_from(&mut buf) {
                Ok(r) => {
                    backoff = Duration::from_millis(10);
                    r
                }
                // Lese-Zeitüberschreitung: normal, nur Stopp-Flag prüfen.
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue
                }
                Err(_) => {
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(1));
                    continue;
                }
            };
            if src != self.peer {
                continue;
            }
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            if self.rng % 100 < self.loss {
                continue;
            }
            let _ = self.to.send_to(&buf[..n], self.dest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_drops_datagrams_from_foreign_sources() {
        let bind = || UdpSocket::bind("127.0.0.1:0").unwrap();
        let (listen, via, dest, peer, foreign) = (bind(), bind(), bind(), bind(), bind());
        let to = |s: &UdpSocket| s.local_addr().unwrap();
        listen
            .set_read_timeout(Some(Duration::from_millis(50)))
            .unwrap();
        dest.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let listen_addr = to(&listen);
        let stop = Arc::new(AtomicBool::new(false));
        let relay = Relay {
            from: Arc::new(listen),
            to: Arc::new(via),
            dest: to(&dest),
            peer: to(&peer),
            loss: 0,
            rng: 1,
            stop: Arc::clone(&stop),
        };
        let t = std::thread::spawn(move || relay.run());
        foreign.send_to(b"fremd", listen_addr).unwrap();
        peer.send_to(b"ok", listen_addr).unwrap();
        let mut buf = [0u8; 16];
        let (n, _) = dest.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"ok");
        dest.set_read_timeout(Some(Duration::from_millis(300)))
            .unwrap();
        assert!(
            dest.recv_from(&mut buf).is_err(),
            "Fremddatagramm weitergeleitet"
        );
        stop.store(true, Ordering::Relaxed);
        t.join().unwrap();
    }

    #[test]
    fn binmode_parsing() {
        assert_eq!(
            parse_binmode("alter binmode didadit"),
            Some(Some(TransferProtocol::Didadit))
        );
        assert_eq!(
            parse_binmode("A B AutoBin"),
            Some(Some(TransferProtocol::AutoBin))
        );
        assert_eq!(parse_binmode("ALTER BINMODE YAPP"), Some(None));
        assert_eq!(parse_binmode("ALTER X"), None);
        assert_eq!(parse_binmode("BIN"), None);
    }

    #[test]
    fn unknown_command_is_answered() {
        let (r, quit) = answer("X", "OE2WAO", "OE0SIM-8");
        assert!(!quit);
        assert!(r.starts_with("Unbekannter Befehl: X\n"));
    }
}
