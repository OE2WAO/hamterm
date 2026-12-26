//! Leitung zur Box über die Engine: AX.25-Verbindung (mit V-Digis) zum
//! ersten Knoten bzw. zur Box, danach je Knoten `C <Rufzeichen>` bis zum
//! Ziel (§5.2). Empfang über den rohen Abgriff (`RawTap`/`SessionRaw`),
//! Senden über `SendRaw` im Zeichensatz `mail.charset`.
//!
//! Betriebsart Winlink-Gateway ([`EngineLink::connect_raw`]): gleicher
//! Aufbau, aber reine Sitzung (die Engine speist nichts ein) und Empfang
//! roh ohne Zeichensatz-/Zeilenwandlung ([`EngineLink::recv_raw`]) für B2F.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use hamterm_ax25::LinkState;
use hamterm_transport::PortId;
use tokio::sync::broadcast::{error::TryRecvError, Receiver};

use super::link::{BoxLink, LineNormalizer, RadioError};
use super::route::RadioRoute;
use crate::mail::parse::encode_text;
use crate::own_calls::ProfileId;
use crate::route::contacts::ensure_node_contacts;
use crate::route::step::{PathStepper, StepAction};
use crate::settings::MailCharset;
use crate::store::Store;
use crate::{Command, CommandReply, EngineHandle, Event, SessionId, TransferInfo, TransferState};

/// So viele Bytes vom Ende der Rohdaten während einer Übertragung behalten:
/// darin steht nach dem letzten Block der Prompt der Box.
const BINARY_TAIL: usize = 512;

/// Frist beim Trennen.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);
/// Frist beim Trennen auf einem Modemport: Trennzeit des Modems (30 s) und
/// Reserve.
const MODEM_CLOSE_TIMEOUT: Duration = Duration::from_secs(35);
/// Wie oft `abort` mindestens geprüft wird.
const ABORT_SLICE: Duration = Duration::from_millis(500);
/// Abfrageabstand der Ereignisse.
const POLL: Duration = Duration::from_millis(10);

/// Dekodiert Empfangsstücke im Zeichensatz: gültiges UTF-8 bleibt UTF-8
/// (eine am Stückende angefangene Folge wartet auf das nächste Stück),
/// sonst Latin-1 bzw. CP437 (bei `Utf8`: Latin-1 als Rückfall). CR/CRLF → `\n`.
struct ChunkDecoder {
    charset: MailCharset,
    pending: Vec<u8>,
    norm: LineNormalizer,
}

impl ChunkDecoder {
    fn new(charset: MailCharset) -> Self {
        ChunkDecoder {
            charset,
            pending: Vec::new(),
            norm: LineNormalizer::default(),
        }
    }

    fn push(&mut self, data: &[u8]) -> String {
        self.pending.extend_from_slice(data);
        let text = match std::str::from_utf8(&self.pending) {
            Ok(s) => {
                let s = s.to_string();
                self.pending.clear();
                s
            }
            Err(e) if e.error_len().is_none() => {
                // Angefangene Folge am Ende: Rest aufheben.
                let cut = e.valid_up_to();
                let s = String::from_utf8_lossy(&self.pending[..cut]).into_owned();
                self.pending.drain(..cut);
                s
            }
            Err(_) => self.fallback(),
        };
        self.norm.push(&text)
    }

    /// Aufgehobene Bytes ohne Fortsetzung im Zeichensatz ausgeben.
    fn flush(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let t = self.fallback();
        self.norm.push(&t)
    }

    fn fallback(&mut self) -> String {
        let raw = std::mem::take(&mut self.pending);
        match self.charset {
            MailCharset::Utf8 | MailCharset::Latin1 => raw.iter().map(|&b| b as char).collect(),
            MailCharset::Cp437 => crate::mail::parse::decode_text(&raw, MailCharset::Cp437),
        }
    }
}

/// Leitung zur Box über eine Sitzung der Engine.
pub struct EngineLink {
    engine: EngineHandle,
    rx: Receiver<Event>,
    id: SessionId,
    charset: MailCharset,
    dec: ChunkDecoder,
    /// Schon dekodierter, noch nicht gelieferter Text.
    pending: String,
    closed: bool,
    /// Höchstdauer, die `close` auf das Ende der Verbindung wartet.
    close_timeout: Duration,
    /// Die Sitzung wurde neu aufgebaut (`SessionReset`, Betriebsart Gateway):
    /// `recv_raw` scheitert, die Sitzung steht aber noch und wird beim
    /// Schließen getrennt (anders als `closed`).
    reset: bool,
    sent: u64,
    received: u64,
    /// DIDADIT erlaubt (`set_binary`).
    binary: bool,
    /// Stand der Übertragung seit `set_binary(true)`.
    transfer: Option<TransferInfo>,
    /// Übertragung läuft: Rohdaten sind Blöcke, nicht Text (nur das Ende
    /// wird behalten).
    in_transfer: bool,
    tail: Vec<u8>,
    /// Rohdaten vom Aufbau, die `recv_raw` zuerst liefert (Betriebsart
    /// Gateway).
    raw_pending: Vec<u8>,
    /// Sende-Id der letzten Sendung, deren `Delivered` noch aussteht
    /// (Betriebsart Gateway, siehe [`EngineLink::tx_outstanding`]).
    unconfirmed: Option<u64>,
}

/// Text aus dem Aufbau (dekodiert, Zeilenende `\n`) zurück in Bytes für
/// den rohen Empfang: `\n` → CR, Zeichen bis U+00FF als ein Byte, sonst
/// UTF-8. Betrifft nur Text vor der SID des Gateways (Knotenmeldungen,
/// Leerzeile), der in der Praxis ASCII ist.
fn text_to_raw(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\n' => out.push(b'\r'),
            c if (c as u32) <= 0xFF => out.push(c as u32 as u8),
            c => out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    out
}

impl EngineLink {
    /// Baut den Weg `route` auf (eigenes Rufzeichen aus dem Pool von `profile`): AX.25 zum ersten Knoten (bzw. ohne Knoten
    /// zur Box) über die V-Digis, dann je Knoten `C <nächster>`. Liefert die
    /// Leitung, sobald das Ziel erreicht ist; alles danach Empfangene (auch
    /// Anmeldeabfrage und Login-Block) liefert `recv`. `on_session` erfährt
    /// die Sitzung, sobald die Engine sie angelegt hat (vor dem Weg über die
    /// Knoten), z. B. für den Tab der Oberfläche.
    pub fn connect(
        engine: &EngineHandle,
        port: PortId,
        profile: ProfileId,
        route: &RadioRoute,
        charset: MailCharset,
        abort: &AtomicBool,
        on_session: &dyn Fn(SessionId),
    ) -> Result<(EngineLink, SessionId), RadioError> {
        Self::open(
            engine, port, profile, route, charset, abort, on_session, false, None,
        )
    }

    /// Wie [`EngineLink::connect`], Ziel ist ein Winlink-Gateway: Die
    /// Sitzung ist ab dem Anlegen „rein“ (`Command::ConnectGateway`: keine Anmelde-Automatik,
    /// keine Kennzeile, kein hamterm-Modus), erreicht ist das Ziel direkt
    /// mit dem UA bzw. über Knoten mit dessen Erfolgsmeldung – danach wird
    /// nicht auf eine Eingabeaufforderung gewartet (das Gateway darf
    /// schweigen). Fehler beim Aufbau: [`RadioError::Gateway`]. Empfang nur
    /// über [`EngineLink::recv_raw`]. `local` gibt das eigene Rufzeichen
    /// fest vor (`None`: aus dem Pool).
    #[allow(clippy::too_many_arguments)]
    pub fn connect_raw(
        engine: &EngineHandle,
        port: PortId,
        profile: ProfileId,
        route: &RadioRoute,
        abort: &AtomicBool,
        on_session: &dyn Fn(SessionId),
        local: Option<&str>,
    ) -> Result<(EngineLink, SessionId), RadioError> {
        Self::open(
            engine,
            port,
            profile,
            route,
            MailCharset::Latin1,
            abort,
            on_session,
            true,
            local,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn open(
        engine: &EngineHandle,
        port: PortId,
        profile: ProfileId,
        route: &RadioRoute,
        charset: MailCharset,
        abort: &AtomicBool,
        on_session: &dyn Fn(SessionId),
        gateway: bool,
        local: Option<&str>,
    ) -> Result<(EngineLink, SessionId), RadioError> {
        // Nur neue Ereignisse: den Empfänger seit dem Start braucht das Fenster.
        let rx = engine.subscribe_new();
        let first = route.first().call.clone();
        let via = route.first().digis.clone();
        // Gateway: rein ab dem Anlegen (ein Befehl), damit eine Kennung der
        // Gegenstelle gleich nach dem UA kein hamterm-Angebot auslöst.
        let connect = if gateway {
            Command::ConnectGateway {
                port,
                profile,
                remote: first.clone(),
                via,
                local: local.map(str::to_string),
            }
        } else {
            Command::Connect {
                port,
                profile,
                remote: first.clone(),
                via,
            }
        };
        // Modemports trennen langsamer.
        let close_timeout = match engine.command(Command::IsModemPort(port)) {
            Ok(CommandReply::Flag(true)) => MODEM_CLOSE_TIMEOUT,
            _ => CLOSE_TIMEOUT,
        };
        let id = match engine.command(connect).map_err(RadioError::Io)? {
            CommandReply::Session(id) => id,
            r => return Err(RadioError::Io(format!("unerwartete Antwort {r:?}"))),
        };
        on_session(id);
        let mut link = EngineLink {
            engine: engine.share(),
            rx,
            id,
            charset,
            dec: ChunkDecoder::new(charset),
            pending: String::new(),
            closed: false,
            close_timeout,
            reset: false,
            sent: 0,
            received: 0,
            binary: false,
            transfer: None,
            in_transfer: false,
            tail: Vec::new(),
            raw_pending: Vec::new(),
            unconfirmed: None,
        };
        if !gateway {
            if let Err(e) = engine.command(Command::RawTap {
                session: id,
                on: true,
            }) {
                link.close();
                return Err(RadioError::Io(e));
            }
        }
        let reached = link.establish(route, &first, abort).and_then(|()| {
            // Am Ziel: Knotenmeldungen im Mail-Text wechseln es nicht mehr.
            engine
                .command(Command::TargetReached { session: id })
                .map(|_| ())
                .map_err(RadioError::Io)
        });
        let reached = match reached {
            // Gateway: Fehler beim Aufbau klar benennen.
            Err(RadioError::Route(t)) if gateway => Err(RadioError::Gateway(t)),
            Err(RadioError::Disconnected(_)) if gateway => {
                Err(RadioError::Gateway(format!("keine Verbindung zu {first}")))
            }
            r => r,
        };
        match reached {
            Ok(()) => {
                if gateway {
                    // Schon Empfangenes (Rest nach der Knotenmeldung, frühe
                    // Daten) gehört dem rohen Empfang.
                    let mut t = std::mem::take(&mut link.pending);
                    t.push_str(&link.dec.flush());
                    link.raw_pending = text_to_raw(&t);
                }
                Ok((link, id))
            }
            Err(e) => {
                link.close();
                Err(e)
            }
        }
    }

    /// Roher Empfang (Betriebsart Gateway): die Info-Bytes der I-Frames
    /// unverändert, zuerst Rest vom Aufbau; `None` nach `wait` ohne Daten.
    pub fn recv_raw(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, RadioError> {
        if !self.raw_pending.is_empty() {
            return Ok(Some(std::mem::take(&mut self.raw_pending)));
        }
        if self.reset {
            return Err(RadioError::Disconnected("Verbindung neu aufgebaut".into()));
        }
        if self.closed {
            return Err(RadioError::Disconnected("Gegenstelle hat getrennt".into()));
        }
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.next_event(left)? {
                Some(Event::SessionRaw { id, data }) if id == self.id && !data.is_empty() => {
                    self.received += data.len() as u64;
                    return Ok(Some(data));
                }
                Some(Event::Delivered { id, send }) if id == self.id => {
                    // Sende-Ids steigen; bestätigt ist alles bis `send`.
                    if self.unconfirmed.is_some_and(|u| send >= u) {
                        self.unconfirmed = None;
                    }
                }
                Some(Event::SessionReset { id }) if id == self.id => {
                    // Nach dem Neuaufbau können Daten fehlen oder doppelt sein
                    // (`Event::SessionReset`): B2F ist nicht mehr verlässlich.
                    // Der Abgleich scheitert und wird später wiederholt – wie
                    // `xfer_closed` bei Dateiübertragungen.
                    // `closed` bleibt aus: `close()` trennt die Sitzung noch.
                    self.unconfirmed = None;
                    self.reset = true;
                    return Err(RadioError::Disconnected("Verbindung neu aufgebaut".into()));
                }
                Some(Event::SessionState {
                    id,
                    state: LinkState::Disconnected,
                    ..
                }) if id == self.id => {
                    self.closed = true;
                    return Err(RadioError::Disconnected("Gegenstelle hat getrennt".into()));
                }
                Some(_) => {}
                None => return Ok(None),
            }
            if Instant::now() >= end {
                return Ok(None);
            }
        }
    }

    /// Ist Gesendetes noch nicht von der Gegenstelle bestätigt (Betriebsart
    /// Gateway)? Solange es auf der Funkstrecke unterwegs ist, wartet die
    /// Gegenstelle selbst noch darauf – keine Zeit für eine Antwortfrist.
    /// Aktualisiert sich beim Empfang über [`EngineLink::recv_raw`].
    pub fn tx_outstanding(&self) -> bool {
        self.unconfirmed.is_some()
    }

    /// Wie `close`, aber ohne noch wartende Daten zu Ende zu senden (Abbruch
    /// von Hand): Das erste Trennen wartet in der Engine bis 30 s auf die
    /// Bestätigung, ein zweites trennt sofort mit einem DISC.
    pub fn close_now(&mut self) {
        if !self.closed && self.tx_outstanding() {
            let _ = self
                .engine
                .command(Command::Disconnect { session: self.id });
        }
        BoxLink::close(self);
    }

    /// L2-Aufbau, dann die Knotenschritte (gemeinsamer [`PathStepper`]).
    fn establish(
        &mut self,
        route: &RadioRoute,
        first: &str,
        abort: &AtomicBool,
    ) -> Result<(), RadioError> {
        self.wait_connected(first, abort)?;
        let t0 = Instant::now();
        let ms = || t0.elapsed().as_millis() as u64;
        let mut st = PathStepper::new(route.clone());
        let mut act = st.link_up(ms());
        loop {
            if let Some(a) = act.take() {
                match a {
                    StepAction::Send(line) => {
                        // Begrüßung und Prompt des Knotens verwerfen.
                        self.pending.clear();
                        self.send_line(&line)?;
                    }
                    StepAction::Reached { rest } => {
                        // Rest (Anmeldeabfrage, Login-Block) gehört `recv`;
                        // ohne Knoten bleibt die Begrüßung vor dem Aufbau.
                        self.pending.push_str(&rest);
                        return Ok(());
                    }
                    StepAction::Failed(e) => return Err(RadioError::Route(e.text())),
                }
                continue;
            }
            if abort.load(Ordering::Relaxed) {
                return Err(RadioError::Aborted);
            }
            act = st.poll(ms());
            if act.is_some() {
                continue;
            }
            let wait = st
                .deadline()
                .map_or(ABORT_SLICE, |d| {
                    Duration::from_millis(d.saturating_sub(ms())).min(ABORT_SLICE)
                })
                .max(POLL);
            match self.raw_text(wait) {
                Ok(Some(t)) => act = st.on_text(&t, ms()),
                Ok(None) => {}
                Err(RadioError::Disconnected(why)) => match st.disconnected() {
                    Some(a) => act = Some(a),
                    None => return Err(RadioError::Disconnected(why)),
                },
                Err(e) => return Err(e),
            }
        }
    }

    /// Wartet auf den L2-Aufbau (ohne eigene Frist: die Engine wiederholt
    /// SABM selbst und meldet getrennt, wenn sie aufgibt).
    fn wait_connected(&mut self, first: &str, abort: &AtomicBool) -> Result<(), RadioError> {
        loop {
            if abort.load(Ordering::Relaxed) {
                return Err(RadioError::Aborted);
            }
            match self.next_event(ABORT_SLICE)? {
                Some(Event::SessionState { id, state, .. }) if id == self.id => match state {
                    LinkState::Connected | LinkState::TimerRecovery => return Ok(()),
                    LinkState::Disconnected => {
                        self.closed = true;
                        return Err(RadioError::Disconnected(format!("{first} nicht erreicht")));
                    }
                    _ => {}
                },
                Some(Event::SessionRaw { id, data }) if id == self.id => {
                    self.received += data.len() as u64;
                    // Begrüßung vor dem Aufbau-Ereignis: beim Ziel behalten.
                    let t = self.dec.push(&data);
                    self.pending.push_str(&t);
                }
                _ => {}
            }
        }
    }

    /// Nächstes Ereignis (höchstens `wait` warten).
    fn next_event(&mut self, wait: Duration) -> Result<Option<Event>, RadioError> {
        let end = Instant::now() + wait;
        loop {
            match self.rx.try_recv() {
                Ok(e) => return Ok(Some(e)),
                Err(TryRecvError::Lagged(_)) => {
                    return Err(RadioError::Io("Ereignisse verloren".into()))
                }
                Err(TryRecvError::Closed) => {
                    self.closed = true;
                    return Err(RadioError::Disconnected("Engine beendet".into()));
                }
                Err(TryRecvError::Empty) => {
                    let now = Instant::now();
                    if now >= end {
                        return Ok(None);
                    }
                    std::thread::sleep(POLL.min(end - now));
                }
            }
        }
    }

    /// Empfangener Text der Sitzung (zuerst Aufgehobenes), `None` nach
    /// `wait` ohne Daten.
    fn raw_text(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
        if !self.pending.is_empty() {
            return Ok(Some(std::mem::take(&mut self.pending)));
        }
        if self.closed {
            return Err(RadioError::Disconnected("Box hat getrennt".into()));
        }
        let end = Instant::now() + wait;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.next_event(left)? {
                Some(Event::SessionRaw { id, data }) if id == self.id => {
                    self.received += data.len() as u64;
                    if self.in_transfer {
                        // Blöcke: nur das Ende behalten; leere Lieferung
                        // zählt für den Dialog als Lebenszeichen.
                        self.tail.extend_from_slice(&data);
                        let cut = self.tail.len().saturating_sub(BINARY_TAIL);
                        self.tail.drain(..cut);
                        return Ok(Some(String::new()));
                    }
                    let t = self.dec.push(&data);
                    if !t.is_empty() {
                        return Ok(Some(t));
                    }
                }
                Some(Event::Transfer { id, transfer }) if id == self.id => {
                    let end = matches!(
                        transfer.state,
                        TransferState::Done | TransferState::Failed | TransferState::Aborted
                    );
                    self.transfer = Some(transfer);
                    if !end {
                        if !self.in_transfer {
                            self.in_transfer = true;
                            self.tail.clear();
                        }
                        return Ok(Some(String::new()));
                    }
                    if self.in_transfer {
                        // Ende: Text nach dem letzten Zeilenende der Rohdaten
                        // (der Prompt, falls er im letzten Frame stand).
                        self.in_transfer = false;
                        let tail = std::mem::take(&mut self.tail);
                        let from = tail
                            .iter()
                            .rposition(|&b| b == b'\r' || b == b'\n')
                            .map_or(0, |i| i + 1);
                        let t = self.dec.push(&tail[from..]);
                        return Ok(Some(format!("\n{t}")));
                    }
                    return Ok(Some(String::new()));
                }
                Some(Event::SessionState {
                    id,
                    state: LinkState::Disconnected,
                    ..
                }) if id == self.id => {
                    self.closed = true;
                    let t = self.dec.flush();
                    if !t.is_empty() {
                        return Ok(Some(t));
                    }
                    return Err(RadioError::Disconnected("Box hat getrennt".into()));
                }
                Some(_) => {}
                // Eine angefangene UTF-8-Folge wartet auf ihr nächstes
                // Stück (Funk: Sekunden zwischen Frames möglich).
                None => return Ok(None),
            }
            if Instant::now() >= end {
                return Ok(None);
            }
        }
    }

    fn send_bytes(&mut self, data: Vec<u8>) -> Result<(), RadioError> {
        if self.closed {
            return Err(RadioError::Disconnected("Box hat getrennt".into()));
        }
        let n = data.len() as u64;
        let reply = self
            .engine
            .command(Command::SendRaw {
                session: self.id,
                data,
            })
            .map_err(RadioError::Io)?;
        if let CommandReply::Sent(send) = reply {
            self.unconfirmed = Some(send);
        }
        self.sent += n;
        Ok(())
    }
}

impl BoxLink for EngineLink {
    fn send_line(&mut self, line: &str) -> Result<(), RadioError> {
        let mut data = encode_text(line, self.charset);
        data.push(b'\r');
        self.send_bytes(data)
    }

    fn send_raw(&mut self, data: &[u8]) -> Result<(), RadioError> {
        self.send_bytes(data.to_vec())
    }

    fn recv(&mut self, wait: Duration) -> Result<Option<String>, RadioError> {
        self.raw_text(wait)
    }

    /// Trennt und wartet höchstens 10 s (Modemport: 35 s) auf das Ende;
    /// wiederholbar.
    fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        if self
            .engine
            .command(Command::Disconnect { session: self.id })
            .is_err()
        {
            return;
        }
        let end = Instant::now() + self.close_timeout;
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match self.next_event(left) {
                Ok(Some(Event::SessionState {
                    id,
                    state: LinkState::Disconnected,
                    ..
                })) if id == self.id => return,
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return,
            }
        }
    }

    fn bytes(&self) -> (u64, u64) {
        (self.sent, self.received)
    }

    fn charset(&self) -> MailCharset {
        self.charset
    }

    fn set_binary(&mut self, on: bool) -> Result<(), RadioError> {
        self.engine
            .command(Command::AutomationDidadit {
                session: self.id,
                on,
            })
            .map_err(RadioError::Io)?;
        self.binary = on;
        if on {
            self.transfer = None;
            self.in_transfer = false;
            self.tail.clear();
        }
        Ok(())
    }

    fn transfer(&self) -> Option<TransferInfo> {
        self.transfer.clone()
    }

    fn abort_transfer(&mut self) {
        let _ = self.engine.command(Command::AbortTransfer {
            session: self.id,
            direction: None,
        });
    }

    fn send_file(&mut self, path: &std::path::Path) -> Result<(), RadioError> {
        self.transfer = None;
        self.in_transfer = false;
        self.tail.clear();
        self.engine
            .command(Command::SendFile {
                session: self.id,
                path: path.to_path_buf(),
                compression: crate::TxCompression::None,
                protocol: crate::TransferProtocol::Didadit,
            })
            .map_err(RadioError::Io)?;
        Ok(())
    }
}

impl Drop for EngineLink {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.engine.post(Command::Disconnect { session: self.id });
        }
    }
}

/// Legt jeden Knoten des Wegs (ohne V-Digis) als Kontakt Typ Digi an, wenn
/// es ihn noch nicht gibt (siehe [`ensure_node_contacts`]); liefert die
/// Hinweise auf Kontakte anderen Typs als Text.
pub fn ensure_route_contacts(store: &Store, route: &RadioRoute) -> Result<Vec<String>, String> {
    Ok(ensure_node_contacts(store, route)?
        .iter()
        .map(|n| n.text())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_keeps_split_utf8_and_falls_back() {
        let mut d = ChunkDecoder::new(MailCharset::Latin1);
        // „ä“ als UTF-8 über zwei Stücke.
        assert_eq!(d.push(b"a\xC3"), "a");
        assert_eq!(d.push(b"\xA4\r"), "ä\n");
        // Latin-1: einzelnes hohes Byte.
        assert_eq!(d.push(b"\xE4x\r\n"), "äx\n");
        // Hohes Byte am Stückende ohne Fortsetzung.
        assert_eq!(d.push(b"y\xE4"), "y");
        assert_eq!(d.flush(), "ä");
        let mut d = ChunkDecoder::new(MailCharset::Cp437);
        assert_eq!(d.push(b"\x84!"), "ä!");
        let mut d = ChunkDecoder::new(MailCharset::Utf8);
        assert_eq!(d.push(b"\xFF\r"), "\u{ff}\n");
    }

    /// Leitung im Gateway-Betrieb mit eigenem Ereigniskanal und Test-Zugang
    /// statt Engine (`unconfirmed` ersetzt ein `send_bytes`); die Kommandos
    /// an die Engine kommen im zweiten Kanal an.
    #[allow(clippy::type_complexity)]
    fn raw_link() -> (
        EngineLink,
        tokio::sync::broadcast::Sender<Event>,
        std::sync::mpsc::Receiver<Command>,
    ) {
        let (tx, rx) = tokio::sync::broadcast::channel(16);
        // Der Engine-Thread des Test-Zugangs endet, wenn `link` freigegeben ist.
        let (engine, cmds) = crate::engine::test_handle();
        let link = EngineLink {
            engine,
            rx,
            id: SessionId(7),
            charset: MailCharset::Latin1,
            dec: ChunkDecoder::new(MailCharset::Latin1),
            pending: String::new(),
            closed: false,
            close_timeout: CLOSE_TIMEOUT,
            reset: false,
            sent: 0,
            received: 0,
            binary: false,
            transfer: None,
            in_transfer: false,
            tail: Vec::new(),
            raw_pending: Vec::new(),
            unconfirmed: Some(1),
        };
        (link, tx, cmds)
    }

    #[test]
    fn gateway_reset_fails_sync() {
        let (mut link, tx, cmds) = raw_link();
        // Reset einer fremden Sitzung betrifft uns nicht.
        tx.send(Event::SessionReset { id: SessionId(8) }).unwrap();
        assert_eq!(link.recv_raw(Duration::from_millis(20)).unwrap(), None);
        assert!(!link.closed);
        // Reset der eigenen Sitzung: Abgleich scheitert, Leitung ist zu.
        tx.send(Event::SessionReset { id: SessionId(7) }).unwrap();
        let err = link.recv_raw(Duration::from_millis(200)).unwrap_err();
        assert!(
            matches!(&err, RadioError::Disconnected(m) if m == "Verbindung neu aufgebaut"),
            "{err:?}"
        );
        let again = link.recv_raw(Duration::from_millis(20)).unwrap_err();
        assert!(matches!(again, RadioError::Disconnected(_)), "{again:?}");
        // Die Sitzung steht noch: Schließen trennt sie.
        assert!(cmds.try_recv().is_err());
        BoxLink::close(&mut link);
        let c = cmds.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(c, Command::Disconnect { session } if session == SessionId(7)),
            "{c:?}"
        );
    }

    /// Nach „Abbrechen“ geht der Rest eines großen Blocks nicht mehr hinaus:
    /// Das zweite Trennen wirkt in der Engine sofort (ein DISC).
    #[test]
    fn abort_skips_waiting_for_unsent_data() {
        let disc =
            |c: &Command| matches!(c, Command::Disconnect { session } if *session == SessionId(7));
        let gone = Event::SessionState {
            id: SessionId(7),
            state: LinkState::Disconnected,
            reason: None,
        };
        // Noch Daten unterwegs: zweimal trennen.
        let (mut link, tx, cmds) = raw_link();
        tx.send(gone.clone()).unwrap();
        link.close_now();
        drop(link);
        let got: Vec<Command> = cmds.iter().collect();
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got.iter().all(disc), "{got:?}");
        // Alles bestätigt: normales Trennen, das auf die Antwort wartet.
        let (mut link, tx, cmds) = raw_link();
        tx.send(gone).unwrap();
        link.unconfirmed = None;
        link.close_now();
        drop(link);
        let got: Vec<Command> = cmds.iter().collect();
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(got.iter().all(disc), "{got:?}");
    }
}
