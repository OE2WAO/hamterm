//! NET-Client (APRS-IS): Verbindung zum obersten erreichbaren Server der
//! Prioritätsliste, Anmeldung, Empfang von Zeilen, Senden mit Mindestabstand,
//! Rückkehr zum höheren Server.
//!
//! Ein Durchlauf probiert die Liste von oben. Endet eine Verbindung durch die
//! Lebenszeichen-Frist (`idle`) oder bestand sie kürzer als `stable` nach `Up`,
//! gilt das als Fehlschlag dieses Servers: der Durchlauf geht beim nächsten
//! Server weiter; am Listenende folgt die Wartezeit (`Waiting`). Der Zähler der
//! Wartezeiten wird erst zurückgesetzt, wenn eine Verbindung `stable` lang
//! bestanden hat. Jedes andere Ende (Server trennt, Lesefehler) einer stabilen
//! Verbindung startet sofort einen neuen Durchlauf von oben. Noch nicht
//! gesendete Zeilen werden beim Trennen verworfen.
//!
//! Eine neue Serverliste (`NetCmd::Servers`) gilt ohne Neustart: Steht der
//! verbundene Server weiter in der Liste, bleibt die Verbindung bestehen; steht
//! nun ein Server darüber, wird dieser sofort im Hintergrund versucht (wie die
//! Rückkehr zum höheren Server). Fehlt er in der Liste oder besteht gerade keine
//! Verbindung, beginnt sofort ein neuer Durchlauf von oben.

use hamterm_aprs::is::{login_line, parse_logresp, parse_server, Logresp};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{sleep, sleep_until, timeout, timeout_at, Instant};

/// Zeilen ab dieser Länge (ohne Zeilenende) werden verworfen.
pub const MAX_LINE: usize = 512;

/// Einstellungen für eine NET-Verbindung.
#[derive(Clone, Debug, PartialEq)]
pub struct NetConfig {
    /// Nur eingeschaltete Server, in Prioritätsfolge (`host[:port]`).
    pub servers: Vec<String>,
    pub call: String,
    pub passcode: Option<String>,
    pub version: String,
    pub filter: String,
}

/// Zeiten des NET-Clients; nur für Tests von den Vorgaben abweichend.
#[derive(Clone, Debug, PartialEq)]
pub struct NetTiming {
    pub connect: Duration,
    pub logresp: Duration,
    pub idle: Duration,
    pub backoff: Vec<Duration>,
    pub promote: Duration,
    pub send_gap: Duration,
    /// Mindestdauer nach `Up`, ab der eine Verbindung als stabil gilt.
    pub stable: Duration,
}

impl Default for NetTiming {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            logresp: Duration::from_secs(30),
            idle: Duration::from_secs(120),
            backoff: [30, 60, 120, 300]
                .into_iter()
                .map(Duration::from_secs)
                .collect(),
            promote: Duration::from_secs(600),
            send_gap: Duration::from_secs(2),
            stable: Duration::from_secs(60),
        }
    }
}

/// Befehle an den NET-Client.
#[derive(Clone, Debug, PartialEq)]
pub enum NetCmd {
    /// Fertige Zeile mit CRLF.
    Line(String),
    /// Neuer Serverfilter.
    Filter(String),
    /// Neue Serverliste (nur eingeschaltete Server, in Prioritätsfolge).
    Servers(Vec<String>),
}

/// Meldungen des NET-Clients.
#[derive(Clone, Debug, PartialEq)]
pub enum NetEvent {
    Connecting { addr: String },
    Up { addr: String, verified: bool },
    Line(Vec<u8>),
    Down { addr: String, reason: String },
    Waiting { retry_ms: u64 },
}

/// Griff auf den laufenden NET-Client.
pub struct NetHandle {
    pub cmd: mpsc::UnboundedSender<NetCmd>,
    pub events: mpsc::UnboundedReceiver<NetEvent>,
}

/// Startet den NET-Client als tokio-Task (muss innerhalb einer tokio-Laufzeit
/// aufgerufen werden). Der Task endet und trennt die Verbindung, sobald alle
/// Sender von `cmd` verworfen sind.
pub fn spawn_net(cfg: NetConfig, timing: NetTiming) -> NetHandle {
    let (cmd, cmd_rx) = mpsc::unbounded_channel();
    let (ev_tx, events) = mpsc::unbounded_channel();
    tokio::spawn(run(cfg, timing, cmd_rx, ev_tx));
    NetHandle { cmd, events }
}

type EvTx = mpsc::UnboundedSender<NetEvent>;
type CmdRx = mpsc::UnboundedReceiver<NetCmd>;

/// Ein Eintrag der Serverliste.
struct Server {
    /// Wie eingestellt (für Meldungen).
    addr: String,
    host: String,
    port: u16,
}

/// Anmeldedaten (ohne Filter, der sich zur Laufzeit ändert).
struct Login {
    call: String,
    passcode: Option<String>,
    version: String,
}

/// Liest Zeilen (LF oder CRLF); überlange und leere Zeilen werden verworfen.
struct LineReader {
    r: OwnedReadHalf,
    buf: Vec<u8>,
    /// Rest einer überlangen Zeile bis zum nächsten Zeilenende überspringen.
    skip: bool,
}

impl LineReader {
    fn new(r: OwnedReadHalf) -> Self {
        Self {
            r,
            buf: Vec::new(),
            skip: false,
        }
    }

    /// Nächste Zeile ohne Zeilenende; `None` bei Verbindungsende.
    /// Abbruchsicher: Daten gehen nur beim `read` verloren, das dann nichts gelesen hat.
    async fn next_line(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        let mut tmp = [0u8; 2048];
        loop {
            if let Some(line) = self.take_line() {
                return Ok(Some(line));
            }
            let n = self.r.read(&mut tmp).await?;
            if n == 0 {
                return Ok(None);
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
    }

    fn take_line(&mut self) -> Option<Vec<u8>> {
        loop {
            let Some(i) = self.buf.iter().position(|&b| b == b'\n') else {
                if self.buf.len() > MAX_LINE {
                    self.buf.clear();
                    self.skip = true;
                }
                return None;
            };
            let mut line: Vec<u8> = self.buf.drain(..=i).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if std::mem::take(&mut self.skip) || line.is_empty() || line.len() >= MAX_LINE {
                continue;
            }
            return Some(line);
        }
    }
}

/// Eine angemeldete Verbindung.
struct Conn {
    /// Platz in der Serverliste.
    idx: usize,
    addr: String,
    verified: bool,
    /// Filter, mit dem angemeldet wurde.
    filter: String,
    reader: LineReader,
    writer: OwnedWriteHalf,
}

/// Serverkommentar (`#`), nicht als Datenzeile melden.
fn is_comment(line: &[u8]) -> bool {
    line.first() == Some(&b'#')
}

/// Verbindet, meldet an und wartet auf die logresp (höchstens `timing.logresp`).
/// Datenzeilen davor gehen an `forward` (bei Probeanmeldungen `None`: verworfen).
async fn login_to(
    s: &Server,
    idx: usize,
    login: &Login,
    filter: String,
    timing: &NetTiming,
    forward: Option<&EvTx>,
) -> Result<Conn, String> {
    let stream = timeout(
        timing.connect,
        TcpStream::connect((s.host.as_str(), s.port)),
    )
    .await
    .map_err(|_| "Zeitüberschreitung beim Verbindungsaufbau".to_string())?
    .map_err(|e| e.to_string())?;
    let _ = stream.set_nodelay(true);
    let (r, mut writer) = stream.into_split();
    let line = login_line(
        &login.call,
        login.passcode.as_deref(),
        &login.version,
        &filter,
    );
    writer
        .write_all(line.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    let mut reader = LineReader::new(r);
    let deadline = Instant::now() + timing.logresp;
    let verified = loop {
        match timeout_at(deadline, reader.next_line()).await {
            // Keine logresp: nur Empfang.
            Err(_) => break false,
            Ok(Err(e)) => return Err(e.to_string()),
            Ok(Ok(None)) => return Err("vom Server getrennt".into()),
            Ok(Ok(Some(line))) => {
                if let Some(r) = parse_logresp(&line, &login.call) {
                    break r == Logresp::Verified;
                }
                if let (Some(ev), false) = (forward, is_comment(&line)) {
                    let _ = ev.send(NetEvent::Line(line));
                }
            }
        }
    };
    Ok(Conn {
        idx,
        addr: s.addr.clone(),
        verified,
        filter,
        reader,
        writer,
    })
}

/// Serverliste aus den Einstellungen; unlesbare Einträge entfallen.
fn parse_servers(list: &[String]) -> Arc<Vec<Server>> {
    Arc::new(
        list.iter()
            .filter_map(|a| {
                let (host, port) = parse_server(a)?;
                Some(Server {
                    addr: a.trim().to_string(),
                    host,
                    port,
                })
            })
            .collect(),
    )
}

/// Ausgang von `without_conn`.
enum Flow<T> {
    /// `fut` ist fertig.
    Done(T),
    /// Neue Serverliste: `fut` abgebrochen.
    Servers(Vec<String>),
    /// Alle Befehlssender geschlossen.
    Stop,
}

/// Wartet auf `fut` und behandelt dabei Befehle ohne Verbindung: Zeilen werden
/// verworfen, ein Filter gemerkt; eine neue Serverliste bricht `fut` ab.
async fn without_conn<F: Future>(cmd: &mut CmdRx, filter: &mut String, fut: F) -> Flow<F::Output> {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            r = &mut fut => return Flow::Done(r),
            c = cmd.recv() => match c {
                None => return Flow::Stop,
                Some(NetCmd::Line(_)) => {}
                Some(NetCmd::Filter(f)) => *filter = f,
                Some(NetCmd::Servers(list)) => return Flow::Servers(list),
            },
        }
    }
}

/// Hintergrundanmeldung bei einem höheren Server.
type Probe = Pin<Box<dyn Future<Output = Option<Conn>> + Send>>;

/// Probiert die Server über `upto` der Reihe nach; der erste, dessen Anmeldung
/// mindestens so gut ist wie die bestehende (verifiziert vor unverifiziert), gewinnt.
fn probe_higher(
    servers: Arc<Vec<Server>>,
    upto: usize,
    login: Arc<Login>,
    filter: String,
    verified: bool,
    timing: NetTiming,
) -> Probe {
    Box::pin(async move {
        for (idx, s) in servers.iter().enumerate().take(upto) {
            if let Ok(c) = login_to(s, idx, &login, filter.clone(), &timing, None).await {
                if c.verified >= verified {
                    return Some(c);
                }
            }
        }
        None
    })
}

/// Wie eine bestehende Verbindung endet.
enum Ended {
    /// Alle Befehlssender geschlossen.
    Stop,
    Down {
        addr: String,
        reason: String,
        /// Platz des Servers in der Liste.
        idx: usize,
        /// Bestand mindestens `stable` lang.
        stable: bool,
        /// Fehlschlag des Servers (Lebenszeichen-Frist oder nicht stabil):
        /// Durchlauf beim nächsten Server fortsetzen.
        failure: bool,
    },
}

async fn run(cfg: NetConfig, timing: NetTiming, mut cmd: CmdRx, ev: EvTx) {
    let mut servers = parse_servers(&cfg.servers);
    let login = Arc::new(Login {
        call: cfg.call,
        passcode: cfg.passcode.filter(|p| !p.is_empty()),
        version: cfg.version,
    });
    let mut filter = cfg.filter;
    let mut failed_passes = 0usize;
    // Erster Server des nächsten Durchlaufs.
    let mut start = 0usize;
    loop {
        let mut found = None;
        // Neue Serverliste während des Durchlaufs.
        let mut renewed = None;
        let list = servers.clone();
        for (idx, s) in list.iter().enumerate().skip(start) {
            let _ = ev.send(NetEvent::Connecting {
                addr: s.addr.clone(),
            });
            let f = filter.clone();
            let attempt = login_to(s, idx, &login, f, &timing, Some(&ev));
            match without_conn(&mut cmd, &mut filter, attempt).await {
                Flow::Stop => return,
                Flow::Servers(l) => {
                    renewed = Some(l);
                    break;
                }
                Flow::Done(Ok(c)) => {
                    found = Some(c);
                    break;
                }
                Flow::Done(Err(_)) => {}
            }
        }
        start = 0;
        if let Some(l) = renewed {
            // Sofort von oben mit der neuen Liste.
            servers = parse_servers(&l);
            failed_passes = 0;
            continue;
        }
        let Some(conn) = found else {
            let wait = timing
                .backoff
                .get(failed_passes)
                .or(timing.backoff.last())
                .copied()
                .unwrap_or(Duration::from_secs(300));
            failed_passes += 1;
            let _ = ev.send(NetEvent::Waiting {
                retry_ms: wait.as_millis() as u64,
            });
            match without_conn(&mut cmd, &mut filter, sleep(wait)).await {
                Flow::Stop => return,
                Flow::Servers(l) => {
                    servers = parse_servers(&l);
                    failed_passes = 0;
                }
                Flow::Done(()) => {}
            }
            continue;
        };
        match connected(
            conn,
            &mut servers,
            &login,
            &timing,
            &mut cmd,
            &mut filter,
            &ev,
        )
        .await
        {
            Ended::Stop => return,
            Ended::Down {
                addr,
                reason,
                idx,
                stable,
                failure,
            } => {
                let _ = ev.send(NetEvent::Down { addr, reason });
                if stable {
                    failed_passes = 0;
                }
                if failure {
                    start = idx + 1;
                }
            }
        }
    }
}

/// Meldet `Up` und gleicht den Filter an, falls er sich seit der Anmeldung geändert hat.
async fn announce(conn: &mut Conn, filter: &str, ev: &EvTx) -> std::io::Result<()> {
    let _ = ev.send(NetEvent::Up {
        addr: conn.addr.clone(),
        verified: conn.verified,
    });
    if conn.filter != filter {
        send_filter(conn, filter).await?;
    }
    Ok(())
}

async fn send_filter(conn: &mut Conn, filter: &str) -> std::io::Result<()> {
    let line = format!("#filter {filter}\r\n");
    conn.writer.write_all(line.as_bytes()).await?;
    conn.filter = filter.to_string();
    Ok(())
}

/// Betreibt eine angemeldete Verbindung bis zu ihrem Ende. Eine neue
/// Serverliste wird in `servers` übernommen.
async fn connected(
    mut conn: Conn,
    servers: &mut Arc<Vec<Server>>,
    login: &Arc<Login>,
    timing: &NetTiming,
    cmd: &mut CmdRx,
    filter: &mut String,
    ev: &EvTx,
) -> Ended {
    // Zeitpunkt von `Up` der aktuellen Verbindung.
    let mut up_at = Instant::now();
    let down = |conn: &Conn, up_at: Instant, idle: bool, reason: String| {
        let stable = up_at.elapsed() >= timing.stable;
        Ended::Down {
            addr: conn.addr.clone(),
            reason,
            idx: conn.idx,
            stable,
            failure: idle || !stable,
        }
    };
    if let Err(e) = announce(&mut conn, filter, ev).await {
        return down(&conn, up_at, false, e.to_string());
    }
    let mut queue: VecDeque<String> = VecDeque::new();
    let mut next_send = Instant::now();
    let mut idle_at = Instant::now() + timing.idle;
    let mut promote_at = Instant::now() + timing.promote;
    let mut probe: Option<Probe> = None;
    loop {
        tokio::select! {
            line = conn.reader.next_line() => match line {
                Ok(Some(line)) => {
                    idle_at = Instant::now() + timing.idle;
                    if !is_comment(&line) {
                        let _ = ev.send(NetEvent::Line(line));
                    }
                }
                Ok(None) => return down(&conn, up_at, false, "vom Server getrennt".into()),
                Err(e) => return down(&conn, up_at, false, e.to_string()),
            },
            _ = sleep_until(idle_at) => {
                let secs = timing.idle.as_secs();
                return down(&conn, up_at, true, format!("seit {secs} s keine Daten"));
            }
            c = cmd.recv() => match c {
                None => return Ended::Stop,
                Some(NetCmd::Line(l)) => queue.push_back(l),
                Some(NetCmd::Filter(f)) => {
                    *filter = f;
                    if let Err(e) = send_filter(&mut conn, filter).await {
                        return down(&conn, up_at, false, e.to_string());
                    }
                }
                Some(NetCmd::Servers(list)) => {
                    *servers = parse_servers(&list);
                    // Eine laufende Probe gilt der alten Liste.
                    probe = None;
                    let Some(idx) = servers.iter().position(|s| s.addr == conn.addr) else {
                        // Server nicht mehr in der Liste: sofort von oben.
                        return Ended::Down {
                            addr: conn.addr.clone(),
                            reason: "Server nicht mehr in der Liste".into(),
                            idx: conn.idx,
                            stable: up_at.elapsed() >= timing.stable,
                            failure: false,
                        };
                    };
                    conn.idx = idx;
                    if idx > 0 {
                        // Höheren Server sofort versuchen, nicht erst nach `promote`.
                        probe = Some(probe_higher(
                            servers.clone(),
                            idx,
                            login.clone(),
                            filter.clone(),
                            conn.verified,
                            timing.clone(),
                        ));
                    }
                }
            },
            _ = sleep_until(next_send), if !queue.is_empty() => {
                let line = queue.pop_front().unwrap_or_default();
                if let Err(e) = conn.writer.write_all(line.as_bytes()).await {
                    return down(&conn, up_at, false, e.to_string());
                }
                next_send = Instant::now() + timing.send_gap;
            }
            _ = sleep_until(promote_at), if conn.idx > 0 && probe.is_none() => {
                probe = Some(probe_higher(
                    servers.clone(),
                    conn.idx,
                    login.clone(),
                    filter.clone(),
                    conn.verified,
                    timing.clone(),
                ));
            }
            higher = async { probe.as_mut().expect("Probe läuft").await }, if probe.is_some() => {
                probe = None;
                promote_at = Instant::now() + timing.promote;
                if let Some(new) = higher {
                    // Erst nach erfolgreicher Anmeldung beim höheren Server trennen.
                    let old = std::mem::replace(&mut conn, new);
                    idle_at = Instant::now() + timing.idle;
                    up_at = Instant::now();
                    let res = announce(&mut conn, filter, ev).await;
                    drop(old);
                    if let Err(e) = res {
                        return down(&conn, up_at, false, e.to_string());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hamterm_aprs::is::login_line;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;
    use tokio::time::{timeout, Instant};

    const CALL: &str = "OE2WAO-9";

    /// Was der nachgebaute Server erlebt.
    #[derive(Debug, PartialEq)]
    enum Seen {
        Line(String, Instant),
        Eof,
    }

    /// Verhalten des nachgebauten Servers.
    struct Fake {
        /// `verified`/`unverified`; `None`: keine logresp.
        reply: Option<&'static str>,
        /// Zeilen nach der logresp.
        extra: Vec<String>,
        /// Verzögerung der logresp.
        delay: Duration,
        /// Aus: angenommene Verbindungen werden sofort geschlossen.
        alive: Arc<AtomicBool>,
        /// Verbindung so lange nach der logresp schließen.
        close_after: Option<Duration>,
    }

    impl Fake {
        fn new(reply: Option<&'static str>) -> Self {
            Self {
                reply,
                extra: Vec::new(),
                delay: Duration::ZERO,
                alive: Arc::new(AtomicBool::new(true)),
                close_after: None,
            }
        }
    }

    /// Startet einen nachgebauten APRS-IS-Server; liefert Adresse und
    /// Kanal mit empfangenen Zeilen und Verbindungsenden.
    async fn fake_server(f: Fake) -> (String, mpsc::UnboundedReceiver<Seen>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let (tx, rx) = mpsc::unbounded_channel();
        let f = Arc::new(f);
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = l.accept().await else {
                    return;
                };
                if !f.alive.load(Ordering::SeqCst) {
                    drop(sock);
                    continue;
                }
                let (tx, f) = (tx.clone(), f.clone());
                tokio::spawn(async move {
                    let (r, mut w) = sock.into_split();
                    let mut r = BufReader::new(r);
                    let mut first = true;
                    loop {
                        let mut line = String::new();
                        match r.read_line(&mut line).await {
                            Ok(0) | Err(_) => {
                                let _ = tx.send(Seen::Eof);
                                return;
                            }
                            Ok(_) => {}
                        }
                        let _ = tx.send(Seen::Line(line, Instant::now()));
                        if std::mem::take(&mut first) {
                            tokio::time::sleep(f.delay).await;
                            let mut out = String::new();
                            if let Some(state) = f.reply {
                                out.push_str(&format!(
                                    "# logresp {CALL} {state}, server T2TEST\r\n"
                                ));
                            }
                            for e in &f.extra {
                                out.push_str(e);
                            }
                            let _ = w.write_all(out.as_bytes()).await;
                            if let Some(d) = f.close_after {
                                tokio::time::sleep(d).await;
                                return;
                            }
                        }
                    }
                });
            }
        });
        (addr, rx)
    }

    /// Adresse, auf der niemand lauscht.
    /// Adresse, an der niemand annimmt. Der Port bleibt belegt, solange der
    /// Wert lebt (gebunden, ohne `listen`: Verbindungen werden abgewiesen).
    /// Vorher wurde er gleich wieder frei, und ein parallel laufender Test
    /// konnte dort seinen Testserver starten (CI 24.12.2026: Verbindung statt
    /// Wartezeit, fremde Anmeldung im Filtertest).
    struct DeadAddr {
        addr: String,
        _sock: tokio::net::TcpSocket,
    }

    impl std::ops::Deref for DeadAddr {
        type Target = str;
        fn deref(&self) -> &str {
            &self.addr
        }
    }

    fn dead_addr() -> DeadAddr {
        let sock = tokio::net::TcpSocket::new_v4().unwrap();
        sock.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let addr = sock.local_addr().unwrap().to_string();
        DeadAddr { addr, _sock: sock }
    }

    fn cfg(servers: &[&str]) -> NetConfig {
        NetConfig {
            servers: servers.iter().map(|s| s.to_string()).collect(),
            call: CALL.into(),
            passcode: Some("12345".into()),
            version: "0.9.5".into(),
            filter: "m/50".into(),
        }
    }

    fn fast() -> NetTiming {
        NetTiming {
            connect: Duration::from_millis(500),
            logresp: Duration::from_millis(300),
            idle: Duration::from_secs(30),
            backoff: vec![Duration::from_millis(200), Duration::from_millis(400)],
            promote: Duration::from_millis(300),
            send_gap: Duration::from_millis(300),
            stable: Duration::from_secs(1),
        }
    }

    async fn next(h: &mut NetHandle) -> NetEvent {
        timeout(Duration::from_secs(5), h.events.recv())
            .await
            .expect("kein Ereignis")
            .expect("Kanal zu")
    }

    /// Wartet auf das erste Ereignis, das `pred` erfüllt; liefert die übersprungenen mit.
    async fn until(
        h: &mut NetHandle,
        pred: impl Fn(&NetEvent) -> bool,
    ) -> (NetEvent, Vec<NetEvent>) {
        let mut skipped = Vec::new();
        loop {
            let e = next(h).await;
            if pred(&e) {
                return (e, skipped);
            }
            skipped.push(e);
        }
    }

    async fn seen(rx: &mut mpsc::UnboundedReceiver<Seen>) -> Seen {
        timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("Server sieht nichts")
            .expect("Kanal zu")
    }

    fn up(addr: &str, verified: bool) -> NetEvent {
        NetEvent::Up {
            addr: addr.into(),
            verified,
        }
    }

    #[test]
    fn default_timing() {
        let t = NetTiming::default();
        assert_eq!(t.connect, Duration::from_secs(10));
        assert_eq!(t.logresp, Duration::from_secs(30));
        assert_eq!(t.idle, Duration::from_secs(120));
        assert_eq!(
            t.backoff,
            [30, 60, 120, 300].map(Duration::from_secs).to_vec()
        );
        assert_eq!(t.promote, Duration::from_secs(600));
        assert_eq!(t.send_gap, Duration::from_secs(2));
        assert_eq!(t.stable, Duration::from_secs(60));
    }

    #[tokio::test]
    async fn login_and_receive() {
        let mut f = Fake::new(Some("verified"));
        f.extra = vec![
            format!("OE5LONG>APRS:>{}\r\n", "x".repeat(600)),
            "OE5XYZ>APRS:>hi\r\n".into(),
            "# keepalive\r\n".into(),
        ];
        let (addr, mut srv) = fake_server(f).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: addr.clone() }
        );
        assert_eq!(next(&mut h).await, up(&addr, true));
        assert_eq!(
            next(&mut h).await,
            NetEvent::Line(b"OE5XYZ>APRS:>hi".to_vec())
        );
        match seen(&mut srv).await {
            Seen::Line(l, _) => assert_eq!(l, login_line(CALL, Some("12345"), "0.9.5", "m/50")),
            e => panic!("unerwartet: {e:?}"),
        }
        // Keine weitere Zeile (Kommentar und überlange Zeile verworfen).
        assert!(timeout(Duration::from_millis(300), h.events.recv())
            .await
            .is_err());
    }

    #[tokio::test]
    async fn lines_before_logresp_are_forwarded() {
        // Server ohne logresp: Zeilen kommen trotzdem an, nach der Frist `Up` unverifiziert.
        let mut f = Fake::new(None);
        f.extra = vec!["# javAPRSSrvr\r\n".into(), "OE5ABC>APRS:>vorher\r\n".into()];
        let (addr, _srv) = fake_server(f).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: addr.clone() }
        );
        assert_eq!(
            next(&mut h).await,
            NetEvent::Line(b"OE5ABC>APRS:>vorher".to_vec())
        );
        assert_eq!(next(&mut h).await, up(&addr, false));
    }

    #[tokio::test]
    async fn falls_back_to_second_server() {
        let dead = dead_addr();
        let (addr, _srv) = fake_server(Fake::new(Some("verified"))).await;
        let mut h = spawn_net(cfg(&[&dead, &addr]), fast());
        let (e, skipped) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&addr, true));
        assert_eq!(
            skipped,
            vec![
                NetEvent::Connecting {
                    addr: dead.to_string()
                },
                NetEvent::Connecting { addr: addr.clone() }
            ]
        );
    }

    #[tokio::test]
    async fn unverified_stays_receive_only() {
        let mut f = Fake::new(Some("unverified"));
        f.extra = vec!["OE5XYZ>APRS:>hi\r\n".into()];
        let (addr, _srv) = fake_server(f).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        let (e, _) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&addr, false));
        // Verbindung bleibt und empfängt.
        assert_eq!(
            next(&mut h).await,
            NetEvent::Line(b"OE5XYZ>APRS:>hi".to_vec())
        );
    }

    #[tokio::test]
    async fn idle_timeout_moves_on() {
        // Server 1 nimmt die Anmeldung an und schweigt dann: weiter mit Server 2.
        let (a1, _s1) = fake_server(Fake::new(Some("verified"))).await;
        let (a2, _s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        t.idle = Duration::from_millis(400);
        t.promote = Duration::from_secs(30);
        let mut h = spawn_net(cfg(&[&a1, &a2]), t);
        let (e, _) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a1, true));
        let started = Instant::now();
        match next(&mut h).await {
            NetEvent::Down { addr: a, .. } => assert_eq!(a, a1),
            e => panic!("unerwartet: {e:?}"),
        }
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: a2.clone() }
        );
        assert_eq!(next(&mut h).await, up(&a2, true));
        // Auch Server 2 schweigt: Listenende, also Wartezeit statt Server 1.
        assert!(matches!(next(&mut h).await, NetEvent::Down { .. }));
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 200 });
    }

    #[tokio::test]
    async fn short_lived_connection_backs_off() {
        // Server schließt gleich nach der logresp: keine enge Schleife.
        let mut f = Fake::new(Some("verified"));
        f.close_after = Some(Duration::ZERO);
        let (addr, mut srv) = fake_server(f).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: addr.clone() }
        );
        assert_eq!(next(&mut h).await, up(&addr, true));
        assert!(matches!(next(&mut h).await, NetEvent::Down { .. }));
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 200 });
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: addr.clone() }
        );
        assert_eq!(next(&mut h).await, up(&addr, true));
        assert!(matches!(next(&mut h).await, NetEvent::Down { .. }));
        // Zähler nicht zurückgesetzt: nächste Wartezeit länger.
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 400 });
        // Zwischen den ersten beiden Anmeldungen liegt die Wartezeit (200 ms).
        let mut logins = Vec::new();
        while logins.len() < 2 {
            if let Seen::Line(l, t) = seen(&mut srv).await {
                if l.starts_with("user ") {
                    logins.push(t);
                }
            }
        }
        let gap = logins[1] - logins[0];
        assert!(gap >= Duration::from_millis(150), "Abstand {gap:?}");
    }

    #[tokio::test]
    async fn stable_connection_reconnects_from_top_at_once() {
        // Verbindung bestand länger als `stable`, dann trennt der Server: sofort neu von oben.
        let mut f = Fake::new(Some("verified"));
        f.close_after = Some(Duration::from_millis(500));
        let (addr, _srv) = fake_server(f).await;
        let mut t = fast();
        t.stable = Duration::from_millis(200);
        let mut h = spawn_net(cfg(&[&addr]), t);
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert!(matches!(next(&mut h).await, NetEvent::Down { .. }));
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: addr.clone() }
        );
        assert_eq!(next(&mut h).await, up(&addr, true));
    }

    #[tokio::test]
    async fn backoff_when_none_reachable() {
        let (a, b) = (dead_addr(), dead_addr());
        let mut h = spawn_net(cfg(&[&a, &b]), fast());
        let connecting = |x: &str| NetEvent::Connecting { addr: x.into() };
        assert_eq!(next(&mut h).await, connecting(&a));
        assert_eq!(next(&mut h).await, connecting(&b));
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 200 });
        assert_eq!(next(&mut h).await, connecting(&a));
        assert_eq!(next(&mut h).await, connecting(&b));
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 400 });
        // Letzter Wert bleibt.
        assert_eq!(next(&mut h).await, connecting(&a));
        assert_eq!(next(&mut h).await, connecting(&b));
        assert_eq!(next(&mut h).await, NetEvent::Waiting { retry_ms: 400 });
    }

    #[tokio::test]
    async fn returns_to_higher_server() {
        let mut f1 = Fake::new(Some("verified"));
        f1.alive = Arc::new(AtomicBool::new(false));
        f1.delay = Duration::from_millis(400);
        let alive1 = f1.alive.clone();
        let (a1, mut s1) = fake_server(f1).await;
        let (a2, mut s2) = fake_server(Fake::new(Some("verified"))).await;
        // logresp-Frist länger als die Verzögerung von Server 1.
        let mut t = fast();
        t.logresp = Duration::from_secs(2);
        let mut h = spawn_net(cfg(&[&a1, &a2]), t);
        let (e, _) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a2, true));
        assert!(matches!(seen(&mut s2).await, Seen::Line(..)));

        alive1.store(true, Ordering::SeqCst);
        // Server 1 bekommt die Anmeldung; bis zur logresp bleibt Server 2 verbunden.
        loop {
            match seen(&mut s1).await {
                Seen::Line(l, _) if l.starts_with("user ") => break,
                _ => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(s2.try_recv().is_err(), "Server 2 zu früh getrennt");
        let (e, skipped) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a1, true));
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(seen(&mut s2).await, Seen::Eof);
    }

    #[tokio::test]
    async fn promotion_needs_equal_login() {
        let mut f1 = Fake::new(Some("unverified"));
        f1.alive = Arc::new(AtomicBool::new(false));
        let alive1 = f1.alive.clone();
        let (a1, mut s1) = fake_server(f1).await;
        let (a2, mut s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut h = spawn_net(cfg(&[&a1, &a2]), fast());
        let (e, _) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a2, true));
        assert!(matches!(seen(&mut s2).await, Seen::Line(..)));

        alive1.store(true, Ordering::SeqCst);
        // Mindestens zwei Probeanmeldungen bei Server 1, beide wieder getrennt.
        let mut logins = 0;
        while logins < 2 {
            if let Seen::Line(l, _) = seen(&mut s1).await {
                if l.starts_with("user ") {
                    logins += 1;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(h.events.try_recv().is_err(), "kein Wechsel erwartet");
        assert!(s2.try_recv().is_err(), "Server 2 darf verbunden bleiben");
    }

    /// Wartet auf die Anmeldezeile am nachgebauten Server.
    async fn login_seen(rx: &mut mpsc::UnboundedReceiver<Seen>) {
        loop {
            if let Seen::Line(l, _) = seen(rx).await {
                if l.starts_with("user ") {
                    return;
                }
            }
        }
    }

    fn list(servers: &[&str]) -> NetCmd {
        NetCmd::Servers(servers.iter().map(|s| s.to_string()).collect())
    }

    #[tokio::test]
    async fn servers_change_keeps_connection() {
        let (a1, mut s1) = fake_server(Fake::new(Some("verified"))).await;
        let (a2, mut s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        t.promote = Duration::from_secs(30);
        let mut h = spawn_net(cfg(&[&a1]), t);
        let (e, _) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a1, true));
        login_seen(&mut s1).await;

        // Neuer Server unten angefügt: Verbindung bleibt, kein Versuch bei Server 2.
        h.cmd.send(list(&[&a1, &a2])).unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(h.events.try_recv().is_err(), "keine Meldung erwartet");
        assert!(s1.try_recv().is_err(), "Server 1 bleibt ohne Unterbrechung");
        assert!(s2.try_recv().is_err(), "Server 2 nicht versucht");

        // Server 2 nach oben: sofort (nicht erst nach `promote`) im Hintergrund
        // anmelden, Server 1 erst danach trennen.
        h.cmd.send(list(&[&a2, &a1])).unwrap();
        let (e, skipped) = until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert_eq!(e, up(&a2, true));
        assert!(skipped.is_empty(), "{skipped:?}");
        login_seen(&mut s2).await;
        assert_eq!(seen(&mut s1).await, Seen::Eof);
    }

    #[tokio::test]
    async fn servers_change_drops_removed_server() {
        let (a1, mut s1) = fake_server(Fake::new(Some("verified"))).await;
        let (a2, _s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        // Instabil getrennt: dennoch sofort von oben, ohne Wartezeit.
        t.stable = Duration::from_secs(30);
        let mut h = spawn_net(cfg(&[&a1, &a2]), t);
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        login_seen(&mut s1).await;
        h.cmd.send(list(&[&a2])).unwrap();
        match next(&mut h).await {
            NetEvent::Down { addr, .. } => assert_eq!(addr, a1),
            e => panic!("unerwartet: {e:?}"),
        }
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: a2.clone() }
        );
        assert_eq!(next(&mut h).await, up(&a2, true));
        assert_eq!(seen(&mut s1).await, Seen::Eof);
    }

    #[tokio::test]
    async fn servers_change_while_waiting_starts_at_once() {
        let dead = dead_addr();
        let (a2, _s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        t.backoff = vec![Duration::from_secs(30)];
        let mut h = spawn_net(cfg(&[&dead]), t);
        until(&mut h, |e| matches!(e, NetEvent::Waiting { .. })).await;
        h.cmd.send(list(&[&a2, &dead])).unwrap();
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: a2.clone() }
        );
        assert_eq!(next(&mut h).await, up(&a2, true));
    }

    #[tokio::test]
    async fn servers_change_while_connecting_starts_from_top() {
        // Server 1 antwortet langsam; währenddessen kommt eine neue Liste.
        let mut f1 = Fake::new(Some("verified"));
        f1.delay = Duration::from_secs(3);
        let (a1, _s1) = fake_server(f1).await;
        let (a2, _s2) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        t.logresp = Duration::from_secs(4);
        let mut h = spawn_net(cfg(&[&a1]), t);
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: a1.clone() }
        );
        h.cmd.send(list(&[&a2, &a1])).unwrap();
        assert_eq!(
            next(&mut h).await,
            NetEvent::Connecting { addr: a2.clone() }
        );
        assert_eq!(next(&mut h).await, up(&a2, true));
    }

    #[tokio::test]
    async fn send_gap_respected() {
        let (addr, mut srv) = fake_server(Fake::new(Some("verified"))).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert!(matches!(seen(&mut srv).await, Seen::Line(..)));
        h.cmd.send(NetCmd::Line("A>B:eins\r\n".into())).unwrap();
        h.cmd.send(NetCmd::Line("A>B:zwei\r\n".into())).unwrap();
        let Seen::Line(l1, t1) = seen(&mut srv).await else {
            panic!("keine Zeile")
        };
        let Seen::Line(l2, t2) = seen(&mut srv).await else {
            panic!("keine Zeile")
        };
        assert_eq!(l1, "A>B:eins\r\n");
        assert_eq!(l2, "A>B:zwei\r\n");
        assert!(
            t2 - t1 >= Duration::from_millis(250),
            "Abstand {:?}",
            t2 - t1
        );
    }

    #[tokio::test]
    async fn lines_while_down_are_dropped() {
        let dead = dead_addr();
        let mut h = spawn_net(cfg(&[&dead]), fast());
        h.cmd.send(NetCmd::Line("A>B:weg\r\n".into())).unwrap();
        until(&mut h, |e| matches!(e, NetEvent::Waiting { .. })).await;
        // Läuft weiter, ohne zu hängen.
        until(&mut h, |e| matches!(e, NetEvent::Connecting { .. })).await;
    }

    #[tokio::test]
    async fn filter_command_sent() {
        let (addr, mut srv) = fake_server(Fake::new(Some("verified"))).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert!(matches!(seen(&mut srv).await, Seen::Line(..)));
        h.cmd.send(NetCmd::Filter("m/50 p/OE".into())).unwrap();
        match seen(&mut srv).await {
            Seen::Line(l, _) => assert_eq!(l, "#filter m/50 p/OE\r\n"),
            e => panic!("unerwartet: {e:?}"),
        }
    }

    #[tokio::test]
    async fn filter_remembered_for_next_login() {
        let (addr, mut srv) = fake_server(Fake::new(Some("verified"))).await;
        let mut t = fast();
        t.idle = Duration::from_millis(400);
        let mut h = spawn_net(cfg(&[&addr]), t);
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        h.cmd.send(NetCmd::Filter("r/47/13/100".into())).unwrap();
        until(&mut h, |e| matches!(e, NetEvent::Down { .. })).await;
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        let mut logins = Vec::new();
        while logins.len() < 2 {
            if let Seen::Line(l, _) = seen(&mut srv).await {
                if l.starts_with("user ") {
                    logins.push(l);
                }
            }
        }
        assert_eq!(
            logins[1],
            login_line(CALL, Some("12345"), "0.9.5", "r/47/13/100")
        );
    }

    #[tokio::test]
    async fn drop_cmd_closes_connection() {
        let (addr, mut srv) = fake_server(Fake::new(Some("verified"))).await;
        let mut h = spawn_net(cfg(&[&addr]), fast());
        until(&mut h, |e| matches!(e, NetEvent::Up { .. })).await;
        assert!(matches!(seen(&mut srv).await, Seen::Line(..)));
        drop(h.cmd);
        assert_eq!(seen(&mut srv).await, Seen::Eof);
        // Task beendet: Ereigniskanal schließt.
        assert_eq!(
            timeout(Duration::from_secs(5), h.events.recv())
                .await
                .unwrap(),
            None
        );
    }
}
