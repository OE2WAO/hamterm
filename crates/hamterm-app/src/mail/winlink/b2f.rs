//! B2F-Sitzung (Winlink) als Automat über eine [`ByteLink`], ohne eigenes I/O.
//!
//! Ablauf und Leitungsformat nach dem Paket `fbb` aus wl2k-go
//! (github.com/la5nta/wl2k-go, Copyright (c) 2014-2017 Martin Hebnes
//! Pedersen LA5NTA, MIT-Lizenz) – `handshake.go` (`readHandshake`,
//! `sendHandshake`, SID), `b2f.go` (`handleOutbound`, `sendOutbound`,
//! `handleInbound`, `writeProposalsAnswer`, `parseProposalAnswer`,
//! `writeCompressed`, `readCompressed`), `proposal.go` (`parseB2Proposal`),
//! `helpers.go` (`nextLine`, `errLine`), `secure.go` (`secureLoginResponse`),
//! `wl2k.go` (`Exchange`) – sowie dem Winlink-Dokument „B2F“
//! (winlink.org/B2F) für die Bedeutung der Antwortzeichen.
//!
//! Die Sitzung beginnt nach der Telnet-Anmeldung (Task 5):
//!
//! ```text
//! CMS:  [WL2K-5.0-B2FWIHJM$]  ;PQ: <Herausforderung>  … >
//! wir:  ;FW: <RUF>  <eigene SID>  ;PR: <Antwort>  ; WL2K DE <RUF>
//! wir:  FC EM <Mid> <Größe> <komprimiert> 0 … F> <Prüfsumme>   (oder FF/FQ)
//! CMS:  FS <je Vorschlag ein Zeichen>   danach senden wir die Blöcke
//! CMS:  FC … F> <Prüfsumme> | FF | FQ   wir: FS …, Blöcke empfangen
//! …     abwechselnd, bis eine Seite FQ sendet
//! ```
//!
//! Wir sind die anrufende Station (in wl2k-go nicht „master“) und beginnen
//! daher mit dem Senden.

use std::collections::{HashSet, VecDeque};
use std::fmt;
use std::time::Duration;

use md5::{Digest, Md5};
use zeroize::Zeroizing;

use super::link::{ByteLink, LinkError};
use super::lzhuf;
use super::message::{q_encode, WlMessage};

/// Höchstdauer je Warten auf die Gegenstelle.
pub const WAIT: Duration = Duration::from_secs(120);
/// Höchstdauer je Warten bei „Konto prüfen“ ([`login_check`]).
pub const CHECK_WAIT: Duration = Duration::from_secs(15);
/// Höchstzahl Vorschläge je Block (wl2k-go `MaxBlockSize`).
pub const MAX_PROPOSALS: usize = 5;
/// Höchstzahl Datenbytes je STX-Stück über Telnet. Protokollgrenze 255;
/// paclink-unix nimmt 250 (laut Kommentar in wl2k-go `b2f.go`).
pub const MAX_BLOCK_DATA: usize = 250;
/// Höchstzahl Datenbytes je STX-Stück über Packet (AX.25): wl2k-go nimmt
/// 125 für AX.25 mit PACLEN 128 (`b2f.go`).
pub const PACKET_BLOCK_DATA: usize = 125;
/// Höchster Versatz, den das Protokoll kennt (wl2k-go `ProtocolOffsetSizeLimit`).
const MAX_OFFSET: usize = 999_999;
/// Längste angenommene Textzeile der Gegenstelle.
const MAX_LINE: usize = 1024;
/// Höchstzahl Zeilen vor der Eingabeaufforderung im Handshake.
const MAX_HANDSHAKE_LINES: usize = 200;
/// Höchste Länge des Titels im SOH-Kopf (wl2k-go `writeCompressed`: „Max 80 bytes“).
const MAX_TITLE: usize = 80;
/// Größte angenommene Nachricht (entpackt wie komprimiert), 8 MiB. Schützt
/// vor Speicherreservierung nach Größenangaben der Gegenstelle; größere
/// Vorschläge werden mit „-“ abgelehnt, die Sitzung läuft weiter.
pub const MAX_MESSAGE: usize = 8 * 1024 * 1024;
/// Höchstzahl Vorschläge des Servers je Block (vor `F>`); mehr ist ein
/// Protokollfehler. Großzügig über [`MAX_PROPOSALS`], begrenzt aber den
/// Speicher für Vorschläge.
pub const MAX_INBOUND_PROPOSALS: usize = 50;
/// Höchstmenge empfangener (komprimierter) Daten je Sitzung, 4 ×
/// [`MAX_MESSAGE`]. Darüber werden weitere Vorschläge mit „=“
/// zurückgestellt (beim nächsten Abgleich erneut angeboten), kein Fehler.
pub const MAX_SESSION_BYTES: usize = 4 * MAX_MESSAGE;

const SOH: u8 = 1;
const STX: u8 = 2;
const EOT: u8 = 4;

/// Einstellungen der Sitzung je Transportweg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionParams {
    /// Datenbytes je STX-Stück ([`MAX_BLOCK_DATA`] bzw. [`PACKET_BLOCK_DATA`]).
    pub block_size: usize,
    /// Höchstdauer je Warten auf die Gegenstelle.
    pub wait: Duration,
}

impl SessionParams {
    /// Telnet zum CMS (W1): 250 Byte je Stück, [`WAIT`].
    pub fn telnet() -> Self {
        SessionParams {
            block_size: MAX_BLOCK_DATA,
            wait: WAIT,
        }
    }

    /// Externes Modem (ARDOP/VARA): Stückgröße wie Telnet, Wartezeit nach
    /// Modem (`packet::modem_wait`); wie bei Packet zählt sie ab der
    /// Bestätigung des Gesendeten.
    pub fn modem(wait: Duration) -> Self {
        SessionParams {
            block_size: MAX_BLOCK_DATA,
            wait,
        }
    }

    /// Packet-Gateway: 125 Byte je Stück, Wartezeit nach Funkstrecke
    /// (`packet::gateway_wait`).
    pub fn packet(wait: Duration) -> Self {
        SessionParams {
            block_size: PACKET_BLOCK_DATA,
            wait,
        }
    }
}

/// Zugangsdaten des Winlink-Kontos. Das Passwort verlässt die Sitzung nie,
/// nur die daraus berechnete `;PR:`-Antwort.
pub struct Credentials {
    pub call: String,
    pub password: Zeroizing<String>,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("call", &self.call)
            .field("password", &"***")
            .finish()
    }
}

/// Zu sendende Nachrichten: (Kennung im lokalen Speicher, Nachricht).
#[derive(Clone, Debug, Default)]
pub struct Exchange {
    pub outgoing: Vec<(i64, WlMessage)>,
}

/// Ergebnis eines Austauschs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExchangeResult {
    /// Übertragen und vom Server bestätigt (→ Gesendet).
    pub sent: Vec<i64>,
    /// Server hat die Nachricht schon (`-`/`N`; → ebenfalls Gesendet).
    pub already: Vec<i64>,
    /// Nicht übertragen, mit Grund (abgelehnt `R`/`E` oder zurückgestellt
    /// `=`/`L`/`H`; bleibt im Postausgang).
    pub rejected: Vec<(i64, String)>,
    /// Vollständig empfangene, entpackte und gelesene Nachrichten.
    pub received: Vec<WlMessage>,
    /// Mids eingehender Vorschläge über [`MAX_MESSAGE`], mit „-“ abgelehnt.
    pub refused_oversize: Vec<String>,
}

/// Fehler der Sitzung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum B2fError {
    /// Server meldet „Secure login failed“ (falsches Konto-Passwort).
    LoginRejected,
    /// Gegenstelle hält sich nicht an das Protokoll oder meldet einen Fehler.
    Protocol(String),
    /// Leitung getrennt oder gestört.
    Link(LinkError),
    /// Keine Antwort innerhalb von [`WAIT`].
    Timeout,
}

impl fmt::Display for B2fError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            B2fError::LoginRejected => f.write_str("Winlink-Anmeldung abgelehnt"),
            B2fError::Protocol(s) => write!(f, "Winlink-Protokollfehler: {s}"),
            B2fError::Link(e) => write!(f, "{e}"),
            B2fError::Timeout => f.write_str("Winlink-Server antwortet nicht"),
        }
    }
}

impl std::error::Error for B2fError {}

impl From<LinkError> for B2fError {
    fn from(e: LinkError) -> Self {
        B2fError::Link(e)
    }
}

/// Salz der sicheren Anmeldung. Aus wl2k-go `fbb/secure.go`
/// (`winlinkSecureSalt`, MIT-Lizenz, s. o.); dort laut Kommentar aus dem
/// Quelltext von paclink-unix übernommen.
const SECURE_SALT: [u8; 64] = [
    77, 197, 101, 206, 190, 249, 93, 200, 51, 243, 93, 237, 71, 94, 239, 138, 68, 108, 70, 185,
    225, 137, 217, 16, 51, 122, 193, 48, 194, 195, 198, 175, 172, 169, 70, 84, 61, 62, 104, 186,
    114, 52, 61, 168, 66, 129, 192, 208, 187, 249, 232, 193, 41, 113, 41, 45, 240, 16, 29, 228,
    208, 228, 61, 20,
];

/// Antwort auf die Herausforderung `;PQ:` (sichere Anmeldung), Verfahren
/// wie `secureLoginResponse` in wl2k-go `fbb/secure.go` (dort aus
/// paclink-unix portiert): MD5 über Herausforderung + Passwort + Salz; aus
/// den Bytes 0–3 (Byte 3 nur die unteren 6 Bit) eine Zahl (Byte 3 oben),
/// dezimal mit mindestens 8 Stellen, davon die letzten 8.
pub fn secure_login_response(challenge: &str, password: &str) -> String {
    let mut payload = Zeroizing::new(Vec::with_capacity(
        challenge.len() + password.len() + SECURE_SALT.len(),
    ));
    payload.extend_from_slice(challenge.as_bytes());
    payload.extend_from_slice(password.as_bytes());
    payload.extend_from_slice(&SECURE_SALT);
    let sum = Md5::digest(&payload[..]);
    let mut pr = u32::from(sum[3] & 0x3f);
    for i in (0..3).rev() {
        pr = (pr << 8) | u32::from(sum[i]);
    }
    let s = format!("{pr:08}");
    s[s.len() - 8..].to_string()
}

/// Führt eine vollständige B2F-Sitzung aus (Handshake bis `FQ`) und
/// schließt die Leitung. Bei einem Fehler geht das Teilergebnis verloren –
/// wer bestätigte/empfangene Nachrichten trotzdem sichern will, nimmt
/// [`run_session_partial`].
pub fn run_session(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    ex: Exchange,
    known: &HashSet<String>,
    sid: &str,
) -> Result<ExchangeResult, B2fError> {
    let (res, err) = run_session_partial(link, creds, ex, known, sid);
    match err {
        Some(e) => Err(e),
        None => Ok(res),
    }
}

/// Wie [`run_session`], liefert aber auch nach einem Fehler alles, was bis
/// dahin sicher erledigt war: bestätigt gesendete und vollständig
/// empfangene Nachrichten (der CMS kann diese bereits als zugestellt
/// verbucht haben). Halbe Nachrichten sind nie enthalten.
pub fn run_session_partial(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    ex: Exchange,
    known: &HashSet<String>,
    sid: &str,
) -> (ExchangeResult, Option<B2fError>) {
    run_session_partial_with(link, creds, ex, known, sid, &SessionParams::telnet())
}

/// Wie [`run_session_partial`] mit Blockgröße und Wartezeit des
/// Transportwegs (Packet: [`SessionParams::packet`]).
pub fn run_session_partial_with(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    ex: Exchange,
    known: &HashSet<String>,
    sid: &str,
    params: &SessionParams,
) -> (ExchangeResult, Option<B2fError>) {
    run_session_inner(link, creds, ex, known, sid, params, MAX_SESSION_BYTES)
}

/// [`run_session_partial`] mit wählbarer Datenmenge je Sitzung (Tests).
#[cfg(test)]
fn run_session_limited(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    ex: Exchange,
    known: &HashSet<String>,
    sid: &str,
    max_session_bytes: usize,
) -> (ExchangeResult, Option<B2fError>) {
    let params = SessionParams::telnet();
    run_session_inner(link, creds, ex, known, sid, &params, max_session_bytes)
}

fn run_session_inner(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    ex: Exchange,
    known: &HashSet<String>,
    sid: &str,
    params: &SessionParams,
    max_session_bytes: usize,
) -> (ExchangeResult, Option<B2fError>) {
    let mut res = ExchangeResult::default();
    let mut s = Session {
        link,
        buf: VecDeque::new(),
        wait: params.wait,
        block_size: params.block_size.clamp(1, 255),
        remote_no_msgs: false,
        received_bytes: 0,
        max_session_bytes,
    };
    let r = s.run(creds, ex, known, sid, &mut res);
    if let Err(B2fError::Protocol(_)) = &r {
        // Wie wl2k-go `Exchange`: Protokollfehler der Gegenstelle melden.
        let _ = s.link.send(b"*** hamterm: protocol error\r");
    }
    s.link.close();
    (res, r.err())
}

/// Nur anmelden („Konto prüfen“): Handshake samt `;PR:`, dann `FF` (wir
/// haben nichts). Die Antwort des Servers entscheidet: eine „***“-Zeile ist
/// ein Fehler („Secure login failed“ → [`B2fError::LoginRejected`]), `FQ`,
/// `FF` oder Vorschläge (`FA`–`FD`, `F>`) heißen „angenommen“ – dann senden
/// wir `FQ` (nichts annehmen) und trennen selbst, ohne auf den Server zu
/// warten. Jedes Warten ist auf [`CHECK_WAIT`] begrenzt. Schließt die
/// Leitung.
pub fn login_check(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    sid: &str,
) -> Result<(), B2fError> {
    login_check_with(link, creds, sid, CHECK_WAIT)
}

/// Wie [`login_check`] mit eigener Höchstdauer je Warten (Packet: länger
/// als [`CHECK_WAIT`], siehe `packet::gateway_wait`).
pub fn login_check_with(
    link: &mut dyn ByteLink,
    creds: &Credentials,
    sid: &str,
    wait: Duration,
) -> Result<(), B2fError> {
    let mut s = Session {
        link,
        buf: VecDeque::new(),
        wait,
        block_size: MAX_BLOCK_DATA,
        remote_no_msgs: false,
        received_bytes: 0,
        max_session_bytes: MAX_SESSION_BYTES,
    };
    let r = s.login_only(creds, sid);
    s.link.close();
    r
}

/// Ein eigener Vorschlag.
struct Outgoing {
    id: i64,
    mid: String,
    title: String,
    size: usize,
    data: Vec<u8>,
}

/// Ein Vorschlag des Servers.
struct Proposal {
    code: u8,
    mid: String,
    compressed: usize,
    /// Angekündigte Größe (entpackt oder komprimiert) über [`MAX_MESSAGE`].
    oversized: bool,
}

/// Antwort des Servers auf einen eigenen Vorschlag.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Accept(usize),
    Already,
    Rejected(String),
}

struct Session<'a> {
    link: &'a mut dyn ByteLink,
    buf: VecDeque<u8>,
    wait: Duration,
    /// Datenbytes je STX-Stück beim Senden.
    block_size: usize,
    /// Gegenstelle hat zuletzt nichts mehr angeboten (`FF` oder leerer Block).
    remote_no_msgs: bool,
    /// In dieser Sitzung empfangene bzw. angenommene komprimierte Bytes.
    received_bytes: usize,
    /// Grenze für `received_bytes` ([`MAX_SESSION_BYTES`]).
    max_session_bytes: usize,
}

impl Session<'_> {
    fn run(
        &mut self,
        creds: &Credentials,
        ex: Exchange,
        known: &HashSet<String>,
        sid: &str,
        res: &mut ExchangeResult,
    ) -> Result<(), B2fError> {
        let challenge = self.read_handshake()?;
        self.send_handshake(creds, sid, challenge.as_deref())?;
        let mut queue: VecDeque<(i64, WlMessage)> = ex.outgoing.into();
        // Wir rufen an und beginnen (wl2k-go `Exchange`: myTurn = !master).
        let mut my_turn = true;
        loop {
            let quit = if my_turn {
                self.handle_outbound(&mut queue, res)?
            } else {
                self.handle_inbound(known, res)?
            };
            if quit {
                return Ok(());
            }
            my_turn = !my_turn;
        }
    }

    fn login_only(&mut self, creds: &Credentials, sid: &str) -> Result<(), B2fError> {
        let challenge = self.read_handshake()?;
        self.send_handshake(creds, sid, challenge.as_deref())?;
        self.link.send(b"FF\r")?;
        loop {
            let line = self.read_line()?;
            if line.starts_with('*') {
                // Jede Fehlerzeile zählt (auch „Unknown callsign“), nicht
                // nur die Anmeldeablehnung.
                check_error_line(&line)?;
                continue;
            }
            if line.starts_with(';') {
                continue;
            }
            match line.get(..2).unwrap_or("") {
                // Server beendet selbst: nichts mehr zu senden.
                "FQ" => return Ok(()),
                // Angenommen; nichts tauschen, sofort beenden.
                "FF" | "FA" | "FB" | "FC" | "FD" | "F>" => {
                    self.link.send(b"FQ\r")?;
                    return Ok(());
                }
                _ => return Err(B2fError::Protocol(format!("Unerwartete Antwort: {line}"))),
            }
        }
    }

    // ---- Lesen -------------------------------------------------------------

    fn fill(&mut self) -> Result<(), B2fError> {
        match self.link.recv(self.wait)? {
            Some(d) if !d.is_empty() => {
                self.buf.extend(d);
                Ok(())
            }
            _ => Err(B2fError::Timeout),
        }
    }

    fn read_byte(&mut self) -> Result<u8, B2fError> {
        loop {
            if let Some(b) = self.buf.pop_front() {
                return Ok(b);
            }
            self.fill()?;
        }
    }

    /// Nächstes Byte, das kein Zeilenende ist, ohne es zu verbrauchen.
    fn peek_byte(&mut self) -> Result<u8, B2fError> {
        loop {
            match self.buf.front() {
                Some(b'\r' | b'\n') => {
                    self.buf.pop_front();
                }
                Some(&b) => return Ok(b),
                None => self.fill()?,
            }
        }
    }

    /// Nächste nicht leere Textzeile (Ende CR oder LF), getrimmt wie wl2k-go
    /// `cleanString`.
    fn read_line(&mut self) -> Result<String, B2fError> {
        let mut line = Vec::new();
        loop {
            let b = self.read_byte()?;
            if b == b'\r' || b == b'\n' {
                let s = String::from_utf8_lossy(&line);
                let s = s.trim().trim_matches('\0').trim();
                if !s.is_empty() {
                    return Ok(s.to_string());
                }
                line.clear();
                continue;
            }
            if line.len() >= MAX_LINE {
                return Err(B2fError::Protocol("Zeile der Gegenstelle zu lang".into()));
            }
            line.push(b);
        }
    }

    /// Bis zum NUL lesen (Felder im SOH-Kopf), höchstens `max` Bytes.
    fn read_until_nul(&mut self, max: usize) -> Result<Vec<u8>, B2fError> {
        let mut out = Vec::new();
        loop {
            let b = self.read_byte()?;
            if b == 0 {
                return Ok(out);
            }
            if out.len() >= max {
                return Err(B2fError::Protocol("Blockkopf zu lang".into()));
            }
            out.push(b);
        }
    }

    // ---- Handshake ---------------------------------------------------------

    /// Liest SID, `;PQ:` und die Eingabeaufforderung (`…>`) des Servers
    /// (wl2k-go `readHandshake`). Liefert die Herausforderung, falls eine kam.
    fn read_handshake(&mut self) -> Result<Option<String>, B2fError> {
        let mut sid: Option<String> = None;
        let mut challenge = None;
        for _ in 0..MAX_HANDSHAKE_LINES {
            let line = self.read_line()?;
            if line.starts_with('*') {
                // Zeilen wie „*** MTD Stats …“ sind keine Fehler (wl2k-go
                // ignoriert sie hier); eine Anmeldeablehnung schon.
                if let Err(e @ B2fError::LoginRejected) = check_error_line(&line) {
                    return Err(e);
                }
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                // wl2k-go `parseSID`: Fähigkeiten = Teil nach dem letzten '-'.
                let inner = &line[1..line.len() - 1];
                let caps = inner.rsplit('-').next().unwrap_or("").to_uppercase();
                if !inner.contains('-') {
                    return Err(B2fError::Protocol(format!("SID unlesbar: {line}")));
                }
                sid = Some(caps);
            } else if let Some(c) = line.strip_prefix(";PQ:") {
                let c = c.trim();
                if !c.is_empty() {
                    challenge = Some(c.to_string());
                }
            } else if line.ends_with('>') {
                let caps =
                    sid.ok_or_else(|| B2fError::Protocol("Server hat keine SID gesendet".into()))?;
                // wl2k-go verlangt „B2“ (komprimiertes FBB-Protokoll v2).
                if !caps.contains("B2") {
                    return Err(B2fError::Protocol("Gegenstelle beherrscht kein B2F".into()));
                }
                return Ok(challenge);
            }
        }
        Err(B2fError::Protocol(
            "Keine Eingabeaufforderung im Handshake".into(),
        ))
    }

    /// Eigener Handshake (wl2k-go `sendHandshake`, nicht „master“, daher
    /// ohne `>` am Ende).
    fn send_handshake(
        &mut self,
        creds: &Credentials,
        sid: &str,
        challenge: Option<&str>,
    ) -> Result<(), B2fError> {
        let call = creds.call.trim().to_uppercase();
        let mut out = format!(";FW: {call}\r{sid}\r");
        if let Some(c) = challenge {
            let resp = secure_login_response(c, &creds.password);
            out.push_str(&format!(";PR: {resp}\r"));
        }
        // wl2k-go: „; <Ziel> DE <Rufzeichen> (<Locator>)“; Ziel bei Telnet
        // „wl2k“. Reiner Kommentar; ohne Locator.
        out.push_str(&format!("; WL2K DE {call}\r"));
        self.link.send(out.as_bytes())?;
        Ok(())
    }

    // ---- Senden ------------------------------------------------------------

    /// Unser Zug (wl2k-go `handleOutbound`/`sendOutbound`). Liefert `true`,
    /// wenn wir `FQ` gesendet haben.
    fn handle_outbound(
        &mut self,
        queue: &mut VecDeque<(i64, WlMessage)>,
        res: &mut ExchangeResult,
    ) -> Result<bool, B2fError> {
        if queue.is_empty() {
            let quit = self.remote_no_msgs;
            self.link.send(if quit { b"FQ\r" } else { b"FF\r" })?;
            return Ok(quit);
        }
        let n = queue.len().min(MAX_PROPOSALS);
        let batch: Vec<Outgoing> = queue
            .drain(..n)
            .map(|(id, m)| {
                debug_assert!(
                    (1..=12).contains(&m.mid.len()) && !m.mid.chars().any(char::is_whitespace),
                    "Mid muss 1–12 Zeichen ohne Leerraum haben"
                );
                let raw = m.encode();
                Outgoing {
                    id,
                    title: proposal_title(&m.subject),
                    size: raw.len(),
                    data: lzhuf::compress(&raw),
                    mid: m.mid,
                }
            })
            .collect();

        // Vorschläge „FC EM <Mid> <Größe> <komprimiert> 0“ und Prüfsumme:
        // Summe aller Zeichen samt CR, negiert, unteres Byte, zweistellig hex.
        let mut out = String::new();
        let mut sum: i64 = 0;
        for o in &batch {
            let line = format!("FC EM {} {} {} 0", o.mid, o.size, o.data.len());
            sum += line.bytes().map(i64::from).sum::<i64>() + i64::from(b'\r');
            out.push_str(&line);
            out.push('\r');
        }
        out.push_str(&format!("F> {:02X}\r", (-sum) & 0xff));
        self.link.send(out.as_bytes())?;

        // Antwort „FS …“; Kommentarzeilen (auch „;PM:“) überspringen.
        let reply = loop {
            let line = self.read_line()?;
            check_error_line(&line)?;
            if let Some(a) = line.strip_prefix("FS ") {
                break a.trim().to_string();
            }
            if line.starts_with(';') {
                continue;
            }
            return Err(B2fError::Protocol(format!(
                "Antwort auf Vorschläge erwartet, erhalten: {line}"
            )));
        };
        let answers = parse_answers(&reply, &batch)?;

        let mut accepted = Vec::new();
        for (o, a) in batch.iter().zip(answers) {
            match a {
                Answer::Accept(offset) => {
                    self.send_block(o, offset)?;
                    accepted.push(o.id);
                }
                Answer::Already => res.already.push(o.id),
                Answer::Rejected(why) => res.rejected.push((o.id, why)),
            }
        }

        // Erfolg erkennt man erst am nächsten Zeichen des Servers: nach dem
        // Wechsel sind nur 'F' oder ';' gültig, Fehler beginnen mit „***“
        // (wl2k-go `handleOutbound`).
        let b = self.peek_byte()?;
        if b != b'F' && b != b';' {
            let line = self.read_line()?;
            check_error_line(&line)?;
            return Err(B2fError::Protocol(format!("Unerwartete Antwort: {line}")));
        }
        res.sent.extend(accepted);
        Ok(false)
    }

    /// Eine Nachricht als Block senden (wl2k-go `writeCompressed`):
    /// SOH, Länge, Titel, NUL, Versatz, NUL; Daten in STX-Stücken; EOT mit
    /// Prüfsumme (Summe der Datenbytes negiert, unteres Byte).
    fn send_block(&mut self, o: &Outgoing, offset: usize) -> Result<(), B2fError> {
        if o.data.len() < 6 {
            // Kleinste gültige LZHUF-Länge (wl2k-go: „Invalid compressed data“).
            return Err(B2fError::Protocol("Komprimierte Daten ungültig".into()));
        }
        let offset_s = offset.to_string();
        let mut out = Vec::with_capacity(o.data.len() + o.data.len() / self.block_size * 2 + 100);
        out.push(SOH);
        out.push((o.title.len() + offset_s.len() + 2) as u8);
        out.extend_from_slice(o.title.as_bytes());
        out.push(0);
        out.extend_from_slice(offset_s.as_bytes());
        out.push(0);
        let mut sum: u8 = 0;
        for chunk in o.data[offset..].chunks(self.block_size) {
            out.push(STX);
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
            sum = chunk.iter().fold(sum, |s, &b| s.wrapping_add(b));
        }
        out.push(EOT);
        out.push(sum.wrapping_neg());
        self.link.send(&out)?;
        Ok(())
    }

    // ---- Empfangen ---------------------------------------------------------

    /// Zug des Servers (wl2k-go `handleInbound`). Liefert `true` bei `FQ`.
    fn handle_inbound(
        &mut self,
        known: &HashSet<String>,
        res: &mut ExchangeResult,
    ) -> Result<bool, B2fError> {
        let mut props: Vec<Proposal> = Vec::new();
        let mut sum: i64 = 0;
        loop {
            let line = self.read_line()?;
            check_error_line(&line)?;
            if line.starts_with(';') {
                continue;
            }
            let cmd = line.get(..2).unwrap_or("");
            match cmd {
                "FA" | "FB" | "FC" | "FD" => {
                    if props.len() >= MAX_INBOUND_PROPOSALS {
                        return Err(B2fError::Protocol(format!(
                            "Mehr als {MAX_INBOUND_PROPOSALS} Vorschläge in einem Block"
                        )));
                    }
                    sum += line.bytes().map(i64::from).sum::<i64>() + i64::from(b'\r');
                    props.push(parse_proposal(&line)?);
                }
                "FF" => {
                    self.remote_no_msgs = true;
                    return Ok(false);
                }
                "FQ" => return Ok(true),
                "F>" => {
                    let cs = line[2..].trim();
                    if cs.is_empty() && props.is_empty() {
                        // Nachsichtig: nacktes `F>` ohne Vorschläge wie `FF`
                        // (manche Server senden es statt `FF`). Hinter
                        // Vorschlägen bleibt die fehlende Prüfsumme ein Fehler.
                        self.remote_no_msgs = true;
                        return Ok(false);
                    }
                    let theirs = i64::from_str_radix(cs, 16)
                        .map_err(|_| B2fError::Protocol(format!("Prüfsumme unlesbar: {line}")))?;
                    if theirs != (-sum) & 0xff {
                        return Err(B2fError::Protocol("Prüfsumme der Vorschläge falsch".into()));
                    }
                    if props.is_empty() {
                        self.remote_no_msgs = true;
                        return Ok(false);
                    }
                    self.remote_no_msgs = false;
                    break;
                }
                _ => return Err(B2fError::Protocol(format!("Unerwartete Zeile: {line}"))),
            }
        }

        // Antworten (wl2k-go `writeProposalsAnswer`): doppelte Mid im Block
        // und fremde Formate „=“ (später); bekannte Mid „-“ (schon
        // vorhanden, wie `DirHandler.GetInboundAnswer`); sonst „+“ –
        // außer die Datenmenge der Sitzung wäre überschritten: dann „=“.
        let mut seen = HashSet::new();
        let mut planned = self.received_bytes;
        let mut answers = String::with_capacity(props.len());
        let mut accept = Vec::with_capacity(props.len());
        for p in &props {
            let a = if p.code != b'C' || !seen.insert(p.mid.clone()) {
                '='
            } else if p.oversized
                || known.contains(&p.mid)
                || res.received.iter().any(|m| m.mid == p.mid)
            {
                // Schon vorhanden oder zu groß: „-“ (nicht annehmen, auch
                // nicht später erneut anbieten lassen).
                if p.oversized {
                    res.refused_oversize.push(p.mid.clone());
                }
                '-'
            } else if planned.saturating_add(p.compressed) > self.max_session_bytes {
                '='
            } else {
                planned += p.compressed;
                '+'
            };
            answers.push(a);
            accept.push(a == '+');
        }
        self.link.send(format!("FS {answers}\r").as_bytes())?;

        for (p, ok) in props.iter().zip(accept) {
            if !ok {
                continue;
            }
            let data = self.receive_block(p)?;
            self.received_bytes += data.len();
            // Entpackte Länge steht in Byte 2–5 des B2-Kopfs (nach CRC16).
            if let Some(h) = data.get(2..6) {
                let size = u32::from_le_bytes([h[0], h[1], h[2], h[3]]) as usize;
                if size > MAX_MESSAGE {
                    return Err(B2fError::Protocol(format!("{}: Nachricht zu groß", p.mid)));
                }
            }
            let raw = lzhuf::decompress(&data)
                .map_err(|e| B2fError::Protocol(format!("{}: {e}", p.mid)))?;
            if raw.len() > MAX_MESSAGE {
                return Err(B2fError::Protocol(format!("{}: Nachricht zu groß", p.mid)));
            }
            let mut m = WlMessage::parse(&raw)
                .map_err(|e| B2fError::Protocol(format!("{}: {e}", p.mid)))?;
            if m.mid != p.mid {
                // Maßgeblich ist die Mid des Vorschlags: nach ihr hat der
                // Abgleich mit `known` entschieden.
                tracing::warn!(
                    "Winlink: Mid im Kopf ({}) weicht vom Vorschlag ({}) ab",
                    m.mid,
                    p.mid
                );
                m.mid = p.mid.clone();
            }
            res.received.push(m);
        }
        Ok(false)
    }

    /// Einen Block empfangen (wl2k-go `readCompressed`), Versatz immer 0.
    fn receive_block(&mut self, p: &Proposal) -> Result<Vec<u8>, B2fError> {
        match self.read_byte()? {
            SOH => {}
            b'*' => {
                let line = format!("*{}", self.read_line()?);
                check_error_line(&line)?;
                return Err(B2fError::Protocol(line));
            }
            b => {
                return Err(B2fError::Protocol(format!(
                    "Blockanfang erwartet, erhalten Byte {b}"
                )))
            }
        }
        let hlen = usize::from(self.read_byte()?);
        let title = self.read_until_nul(255)?;
        let offset = self.read_until_nul(7)?;
        if hlen != title.len() + offset.len() + 2 {
            return Err(B2fError::Protocol("Länge des Blockkopfs falsch".into()));
        }
        if std::str::from_utf8(&offset)
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            != Some(0)
        {
            return Err(B2fError::Protocol(
                "Unerwarteter Versatz im Blockkopf".into(),
            ));
        }
        let mut data = Vec::with_capacity(p.compressed.min(64 * 1024));
        let mut sum: u8 = 0;
        loop {
            match self.read_byte()? {
                STX => {
                    let n = match self.read_byte()? {
                        0 => 256,
                        n => usize::from(n),
                    };
                    for _ in 0..n {
                        let b = self.read_byte()?;
                        sum = sum.wrapping_add(b);
                        data.push(b);
                    }
                    if data.len() > p.compressed {
                        return Err(B2fError::Protocol(format!(
                            "{}: mehr Daten als angekündigt",
                            p.mid
                        )));
                    }
                }
                EOT => {
                    let cs = self.read_byte()?;
                    if sum.wrapping_add(cs) != 0 {
                        return Err(B2fError::Protocol(format!(
                            "{}: Prüfsumme des Blocks falsch",
                            p.mid
                        )));
                    }
                    if data.len() != p.compressed {
                        return Err(B2fError::Protocol(format!(
                            "{}: Länge nach EOT falsch",
                            p.mid
                        )));
                    }
                    return Ok(data);
                }
                b => {
                    return Err(B2fError::Protocol(format!(
                        "{}: unerwartetes Byte {b} im Block",
                        p.mid
                    )))
                }
            }
        }
    }
}

/// Fehlerzeile der Gegenstelle („*** …“, wl2k-go `errLine`): Text nach dem
/// letzten '*'. „Secure login failed“ ist die Ablehnung der Anmeldung
/// (wl2k-go `IsLoginFailure`).
fn check_error_line(line: &str) -> Result<(), B2fError> {
    if !line.starts_with('*') {
        return Ok(());
    }
    let text = line.rsplit('*').next().unwrap_or("").trim();
    if text.is_empty() {
        return Ok(());
    }
    if text.to_lowercase().contains("secure login failed") {
        return Err(B2fError::LoginRejected);
    }
    Err(B2fError::Protocol(format!("Server meldet: {text}")))
}

/// Titel für den SOH-Kopf: Betreff, nur ASCII (Q-Wort wie wl2k-go
/// `mime.QEncoding.Encode`), höchstens 80 Byte, leer → „No title“
/// (wl2k-go `NewProposal`).
fn proposal_title(subject: &str) -> String {
    let subject = subject.trim();
    if subject.is_empty() {
        return "No title".into();
    }
    let mut chars: Vec<char> = subject.chars().collect();
    loop {
        let s: String = chars.iter().collect();
        let t = q_encode(&s);
        if t.len() <= MAX_TITLE && t.is_ascii() {
            return t;
        }
        chars.pop();
        if chars.is_empty() {
            return "No title".into();
        }
    }
}

/// Vorschlag des Servers lesen (wl2k-go `parseProposal`/`parseB2Proposal`):
/// „FC EM <Mid> <Größe> <komprimiert> <…>“. Andere Formate (FA/FB/FD) werden
/// später mit „=“ beantwortet.
fn parse_proposal(line: &str) -> Result<Proposal, B2fError> {
    let code = line.as_bytes()[1];
    if code != b'C' {
        return Ok(Proposal {
            code,
            mid: String::new(),
            compressed: 0,
            oversized: false,
        });
    }
    let bad = || B2fError::Protocol(format!("Vorschlag unlesbar: {line}"));
    let parts: Vec<&str> = line.get(3..).ok_or_else(bad)?.split(' ').collect();
    if parts.len() != 5 {
        return Err(bad());
    }
    if parts[0] != "EM" && parts[0] != "CM" {
        return Err(B2fError::Protocol(format!(
            "Nachrichtenart {} nicht unterstützt",
            parts[0]
        )));
    }
    let mid = parts[1];
    if mid.is_empty() || mid.len() > 12 || !mid.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(bad());
    }
    // Größen: nur Ziffern; zu große Zahlen gelten als „zu groß“, nicht als
    // unlesbar.
    let size = |s: &str| -> Result<usize, B2fError> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        Ok(s.parse::<usize>().unwrap_or(usize::MAX))
    };
    let usize_ = size(parts[2])?;
    let compressed = size(parts[3])?;
    Ok(Proposal {
        code,
        mid: mid.to_string(),
        compressed,
        oversized: usize_ > MAX_MESSAGE || compressed > MAX_MESSAGE,
    })
}

/// Antwort „FS …“ auswerten (wl2k-go `parseProposalAnswer`, Bedeutung nach
/// dem Winlink-Dokument B2F): `+`/`Y` annehmen, `!`/`A` mit Versatz
/// annehmen, `-`/`N` schon vorhanden, `=`/`L`/`H` später, `R`/`E` abgelehnt.
fn parse_answers(reply: &str, batch: &[Outgoing]) -> Result<Vec<Answer>, B2fError> {
    let bytes = reply.as_bytes();
    let mut out = Vec::with_capacity(batch.len());
    let mut i = 0;
    while i < bytes.len() {
        let o = batch
            .get(out.len())
            .ok_or_else(|| B2fError::Protocol("Mehr Antworten als Vorschläge".into()))?;
        let c = bytes[i];
        i += 1;
        let a = match c.to_ascii_uppercase() {
            b'+' | b'Y' => Answer::Accept(0),
            b'-' | b'N' => Answer::Already,
            b'=' | b'L' | b'H' => Answer::Rejected("Vom Winlink-Server zurückgestellt".into()),
            b'R' => Answer::Rejected("Vom Winlink-Server abgelehnt".into()),
            b'E' => Answer::Rejected("Winlink-Server meldet Fehler im Vorschlag".into()),
            b'!' | b'A' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let off: usize = reply[start..i]
                    .parse()
                    .map_err(|_| B2fError::Protocol("Versatz fehlt in der Antwort".into()))?;
                // Zu großer Versatz: von vorn (wie wl2k-go).
                Answer::Accept(if off > MAX_OFFSET || off >= o.data.len() {
                    0
                } else {
                    off
                })
            }
            _ => {
                return Err(B2fError::Protocol(format!(
                    "Ungültiges Zeichen „{}“ in der Antwort",
                    c as char
                )))
            }
        };
        out.push(a);
    }
    if out.len() != batch.len() {
        return Err(B2fError::Protocol(
            "Zu wenige Antworten auf die Vorschläge".into(),
        ));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::super::lzhuf;
    use super::super::message::WlFile;
    use super::*;

    const SID: &str = "[hamterm-0.9.0-B2FHM$]";
    const SOH: u8 = 1;
    const STX: u8 = 2;
    const EOT: u8 = 4;

    #[test]
    fn modem_params_block_and_wait() {
        let p = SessionParams::modem(Duration::from_secs(600));
        assert_eq!(p.block_size, SessionParams::telnet().block_size);
        assert_eq!(p.wait, Duration::from_secs(600));
    }

    /// Test-Leitung: spielt die vorgegebenen Stücke des Servers der Reihe
    /// nach ab (`None` = Zeitüberschreitung), danach „Verbindung getrennt“;
    /// zeichnet alles Gesendete auf.
    struct ScriptLink {
        incoming: VecDeque<Option<Vec<u8>>>,
        sent: Vec<u8>,
        closed: bool,
    }

    impl ScriptLink {
        fn new(chunks: Vec<Vec<u8>>) -> Self {
            ScriptLink {
                incoming: chunks.into_iter().map(Some).collect(),
                sent: Vec::new(),
                closed: false,
            }
        }
        fn sent_text(&self) -> String {
            String::from_utf8_lossy(&self.sent).into_owned()
        }
    }

    impl ByteLink for ScriptLink {
        fn send(&mut self, data: &[u8]) -> Result<(), LinkError> {
            self.sent.extend_from_slice(data);
            Ok(())
        }
        fn recv(&mut self, _wait: Duration) -> Result<Option<Vec<u8>>, LinkError> {
            match self.incoming.pop_front() {
                Some(Some(d)) => Ok(Some(d)),
                Some(None) => Ok(None),
                None => Err(LinkError::Closed),
            }
        }
        fn close(&mut self) {
            self.closed = true;
        }
    }

    fn creds(password: &str) -> Credentials {
        Credentials {
            call: "N0CALL".into(),
            password: Zeroizing::new(password.into()),
        }
    }

    /// Begrüßung des CMS nach der Telnet-Anmeldung (Aufbau wie
    /// `readHandshake` in wl2k-go erwartet).
    fn hello() -> Vec<u8> {
        b"[WL2K-5.0-B2FWIHJM$]\r;PQ: 23753528\rCMS via TEST >\r".to_vec()
    }

    fn msg(mid: &str, subject: &str) -> WlMessage {
        WlMessage {
            mid: mid.into(),
            date_ms: 1_764_999_960_000,
            msg_type: "Private".into(),
            from: "OE2XYZ".into(),
            to: vec!["N0CALL".into()],
            cc: vec![],
            subject: subject.into(),
            mbo: "OE2XYZ".into(),
            body: b"Hallo Welt\r\n".to_vec(),
            files: vec![],
        }
    }

    /// Prüfsumme eines Vorschlagsblocks wie `sendOutbound` in wl2k-go.
    fn prop_checksum(lines: &[String]) -> u8 {
        let mut sum: i64 = 0;
        for l in lines {
            sum += l.bytes().map(i64::from).sum::<i64>() + 13;
        }
        ((-sum) & 0xff) as u8
    }

    /// Vorschläge des Servers samt `F>`-Zeile und den komprimierten Daten.
    fn offer(msgs: &[&WlMessage]) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut lines = Vec::new();
        let mut data = Vec::new();
        for m in msgs {
            let raw = m.encode();
            let c = lzhuf::compress(&raw);
            lines.push(format!("FC EM {} {} {} 0", m.mid, raw.len(), c.len()));
            data.push(c);
        }
        let mut out = String::new();
        for l in &lines {
            out.push_str(l);
            out.push('\r');
        }
        out.push_str(&format!("F> {:02X}\r", prop_checksum(&lines)));
        (out.into_bytes(), data)
    }

    /// Ein Block: SOH-Kopf, STX-Stücke bis 250 Byte, EOT mit Prüfsumme.
    fn block(title: &str, data: &[u8]) -> Vec<u8> {
        let mut out = vec![SOH, (title.len() + 3) as u8];
        out.extend_from_slice(title.as_bytes());
        out.extend_from_slice(&[0, b'0', 0]);
        let mut sum: u32 = 0;
        for chunk in data.chunks(250) {
            out.push(STX);
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
            sum += chunk.iter().map(|&b| u32::from(b)).sum::<u32>();
        }
        out.push(EOT);
        out.push((sum as u8).wrapping_neg());
        out
    }

    /// Blöcke aus dem Gesendeten herauslesen (Daten je Block, Prüfsumme
    /// geprüft).
    fn sent_blocks(sent: &[u8]) -> Vec<(String, Vec<u8>)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < sent.len() {
            if sent[i] != SOH {
                i += 1;
                continue;
            }
            let hlen = sent[i + 1] as usize;
            let head = &sent[i + 2..i + 2 + hlen];
            let title_end = head.iter().position(|&b| b == 0).unwrap();
            let title = String::from_utf8_lossy(&head[..title_end]).into_owned();
            assert_eq!(&head[title_end..], b"\x000\x00", "Versatz 0");
            i += 2 + hlen;
            let mut data = Vec::new();
            let mut sum: u32 = 0;
            loop {
                match sent[i] {
                    STX => {
                        let n = sent[i + 1] as usize;
                        assert!(n <= 250 && n > 0);
                        data.extend_from_slice(&sent[i + 2..i + 2 + n]);
                        sum += sent[i + 2..i + 2 + n]
                            .iter()
                            .map(|&b| u32::from(b))
                            .sum::<u32>();
                        i += 2 + n;
                    }
                    EOT => {
                        assert_eq!((sum + u32::from(sent[i + 1])) % 256, 0, "Prüfsumme");
                        i += 2;
                        break;
                    }
                    b => panic!("unerwartetes Byte {b}"),
                }
            }
            out.push((title, data));
        }
        out
    }

    fn known(mids: &[&str]) -> HashSet<String> {
        mids.iter().map(|s| s.to_string()).collect()
    }

    // Referenzwerte aus wl2k-go, fbb/secure_test.go (TestSecureLoginResponse),
    // Copyright (c) Martin Hebnes Pedersen LA5NTA, MIT-Lizenz.
    #[test]
    fn login_response_matches_reference() {
        assert_eq!(secure_login_response("23753528", "FOOBAR"), "72768415");
        assert_eq!(secure_login_response("23753528", "FooBar"), "95074758");
    }

    #[test]
    fn login_rejected_maps_error() {
        let mut link = ScriptLink::new(vec![
            hello(),
            b"*** [1] Secure login failed - account password does not match. - Disconnecting (127.0.0.1)\r".to_vec(),
        ]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert_eq!(r, Err(B2fError::LoginRejected));
        assert_eq!(
            B2fError::LoginRejected.to_string(),
            "Winlink-Anmeldung abgelehnt"
        );
        let t = link.sent_text();
        assert!(
            t.starts_with(";FW: N0CALL\r[hamterm-0.9.0-B2FHM$]\r;PR: 72768415\r"),
            "{t:?}"
        );
        assert!(t.ends_with("FF\r"), "{t:?}");
        assert!(link.closed);
    }

    #[test]
    fn send_one_accepted() {
        let m = msg("ABCDEF123456", "Test");
        let raw = m.encode();
        let comp = lzhuf::compress(&raw);
        let mut link = ScriptLink::new(vec![hello(), b"FS +\r".to_vec(), b"FF\r".to_vec()]);
        let ex = Exchange {
            outgoing: vec![(7, m.clone())],
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![7]);
        assert!(r.already.is_empty() && r.rejected.is_empty() && r.received.is_empty());
        let t = link.sent_text();
        let prop = format!("FC EM ABCDEF123456 {} {} 0", raw.len(), comp.len());
        let cs = prop_checksum(std::slice::from_ref(&prop));
        assert!(
            t.contains(&format!("{prop}\rF> {cs:02X}\r")),
            "Vorschlag fehlt: {t:?}"
        );
        let blocks = sent_blocks(&link.sent);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].0, "Test");
        assert_eq!(blocks[0].1, comp);
        assert_eq!(lzhuf::decompress(&blocks[0].1).unwrap(), raw);
        assert!(t.ends_with("FQ\r"), "{t:?}");
    }

    #[test]
    fn send_rejected_and_already() {
        let ms: Vec<WlMessage> = [
            "AAAAAAAAAAA1",
            "AAAAAAAAAAA2",
            "AAAAAAAAAAA3",
            "AAAAAAAAAAA4",
        ]
        .iter()
        .map(|mid| msg(mid, mid))
        .collect();
        // Antwortzeichen laut B2F und wl2k-go `parseProposalAnswer`:
        // + annehmen, - schon vorhanden, = später, R abgelehnt.
        let mut link = ScriptLink::new(vec![hello(), b"FS +-=R\r".to_vec(), b"FF\r".to_vec()]);
        let ex = Exchange {
            outgoing: ms
                .iter()
                .cloned()
                .enumerate()
                .map(|(i, m)| (i as i64 + 1, m))
                .collect(),
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![1]);
        assert_eq!(r.already, vec![2]);
        assert_eq!(r.rejected.len(), 2);
        assert_eq!(r.rejected[0].0, 3);
        assert_eq!(r.rejected[1].0, 4);
        assert!(!r.rejected[0].1.is_empty() && !r.rejected[1].1.is_empty());
        let blocks = sent_blocks(&link.sent);
        assert_eq!(blocks.len(), 1, "nur die angenommene Nachricht");
        assert_eq!(blocks[0].0, "AAAAAAAAAAA1");
    }

    #[test]
    fn send_accept_with_offset_resumes() {
        let mut m = msg("OFFS00000001", "Versatz");
        m.body = (0..2000u32).map(|i| (i * 7 % 251) as u8).collect();
        let comp = lzhuf::compress(&m.encode());
        let mut link = ScriptLink::new(vec![hello(), b"FS !100\r".to_vec(), b"FF\r".to_vec()]);
        let ex = Exchange {
            outgoing: vec![(1, m)],
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![1]);
        let mut head = vec![SOH, 12];
        head.extend_from_slice(b"Versatz\x00100\x00");
        let pos = link
            .sent
            .windows(head.len())
            .position(|w| w == head.as_slice())
            .expect("Kopf mit Versatz 100");
        let start = pos + head.len();
        assert_eq!(link.sent[start], STX);
        assert_eq!(&link.sent[start + 2..start + 12], &comp[100..110]);
    }

    #[test]
    fn non_ascii_subject_gives_ascii_title() {
        assert_eq!(proposal_title(""), "No title");
        let t = proposal_title("Grüße aus Linz");
        assert!(t.is_ascii() && t.starts_with("=?"), "{t}");
        let long = proposal_title(&"ä".repeat(200));
        assert!(long.len() <= 80 && long.is_ascii());
    }

    #[test]
    fn send_more_than_five_uses_two_rounds() {
        let ms: Vec<WlMessage> = (1..=6)
            .map(|i| msg(&format!("MID00000000{i}"), "x"))
            .collect();
        let mut link = ScriptLink::new(vec![
            hello(),
            b"FS +++++\r".to_vec(),
            b"FF\r".to_vec(),
            b"FS +\r".to_vec(),
            b"FF\r".to_vec(),
        ]);
        let ex = Exchange {
            outgoing: ms
                .into_iter()
                .enumerate()
                .map(|(i, m)| (i as i64, m))
                .collect(),
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(sent_blocks(&link.sent).len(), 6);
    }

    #[test]
    fn receive_one_with_attachment() {
        let mut m = msg("RECV00000001", "Mit Anhang");
        m.files.push(WlFile {
            name: "bild.bin".into(),
            data: (0..=255u8).cycle().take(1000).collect(),
        });
        let (props, data) = offer(&[&m]);
        let mut srv = props;
        srv.extend(block("Mit Anhang", &data[0]));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        )
        .unwrap();
        assert_eq!(r.received.len(), 1);
        let got = &r.received[0];
        assert_eq!(got.mid, m.mid);
        assert_eq!(got.subject, m.subject);
        assert_eq!(got.body, m.body);
        assert_eq!(got.files, m.files);
        let t = link.sent_text();
        assert!(t.contains("FF\rFS +\r"), "{t:?}");
    }

    #[test]
    fn receive_in_small_chunks() {
        // Server-Daten kommen byteweise an.
        let m = msg("RECV00000002", "klein");
        let (props, data) = offer(&[&m]);
        let mut srv = hello();
        srv.extend(props);
        srv.extend(block("klein", &data[0]));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(srv.into_iter().map(|b| vec![b]).collect());
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        )
        .unwrap();
        assert_eq!(r.received.len(), 1);
    }

    #[test]
    fn receive_known_mid_answers_already_have() {
        let old = msg("KNOWN0000001", "alt");
        let new = msg("NEW000000001", "neu");
        let (props, data) = offer(&[&old, &new]);
        let mut srv = props;
        srv.extend(block("neu", &data[1]));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&["KNOWN0000001"]),
            SID,
        )
        .unwrap();
        // Bekannte Mid: „schon vorhanden“ (wl2k-go `DirHandler.GetInboundAnswer`
        // antwortet `fbb.Reject` = '-'); '=' hieße „später“ und der CMS böte
        // die Nachricht bei jedem Lauf wieder an.
        assert!(
            link.sent_text().contains("FS -+\r"),
            "{:?}",
            link.sent_text()
        );
        assert_eq!(r.received.len(), 1);
        assert_eq!(r.received[0].mid, "NEW000000001");
    }

    #[test]
    fn duplicate_proposal_in_batch_is_deferred() {
        let m = msg("DUP000000001", "doppelt");
        let (props, data) = offer(&[&m, &m]);
        let mut srv = props;
        srv.extend(block("doppelt", &data[0]));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        )
        .unwrap();
        assert!(link.sent_text().contains("FS +=\r"));
        assert_eq!(r.received.len(), 1);
    }

    #[test]
    fn bad_checksum_is_protocol_error_and_nothing_received() {
        let m = msg("BAD000000001", "kaputt");
        let (props, data) = offer(&[&m]);
        let mut b = block("kaputt", &data[0]);
        let last = b.len() - 1;
        b[last] = b[last].wrapping_add(1);
        let mut srv = props;
        srv.extend(b);
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let (res, err) = run_session_partial(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(matches!(err, Some(B2fError::Protocol(_))), "{err:?}");
        assert!(res.received.is_empty());
        assert!(link.closed);
    }

    #[test]
    fn bad_proposal_checksum_is_protocol_error() {
        let m = msg("BAD000000002", "x");
        let (mut props, _) = offer(&[&m]);
        // Prüfsumme in der F>-Zeile verfälschen.
        let n = props.len();
        props[n - 2] = if props[n - 2] == b'0' { b'1' } else { b'0' };
        let mut link = ScriptLink::new(vec![hello(), props]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(matches!(r, Err(B2fError::Protocol(_))), "{r:?}");
        assert!(!link.sent_text().contains("FS "));
    }

    #[test]
    fn bare_prompt_without_proposals_counts_as_ff() {
        // Manche Server schicken bei „nichts zu senden“ ein nacktes `F>`
        // statt `FF`; das gilt wie `FF`.
        let m = msg("BARE00000001", "Test");
        let mut link = ScriptLink::new(vec![hello(), b"FS +\r".to_vec(), b"F>\r".to_vec()]);
        let ex = Exchange {
            outgoing: vec![(7, m)],
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![7]);
        assert!(r.received.is_empty());
        assert!(link.sent_text().ends_with("FQ\r"));
    }

    #[test]
    fn bare_prompt_after_proposals_is_protocol_error() {
        let m = msg("BARE00000002", "x");
        let (props, _) = offer(&[&m]);
        let text = String::from_utf8(props).unwrap();
        let cut = text.find("F> ").unwrap();
        let props = format!("{}F>\r", &text[..cut]).into_bytes();
        let mut link = ScriptLink::new(vec![hello(), props]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(matches!(r, Err(B2fError::Protocol(_))), "{r:?}");
        assert!(!link.sent_text().contains("FS "));
    }

    #[test]
    fn link_drop_mid_block_returns_error_without_partial_message() {
        let a = msg("DROP00000001", "ganz");
        let mut b = msg("DROP00000002", "halb");
        b.body = vec![b'x'; 3000];
        let (props, data) = offer(&[&a, &b]);
        let mut srv = props;
        srv.extend(block("ganz", &data[0]));
        let half = block("halb", &data[1]);
        srv.extend_from_slice(&half[..half.len() / 2]);
        // Danach endet das Skript: Verbindung getrennt.
        let mut link = ScriptLink::new(vec![hello(), srv.clone()]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert_eq!(r, Err(B2fError::Link(LinkError::Closed)));

        let mut link = ScriptLink::new(vec![hello(), srv]);
        let (res, err) = run_session_partial(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert_eq!(err, Some(B2fError::Link(LinkError::Closed)));
        // Nur die vollständig empfangene Nachricht, keine halbe.
        assert_eq!(res.received.len(), 1);
        assert_eq!(res.received[0].mid, "DROP00000001");
    }

    #[test]
    fn link_drop_after_sending_does_not_count_as_sent() {
        let m = msg("SENT00000001", "weg");
        // Server nimmt an, trennt aber vor der Bestätigung (nächste Zeile).
        let mut link = ScriptLink::new(vec![hello(), b"FS +\r".to_vec()]);
        let ex = Exchange {
            outgoing: vec![(1, m)],
        };
        let (res, err) = run_session_partial(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID);
        assert_eq!(err, Some(B2fError::Link(LinkError::Closed)));
        assert!(res.sent.is_empty());
    }

    #[test]
    fn server_error_after_block_is_protocol_error() {
        let m = msg("SENT00000002", "weg");
        let mut link = ScriptLink::new(vec![
            hello(),
            b"FS +\r".to_vec(),
            b"*** Message rejected\r".to_vec(),
        ]);
        let ex = Exchange {
            outgoing: vec![(1, m)],
        };
        let (res, err) = run_session_partial(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID);
        assert!(
            matches!(err, Some(B2fError::Protocol(ref s)) if s.contains("Message rejected")),
            "{err:?}"
        );
        assert!(res.sent.is_empty());
    }

    #[test]
    fn timeout_maps_error() {
        let mut link = ScriptLink {
            incoming: vec![Some(hello()), None].into(),
            sent: Vec::new(),
            closed: false,
        };
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert_eq!(r, Err(B2fError::Timeout));
    }

    #[test]
    fn server_without_b2_is_protocol_error() {
        let mut link = ScriptLink::new(vec![b"[FBB-7.0-FHM$]\rFBB >\r".to_vec()]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(matches!(r, Err(B2fError::Protocol(_))), "{r:?}");
    }

    #[test]
    fn password_never_sent() {
        let pw = "GeheimesPasswort42";
        let out = msg("PWTEST000001", "Passworttest");
        let inc = msg("PWTEST000002", "eingehend");
        let (props, data) = offer(&[&inc]);
        let mut srv = b"FS +\r".to_vec();
        srv.extend(props);
        srv.extend(block("eingehend", &data[0]));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let ex = Exchange {
            outgoing: vec![(1, out)],
        };
        let r = run_session(&mut link, &creds(pw), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![1]);
        assert_eq!(r.received.len(), 1);
        let t = link.sent_text().to_lowercase();
        assert!(!t.contains(&pw.to_lowercase()));
        assert!(t.contains(&format!(";pr: {}\r", secure_login_response("23753528", pw))));
        // Auch die Fehlersicht zeigt kein Passwort.
        assert!(!format!("{:?}", creds(pw)).contains(pw));
    }

    /// Vorschlagszeilen samt `F>` aus fertigen Zeilen.
    fn offer_lines(lines: &[String]) -> Vec<u8> {
        let mut out = String::new();
        for l in lines {
            out.push_str(l);
            out.push('\r');
        }
        out.push_str(&format!("F> {:02X}\r", prop_checksum(lines)));
        out.into_bytes()
    }

    #[test]
    fn oversized_proposal_is_refused_without_alloc() {
        let ok = msg("SMALL0000001", "klein");
        let raw = ok.encode();
        let comp = lzhuf::compress(&raw);
        let lines = vec![
            "FC EM BIG000000001 99999999999999999999999 4000000000 0".to_string(),
            format!("FC EM BIG000000002 100 {} 0", MAX_MESSAGE + 1),
            format!("FC EM SMALL0000001 {} {} 0", raw.len(), comp.len()),
        ];
        let mut srv = offer_lines(&lines);
        srv.extend(block("klein", &comp));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        )
        .unwrap();
        assert!(
            link.sent_text().contains("FS --+\r"),
            "{:?}",
            link.sent_text()
        );
        assert_eq!(r.received.len(), 1);
        assert_eq!(r.received[0].mid, "SMALL0000001");
        // Abgelehnte Übergrößen bleiben nicht stumm.
        assert_eq!(r.refused_oversize, ["BIG000000001", "BIG000000002"]);
    }

    #[test]
    fn too_many_proposals_in_block_is_protocol_error() {
        let lines: Vec<String> = (0..=MAX_INBOUND_PROPOSALS)
            .map(|i| format!("FC EM MANY{i:08} 10 10 0"))
            .collect();
        let mut srv = offer_lines(&lines);
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let (res, err) = run_session_partial(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(matches!(err, Some(B2fError::Protocol(_))), "{err:?}");
        assert!(res.received.is_empty());
        assert!(!link.sent_text().contains("FS "), "{:?}", link.sent_text());
    }

    #[test]
    fn max_proposals_in_block_are_answered() {
        // Genau an der Grenze: alle bekannt, Antwort „-“ für jeden.
        let mids: Vec<String> = (0..MAX_INBOUND_PROPOSALS)
            .map(|i| format!("MANY{i:08}"))
            .collect();
        let lines: Vec<String> = mids.iter().map(|m| format!("FC EM {m} 10 10 0")).collect();
        let mut srv = offer_lines(&lines);
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let ids: Vec<&str> = mids.iter().map(String::as_str).collect();
        run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&ids),
            SID,
        )
        .unwrap();
        let fs = format!("FS {}\r", "-".repeat(MAX_INBOUND_PROPOSALS));
        assert!(link.sent_text().contains(&fs), "{:?}", link.sent_text());
    }

    #[test]
    fn session_byte_budget_defers_further_proposals() {
        let a = msg("BUDGET000001", "a");
        let b = msg("BUDGET000002", "b");
        let c = msg("BUDGET000003", "c");
        let (props, data) = offer(&[&a, &b]);
        // Platz für a, nicht mehr für b.
        let budget = data[0].len() + data[1].len() - 1;
        let mut srv = props;
        srv.extend(block("a", &data[0]));
        // Nächste Runde: c wird ebenfalls zurückgestellt.
        let (props2, _) = offer(&[&c]);
        srv.extend(props2);
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let (res, err) = run_session_limited(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
            budget,
        );
        assert_eq!(err, None);
        let t = link.sent_text();
        assert!(t.contains("FS +=\r"), "{t:?}");
        assert!(t.contains("FS =\r"), "{t:?}");
        assert_eq!(res.received.len(), 1);
        assert_eq!(res.received[0].mid, "BUDGET000001");
    }

    #[test]
    fn decompressed_size_over_limit_is_protocol_error() {
        let m = msg("HUGE00000001", "riesig");
        let mut comp = lzhuf::compress(&m.encode());
        // Kopf behauptet 4 GiB entpackt.
        comp[2..6].copy_from_slice(&u32::MAX.to_le_bytes());
        let lines = vec![format!("FC EM HUGE00000001 100 {} 0", comp.len())];
        let mut srv = offer_lines(&lines);
        srv.extend(block("riesig", &comp));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let (res, err) = run_session_partial(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        );
        assert!(
            matches!(err, Some(B2fError::Protocol(ref s)) if s.contains("zu groß")),
            "{err:?}"
        );
        assert!(res.received.is_empty());
    }

    #[test]
    fn header_mid_differs_uses_proposal_mid() {
        let m = msg("HEAD00000001", "andere Mid");
        let raw = m.encode();
        let comp = lzhuf::compress(&raw);
        let lines = vec![format!("FC EM PROP00000001 {} {} 0", raw.len(), comp.len())];
        let mut srv = offer_lines(&lines);
        srv.extend(block("andere Mid", &comp));
        srv.extend_from_slice(b"FQ\r");
        let mut link = ScriptLink::new(vec![hello(), srv]);
        let r = run_session(
            &mut link,
            &creds("FOOBAR"),
            Exchange::default(),
            &known(&[]),
            SID,
        )
        .unwrap();
        assert_eq!(r.received.len(), 1);
        assert_eq!(r.received[0].mid, "PROP00000001");
        assert_eq!(r.received[0].subject, "andere Mid");
    }

    #[test]
    fn login_rejected_after_proposals_sent() {
        let m = msg("LOGIN0000001", "x");
        let mut link = ScriptLink::new(vec![
            hello(),
            b"*** [1] Secure login failed - account password does not match. - Disconnecting (127.0.0.1)\r".to_vec(),
        ]);
        let ex = Exchange {
            outgoing: vec![(1, m)],
        };
        let (res, err) = run_session_partial(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID);
        assert_eq!(err, Some(B2fError::LoginRejected));
        assert!(link.sent_text().contains("FC EM LOGIN0000001 "));
        assert!(res.sent.is_empty() && res.already.is_empty() && res.rejected.is_empty());
        assert!(sent_blocks(&link.sent).is_empty());
    }

    #[test]
    fn login_check_accepts_on_server_answer_without_waiting() {
        // Server bleibt nach der Antwort verbunden (danach kämen nur
        // Zeitüberschreitungen); wir beenden selbst.
        for answer in [&b"FF\r"[..], b"FQ\r", b";PM: x\rFC EM ABC 10 10 0\rF> 00\r"] {
            let mut link = ScriptLink {
                incoming: vec![Some(hello()), Some(answer.to_vec()), None, None].into(),
                sent: Vec::new(),
                closed: false,
            };
            assert_eq!(login_check(&mut link, &creds("FOOBAR"), SID), Ok(()));
            let t = link.sent_text();
            assert!(t.contains("; WL2K DE N0CALL\rFF\r"), "{t:?}");
            assert!(!t.contains("FS "), "nichts annehmen: {t:?}");
            if answer != b"FQ\r" {
                assert!(t.ends_with("FQ\r"), "{t:?}");
            }
            assert!(link.closed);
            assert_eq!(link.incoming.len(), 2, "nicht weiter gewartet");
        }
    }

    #[test]
    fn login_check_error_lines_fail() {
        let mut link = ScriptLink::new(vec![
            hello(),
            b"*** Unknown callsign - Disconnecting\r".to_vec(),
        ]);
        let r = login_check(&mut link, &creds("FOOBAR"), SID);
        assert!(
            matches!(r, Err(B2fError::Protocol(ref s)) if s.contains("Unknown callsign")),
            "{r:?}"
        );
        let mut link = ScriptLink::new(vec![
            hello(),
            b"*** [1] Secure login failed - account password does not match. - Disconnecting (127.0.0.1)\r".to_vec(),
        ]);
        assert_eq!(
            login_check(&mut link, &creds("FOOBAR"), SID),
            Err(B2fError::LoginRejected)
        );
        // Ohne Antwort getrennt: kein Erfolg.
        let mut link = ScriptLink::new(vec![hello()]);
        assert_eq!(
            login_check(&mut link, &creds("FOOBAR"), SID),
            Err(B2fError::Link(LinkError::Closed))
        );
    }

    #[test]
    fn answer_e_and_lowercase_chars() {
        let ms: Vec<WlMessage> = (1..=5)
            .map(|i| msg(&format!("CASE0000000{i}"), "x"))
            .collect();
        // y = annehmen, n = schon vorhanden, l = später, e/E = Fehler im Vorschlag.
        let mut link = ScriptLink::new(vec![hello(), b"FS ynleE\r".to_vec(), b"FF\r".to_vec()]);
        let ex = Exchange {
            outgoing: ms
                .into_iter()
                .enumerate()
                .map(|(i, m)| (i as i64 + 1, m))
                .collect(),
        };
        let r = run_session(&mut link, &creds("FOOBAR"), ex, &known(&[]), SID).unwrap();
        assert_eq!(r.sent, vec![1]);
        assert_eq!(r.already, vec![2]);
        let ids: Vec<i64> = r.rejected.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![3, 4, 5]);
        assert!(r.rejected[1].1.contains("Fehler") && r.rejected[2].1.contains("Fehler"));
        assert!(r.rejected[0].1.contains("zurückgestellt"));
        assert_eq!(sent_blocks(&link.sent).len(), 1);
    }
}
