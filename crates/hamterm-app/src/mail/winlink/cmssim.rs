//! Nachgebauter Winlink-CMS (Telnet-Anmeldung + B2F, Serverseite) auf
//! 127.0.0.1 für Tests – Muster wie `mail/testbox.rs`. Die Serverrolle
//! ([`serve_cms`]) läuft über eine [`ByteLink`]: über TCP für Telnet und
//! als Packet-Gateway ([`CmsState::gateway`]) über eine Leitung im
//! Speicher, die der Test an eine AX.25-Sitzung hängt.
//!
//! Eigene Umsetzung der Serverrolle nach derselben Referenz wie
//! `b2f.rs` (wl2k-go, MIT-Lizenz: `transport/telnet/listen.go` für die
//! Aufforderungen „Callsign :“/„Password :“, `fbb/handshake.go`,
//! `fbb/b2f.go`, `fbb/secure.go`). Gemeinsam genutzt werden nur die
//! Bausteine `secure_login_response`, LZHUF und das Nachrichtenformat;
//! Vorschläge, Antworten und Blöcke liest und schreibt der Simulator
//! selbst. Ob er dem echten CMS entspricht, zeigt erst die Abnahme.
//!
//! Verhalten: Postfach je Rufzeichen (`deliver`), Passwort je Rufzeichen
//! (`add_account`). Eine angebotene Nachricht gilt erst als zugestellt,
//! wenn der Client nach den Blöcken seinen nächsten Zug beginnt (wie der
//! Client gesendete Nachrichten erst am nächsten Zeichen des Servers als
//! bestätigt ansieht). Vom Client gesendete Nachrichten landen in
//! `received(<Absender-Konto>)` und, falls ein Empfänger ein Konto des
//! Simulators ist, auch in dessen Postfach.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::ops::Deref;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use super::b2f::{secure_login_response, MAX_PROPOSALS};
use super::link::{ByteLink, LinkError};
use super::lzhuf;
use super::message::WlMessage;
use super::telnet::CMS_TELNET_PASSWORD;

const SOH: u8 = 1;
const STX: u8 = 2;
const EOT: u8 = 4;
/// Lesegrenze je Verbindung, damit hängende Tests enden.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
struct SimState {
    passwords: HashMap<String, String>,
    /// Zur Abholung bereit, je Rufzeichen.
    pending: HashMap<String, Vec<WlMessage>>,
    /// Vom Konto gesendet, je Rufzeichen.
    received: HashMap<String, Vec<WlMessage>>,
    /// Vorschläge mit diesen Mids mit „R“ ablehnen.
    reject: HashSet<String>,
    /// Nächste Abholung: ersten Block ganz, nächsten halb senden, dann trennen.
    drop_mid_block: bool,
    /// Nächste Sendung des Clients annehmen, dann ohne Bestätigung trennen.
    drop_after_receive: bool,
    /// Zähler der Verbindungen (für die Herausforderung).
    sessions: u32,
    /// Länge jedes vom Client empfangenen STX-Stücks.
    block_sizes: Vec<usize>,
}

/// Zustand des Simulators (Konten, Postfächer), geteilt zwischen
/// TCP-Zugang und Gateway-Simulatoren.
#[derive(Clone, Default)]
pub struct CmsState(Arc<Mutex<SimState>>);

/// Simulierter CMS mit TCP-Zugang (Telnet). Endet mit `Drop`. Konten und
/// Postfächer: über [`CmsState`] (`Deref`).
pub struct CmsSim {
    state: CmsState,
    stop: Arc<AtomicBool>,
    port: u16,
}

fn lock(s: &CmsState) -> MutexGuard<'_, SimState> {
    s.0.lock().unwrap_or_else(|e| e.into_inner())
}

fn key(call: &str) -> String {
    call.trim().to_uppercase()
}

impl CmsSim {
    /// Startet den Simulator auf 127.0.0.1 (freier Port).
    pub fn start() -> (CmsSim, u16) {
        let l = TcpListener::bind("127.0.0.1:0").expect("CmsSim bind");
        let port = l.local_addr().expect("addr").port();
        l.set_nonblocking(true).expect("nonblocking");
        let state = CmsState::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (st, sp) = (state.clone(), stop.clone());
        std::thread::spawn(move || {
            while !sp.load(Ordering::Relaxed) {
                match l.accept() {
                    Ok((s, _)) => {
                        let _ = s.set_nonblocking(false);
                        let st = st.clone();
                        std::thread::spawn(move || serve_tcp(st, s));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        (CmsSim { state, stop, port }, port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Deref for CmsSim {
    type Target = CmsState;

    fn deref(&self) -> &CmsState {
        &self.state
    }
}

impl CmsState {
    /// Konto mit Passwort anlegen (oder Passwort ändern).
    pub fn add_account(&self, call: &str, password: &str) {
        lock(self).passwords.insert(key(call), password.to_string());
    }

    /// Nachricht ins Postfach von `to` legen.
    pub fn deliver(&self, to: &str, m: WlMessage) {
        lock(self).pending.entry(key(to)).or_default().push(m);
    }

    /// Nachrichten, die das Konto `call` gesendet hat.
    pub fn received(&self, call: &str) -> Vec<WlMessage> {
        lock(self)
            .received
            .get(&key(call))
            .cloned()
            .unwrap_or_default()
    }

    /// Zahl noch nicht zugestellter Nachrichten für `call`.
    pub fn pending(&self, call: &str) -> usize {
        lock(self).pending.get(&key(call)).map_or(0, Vec::len)
    }

    /// Vorschläge mit dieser Mid ablehnen („R“).
    pub fn reject_mid(&self, mid: &str) {
        lock(self).reject.insert(mid.to_string());
    }

    /// Bei der nächsten Abholung die Verbindung mitten im zweiten Block
    /// (bei nur einer Nachricht: im ersten) trennen.
    pub fn drop_next_mid_block(&self) {
        lock(self).drop_mid_block = true;
    }

    /// Die nächsten vom Client gesendeten Nachrichten annehmen und ablegen,
    /// dann trennen, bevor der Client die Bestätigung (nächstes `F`) sieht.
    pub fn drop_after_next_receive(&self) {
        lock(self).drop_after_receive = true;
    }

    /// Längen aller vom Client empfangenen STX-Stücke (Blockgröße).
    pub fn block_sizes(&self) -> Vec<usize> {
        lock(self).block_sizes.clone()
    }

    /// Neues Packet-Gateway vor diesem CMS: schweigt nach dem Verbinden
    /// `silence` lang, sendet dann eine Leerzeile (wie am echten Gateway,
    /// Mitschnitt 13.12.2026) und spricht danach [`serve_cms`]. Die
    /// zurückgegebene Leitung ist die Seite des Clients (vom Test an die
    /// AX.25-Sitzung gehängt).
    pub fn gateway(&self, silence: Duration) -> GatewaySim {
        let (to_gw, gw_rx) = mpsc::channel();
        let (gw_tx, from_gw) = mpsc::channel();
        let log = Arc::new(Mutex::new(GatewayLog::default()));
        let mut server = PipeLink {
            tx: Some(gw_tx),
            rx: gw_rx,
            log: Some(log.clone()),
        };
        let state = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(silence);
            if server.send(b"\r\n").is_ok() {
                serve_cms(&mut server, &state);
            }
            server.close();
        });
        GatewaySim {
            link: PipeLink {
                tx: Some(to_gw),
                rx: from_gw,
                log: None,
            },
            log,
        }
    }
}

/// Mitschrift eines Gateway-Simulators.
#[derive(Default)]
struct GatewayLog {
    /// SID des Gateways ist gesendet.
    sid_sent: bool,
    /// Vom Client vor der SID empfangen.
    early: Vec<u8>,
    /// Alles vom Client Empfangene.
    received: Vec<u8>,
}

/// Leitung im Speicher; mit `log` die Seite des Gateways (merkt sich, wann
/// die SID hinausging).
struct PipeLink {
    tx: Option<Sender<Vec<u8>>>,
    rx: Receiver<Vec<u8>>,
    log: Option<Arc<Mutex<GatewayLog>>>,
}

impl ByteLink for PipeLink {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        if let Some(log) = &self.log {
            if data.starts_with(b"[") {
                log.lock().unwrap_or_else(|e| e.into_inner()).sid_sent = true;
            }
        }
        let tx = self.tx.as_ref().ok_or(LinkError::Closed)?;
        tx.send(data.to_vec()).map_err(|_| LinkError::Closed)
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        let r = if wait.is_zero() {
            self.rx.try_recv().map_err(|e| match e {
                TryRecvError::Empty => RecvTimeoutError::Timeout,
                TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
            })
        } else {
            self.rx.recv_timeout(wait)
        };
        match r {
            Ok(d) => Ok(Some(d)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(LinkError::Closed),
        }
    }

    fn close(&mut self) {
        self.tx = None;
    }
}

/// Packet-Gateway-Simulator, Seite des Clients ([`CmsState::gateway`]):
/// `send` = Daten von hamterm ans Gateway, `recv` = Daten des Gateways;
/// `Err(Closed)`, sobald das Gateway getrennt hat.
pub struct GatewaySim {
    link: PipeLink,
    log: Arc<Mutex<GatewayLog>>,
}

impl GatewaySim {
    fn log(&self) -> MutexGuard<'_, GatewayLog> {
        self.log.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Bytes von hamterm, die vor der SID des Gateways ankamen.
    pub fn early(&self) -> Vec<u8> {
        self.log().early.clone()
    }

    /// Alle Bytes von hamterm.
    pub fn received(&self) -> Vec<u8> {
        self.log().received.clone()
    }
}

impl ByteLink for GatewaySim {
    fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
        {
            let mut log = self.log();
            log.received.extend_from_slice(data);
            if !log.sid_sent {
                log.early.extend_from_slice(data);
            }
        }
        self.link.send(data)
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        self.link.recv(wait)
    }

    fn close(&mut self) {
        self.link.close();
    }
}

impl Drop for CmsSim {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Byte-Leser über die Leitung.
struct Conn<'a> {
    link: &'a mut dyn ByteLink,
    buf: VecDeque<u8>,
}

fn io_err(e: LinkError) -> std::io::Error {
    match e {
        LinkError::Closed => ErrorKind::UnexpectedEof.into(),
        LinkError::Io(s) => std::io::Error::other(s),
    }
}

impl Conn<'_> {
    fn fill(&mut self) -> std::io::Result<()> {
        match self.link.recv(READ_TIMEOUT).map_err(io_err)? {
            Some(d) => {
                self.buf.extend(d);
                Ok(())
            }
            None => Err(ErrorKind::TimedOut.into()),
        }
    }

    fn byte(&mut self) -> std::io::Result<u8> {
        loop {
            if let Some(b) = self.buf.pop_front() {
                return Ok(b);
            }
            self.fill()?;
        }
    }

    /// Nächste nicht leere Zeile (Ende CR oder LF).
    fn line(&mut self) -> std::io::Result<String> {
        let mut l = Vec::new();
        loop {
            let b = self.byte()?;
            if b == b'\r' || b == b'\n' {
                let s = String::from_utf8_lossy(&l).trim().to_string();
                if !s.is_empty() {
                    return Ok(s);
                }
                l.clear();
            } else {
                if l.len() > 4096 {
                    return Err(bad("Zeile zu lang"));
                }
                l.push(b);
            }
        }
    }

    fn until_nul(&mut self) -> std::io::Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            match self.byte()? {
                0 => return Ok(out),
                b if out.len() < 255 => out.push(b),
                _ => return Err(bad("Feld zu lang")),
            }
        }
    }

    fn send(&mut self, d: &[u8]) -> std::io::Result<()> {
        self.link.send(d).map_err(io_err)
    }
}

/// Serverseite einer TCP-Verbindung als [`ByteLink`].
struct TcpServerLink {
    s: TcpStream,
}

impl ByteLink for TcpServerLink {
    fn send(&mut self, d: &[u8]) -> Result<(), LinkError> {
        self.s
            .write_all(d)
            .and_then(|()| self.s.flush())
            .map_err(|e| LinkError::Io(e.to_string()))
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
        let _ = self
            .s
            .set_read_timeout(Some(wait.max(Duration::from_millis(1))));
        let mut b = [0u8; 4096];
        loop {
            match self.s.read(&mut b) {
                Ok(0) => return Err(LinkError::Closed),
                Ok(n) => return Ok(Some(b[..n].to_vec())),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None)
                }
                Err(e) => return Err(LinkError::Io(e.to_string())),
            }
        }
    }

    /// Sauber trennen: Schreibseite schließen und Rest lesen, damit kein
    /// RST gesendete Daten beim Client verwirft.
    fn close(&mut self) {
        let _ = self.s.flush();
        let _ = self.s.shutdown(Shutdown::Write);
        let _ = self.s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut b = [0u8; 1024];
        while matches!(self.s.read(&mut b), Ok(n) if n > 0) {}
    }
}

fn bad(s: &str) -> std::io::Error {
    std::io::Error::new(ErrorKind::InvalidData, s.to_string())
}

/// TCP-Zugang: Telnet-Anmeldung, dann die Serverrolle.
fn serve_tcp(state: CmsState, s: TcpStream) {
    let _ = s.set_nodelay(true);
    let mut link = TcpServerLink { s };
    {
        let mut c = Conn {
            link: &mut link,
            buf: VecDeque::new(),
        };
        let _ = telnet_session(&state, &mut c);
    }
    link.close();
}

/// Serverrolle des CMS über `link` ab dem B2F-Handshake (SID, `;PQ:`,
/// Eingabeaufforderung), bis eine Seite `FQ` sendet oder trennt; schließt
/// die Leitung. Das Konto nennt der Client mit `;FW:`.
pub fn serve_cms(link: &mut dyn ByteLink, state: &CmsState) {
    {
        let mut c = Conn {
            link: &mut *link,
            buf: VecDeque::new(),
        };
        let _ = session(state, &mut c, None);
    }
    link.close();
}

/// Ergebnis eines Zuges des Clients.
enum Turn {
    Quit,
    NoMsgs,
    Msgs,
}

fn challenge(n: u32) -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{:08}", (t ^ n.wrapping_mul(2_654_435_761)) % 100_000_000)
}

/// Telnet-Anmeldung (wl2k-go `listen.go`), dann B2F.
fn telnet_session(state: &CmsState, c: &mut Conn) -> std::io::Result<()> {
    c.send(b"Callsign :\r")?;
    let telnet_call = key(&c.line()?);
    c.send(b"Password :\r")?;
    if c.line()? != CMS_TELNET_PASSWORD {
        c.send(b"*** Telnet password wrong - Disconnecting\r")?;
        return Ok(());
    }
    session(state, c, Some(telnet_call))
}

/// B2F ab dem Handshake des Servers; `telnet_call` = Rufzeichen der
/// Telnet-Anmeldung (Rückfall ohne `;FW:`).
fn session(state: &CmsState, c: &mut Conn, telnet_call: Option<String>) -> std::io::Result<()> {
    let n = {
        let mut st = lock(state);
        st.sessions = st.sessions.wrapping_add(1);
        st.sessions
    };
    // B2F-Handshake des Servers.
    let ch = challenge(n);
    c.send(format!("[WL2K-5.0-B2FWIHJM$]\r;PQ: {ch}\rCMS via HAMTERMSIM >\r").as_bytes())?;
    let mut fw_call = None;
    let mut pr = None;
    let mut line = loop {
        let l = c.line()?;
        if let Some(x) = l.strip_prefix(";FW:") {
            fw_call = x.split_whitespace().next().map(key);
        } else if let Some(x) = l.strip_prefix(";PR:") {
            pr = Some(x.trim().to_string());
        } else if l.starts_with('[') || l.starts_with(';') {
            continue;
        } else {
            break l;
        }
    };
    let Some(call) = fw_call.or(telnet_call) else {
        c.send(b"*** Missing ;FW: - Disconnecting\r")?;
        return Ok(());
    };
    let ok = lock(state)
        .passwords
        .get(&call)
        .is_some_and(|pw| pr.as_deref() == Some(secure_login_response(&ch, pw).as_str()));
    if !ok {
        c.send(b"*** [1] Secure login failed - account password does not match. - Disconnecting (127.0.0.1)\r")?;
        return Ok(());
    }

    loop {
        let client_ff = match client_turn(state, c, &call, line)? {
            Turn::Quit => return Ok(()),
            Turn::NoMsgs => true,
            Turn::Msgs => {
                let mut st = lock(state);
                if st.drop_after_receive {
                    st.drop_after_receive = false;
                    return Ok(());
                }
                false
            }
        };
        // Zug des Servers.
        let offered: Vec<WlMessage> = lock(state)
            .pending
            .get(&call)
            .map(|v| v.iter().take(MAX_PROPOSALS).cloned().collect())
            .unwrap_or_default();
        let mut done: Vec<String> = Vec::new();
        if offered.is_empty() {
            if client_ff {
                c.send(b"FQ\r")?;
                return Ok(());
            }
            c.send(b"FF\r")?;
        } else {
            let data: Vec<(Vec<u8>, usize)> = offered
                .iter()
                .map(|m| {
                    let raw = m.encode();
                    (lzhuf::compress(&raw), raw.len())
                })
                .collect();
            let mut out = String::new();
            let mut sum: i64 = 0;
            for (m, (comp, size)) in offered.iter().zip(&data) {
                let l = format!("FC EM {} {} {} 0", m.mid, size, comp.len());
                sum += l.bytes().map(i64::from).sum::<i64>() + 13;
                out.push_str(&l);
                out.push('\r');
            }
            out.push_str(&format!("F> {:02X}\r", (-sum) & 0xff));
            c.send(out.as_bytes())?;
            let answers = loop {
                let l = c.line()?;
                if let Some(a) = l.strip_prefix("FS ") {
                    break a.trim().as_bytes().to_vec();
                }
                if !l.starts_with(';') {
                    return Err(bad("FS erwartet"));
                }
            };
            if answers.len() != offered.len() {
                return Err(bad("Zahl der Antworten falsch"));
            }
            let accepted: Vec<usize> = (0..offered.len())
                .filter(|&i| matches!(answers[i], b'+' | b'Y' | b'y'))
                .collect();
            let drop = {
                let mut st = lock(state);
                let d = st.drop_mid_block && !accepted.is_empty();
                if d {
                    st.drop_mid_block = false;
                }
                d
            };
            for (k, &i) in accepted.iter().enumerate() {
                let b = block(&offered[i].subject, &data[i].0);
                if drop && (k == 1 || accepted.len() == 1) {
                    // Abbruch mitten im Block.
                    c.send(&b[..b.len() / 2])?;
                    return Ok(());
                }
                c.send(&b)?;
            }
            for (i, m) in offered.iter().enumerate() {
                if matches!(answers[i], b'+' | b'Y' | b'y' | b'-' | b'N' | b'n') {
                    done.push(m.mid.clone());
                }
            }
        }
        // Nächster Zug des Client = Bestätigung der Zustellung.
        line = c.line()?;
        if line.starts_with('F') && !done.is_empty() {
            if let Some(v) = lock(state).pending.get_mut(&call) {
                v.retain(|m| !done.contains(&m.mid));
            }
        }
    }
}

/// Ein Block wie wl2k-go `writeCompressed`: SOH-Kopf, STX-Stücke bis
/// 250 Byte, EOT mit Prüfsumme.
fn block(title: &str, data: &[u8]) -> Vec<u8> {
    let title: String = title.chars().filter(char::is_ascii).take(80).collect();
    let title = if title.is_empty() {
        "No title".to_string()
    } else {
        title
    };
    let mut out = vec![SOH, (title.len() + 3) as u8];
    out.extend_from_slice(title.as_bytes());
    out.extend_from_slice(&[0, b'0', 0]);
    let mut sum: u8 = 0;
    for chunk in data.chunks(250) {
        out.push(STX);
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
        sum = chunk.iter().fold(sum, |s, &b| s.wrapping_add(b));
    }
    out.push(EOT);
    out.push(sum.wrapping_neg());
    out
}

/// Zug des Clients ab der Zeile `first`: Vorschläge lesen, beantworten,
/// Blöcke empfangen und ablegen.
fn client_turn(state: &CmsState, c: &mut Conn, call: &str, first: String) -> std::io::Result<Turn> {
    let mut line = first;
    let mut props: Vec<(String, usize)> = Vec::new();
    let mut sum: i64 = 0;
    loop {
        if !line.starts_with(';') {
            match line.get(..2).unwrap_or("") {
                "FQ" => return Ok(Turn::Quit),
                "FF" => return Ok(Turn::NoMsgs),
                "FC" => {
                    sum += line.bytes().map(i64::from).sum::<i64>() + 13;
                    let p: Vec<&str> = line.split(' ').collect();
                    if p.len() != 6 || p[1] != "EM" {
                        return Err(bad("Vorschlag unlesbar"));
                    }
                    let comp = p[4].parse().map_err(|_| bad("Größe unlesbar"))?;
                    props.push((p[2].to_string(), comp));
                }
                "F>" => {
                    let theirs = i64::from_str_radix(line[2..].trim(), 16)
                        .map_err(|_| bad("Prüfsumme unlesbar"))?;
                    if theirs != (-sum) & 0xff {
                        c.send(b"*** Proposal checksum error\r")?;
                        return Err(bad("Prüfsumme falsch"));
                    }
                    break;
                }
                _ => return Err(bad("unerwartete Zeile")),
            }
        }
        line = c.line()?;
    }
    if props.is_empty() {
        return Ok(Turn::NoMsgs);
    }
    let answers: Vec<u8> = {
        let st = lock(state);
        props
            .iter()
            .map(|(mid, _)| {
                if st.reject.contains(mid) {
                    b'R'
                } else if st
                    .received
                    .get(call)
                    .is_some_and(|v| v.iter().any(|m| &m.mid == mid))
                {
                    b'-'
                } else {
                    b'+'
                }
            })
            .collect()
    };
    let mut fs = b"FS ".to_vec();
    fs.extend_from_slice(&answers);
    fs.push(b'\r');
    c.send(&fs)?;

    let mut got = Vec::new();
    for ((mid, comp), a) in props.iter().zip(&answers) {
        if *a != b'+' {
            continue;
        }
        let data = read_block(state, c, *comp)?;
        let raw = lzhuf::decompress(&data).map_err(|e| bad(&e.to_string()))?;
        let m = WlMessage::parse(&raw).map_err(|e| bad(&e))?;
        if &m.mid != mid {
            return Err(bad("Mid weicht ab"));
        }
        got.push(m);
    }
    let mut st = lock(state);
    for m in got {
        for to in m.to.iter().chain(&m.cc) {
            let t = key(to);
            let t = t.strip_suffix("@WINLINK.ORG").unwrap_or(&t).to_string();
            if st.passwords.contains_key(&t) {
                st.pending.entry(t).or_default().push(m.clone());
            }
        }
        st.received.entry(call.to_string()).or_default().push(m);
    }
    Ok(Turn::Msgs)
}

fn read_block(state: &CmsState, c: &mut Conn, compressed: usize) -> std::io::Result<Vec<u8>> {
    if c.byte()? != SOH {
        return Err(bad("SOH erwartet"));
    }
    let hlen = usize::from(c.byte()?);
    let title = c.until_nul()?;
    let offset = c.until_nul()?;
    if hlen != title.len() + offset.len() + 2 || offset != b"0" {
        return Err(bad("Blockkopf falsch"));
    }
    let mut data = Vec::new();
    let mut sum: u8 = 0;
    loop {
        match c.byte()? {
            STX => {
                let n = match c.byte()? {
                    0 => 256,
                    n => usize::from(n),
                };
                lock(state).block_sizes.push(n);
                for _ in 0..n {
                    let b = c.byte()?;
                    sum = sum.wrapping_add(b);
                    data.push(b);
                }
            }
            EOT => {
                let cs = c.byte()?;
                if sum.wrapping_add(cs) != 0 || data.len() != compressed {
                    return Err(bad("Block fehlerhaft"));
                }
                return Ok(data);
            }
            _ => return Err(bad("Byte im Block unerwartet")),
        }
    }
}
