//! 7plus-Abzweig im rohen Empfangstext (vor Zeichensatz-Umwandlung und
//! //COMP-Erkennung): Zeilen, die mit `" go_7+. "` beginnen, werden bis zum
//! Zeilenende zurückgehalten; erst eine geprüfte Startzeile (Mini-CRC)
//! beginnt einen Teil. Ab da bis einschließlich der Stopzeile erscheint
//! nichts im Terminal, die Rohbytes (auch 0x80..0xFC) gehen unverändert an
//! den Sammler. Zeilenende CR, LF oder CRLF; Teilung an beliebiger Stelle.
//! Eine Zeile, die sicher kein 7plus ist (Länge ≠ 69, Leerzeichen bzw.
//! Nicht-Codezeichen in einer Codezeile, z. B. der Prompt der Box), beendet
//! den Teil (verworfen, „unvollständig“) bzw. das Verschlucken; sie und
//! alles danach ist wieder Text – eine laufende Verbindung wird nie gestört.

use crate::engine::state::Engine;
use crate::engine::xfer::{TransferDirection, TransferInfo, TransferProtocol, TransferState};
use crate::engine::{Event, SessionId};
use crate::transfer::sevenplus::{self, PartHeader};
use crate::transfer::sevenplus_set::{Collector, SevenPlusInfo};

/// Startmuster am Zeilenanfang.
const GO: &[u8] = b" go_7+. ";
/// Stopzeile.
const STOP: &[u8] = b" stop_7+.";
/// Höchstgröße eines Teils (512 Zeilen à 71 Byte passen gut hinein).
const MAX_PART_BYTES: usize = 64 * 1024;
/// Länger zurückgehaltene Zeilen sind keine Startzeile (69 Zeichen).
const MAX_HELD: usize = 256;
/// Meldung für verworfene, zu große Teile.
const MSG_TOO_BIG: &str = "Teil zu groß";
/// Meldung für Teile, die durch fremden Text unterbrochen wurden.
const MSG_INCOMPLETE: &str = "Teil unvollständig (Text dazwischen)";

#[derive(Default, PartialEq, Eq)]
enum Mode {
    /// Normaler Text.
    #[default]
    Text,
    /// Zeilenanfang passt (bisher) zu `" go_7+. "`: bis zum Zeilenende
    /// zurückgehalten (`line`).
    Held,
    /// Innerhalb eines Teils (`part`).
    Part,
    /// Zu großer Teil: bis einschließlich Stopzeile verschlucken.
    Swallow,
}

/// Fortschritt eines Teils für die Übertragungsanzeige: beim Beginn,
/// höchstens einmal je `feed` mit neuen Codezeilen, am Ende (fertig bzw.
/// verworfen mit Grund).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::engine) struct Bar {
    pub header: PartHeader,
    /// Empfangene Codezeilen (je 62 Byte Nutzdaten).
    pub lines: u32,
    pub state: TransferState,
    pub message: Option<String>,
}

/// Bytes je 7plus-Codezeile.
const LINE_BYTES: u64 = 62;

impl Bar {
    /// Nutzdaten dieses Teils in Byte (letzter Teil: nur der Rest der Datei).
    fn size(&self) -> u64 {
        let h = &self.header;
        let lines = u64::from(h.chars_hex / 64);
        let offset = u64::from(h.part.saturating_sub(1)) * u64::from(h.lines_hex) * LINE_BYTES;
        let rest = h.size.saturating_sub(offset);
        match (lines * LINE_BYTES).min(rest) {
            0 => lines * LINE_BYTES,
            n => n,
        }
    }

    /// Stand für `Event::Transfer`.
    pub fn info(&self) -> TransferInfo {
        let size = self.size();
        let done = if self.state == TransferState::Done {
            size
        } else {
            (u64::from(self.lines) * LINE_BYTES).min(size)
        };
        let h = &self.header;
        TransferInfo {
            protocol: TransferProtocol::SevenPlus,
            direction: TransferDirection::Rx,
            name: format!("{} ({}/{})", h.name83, h.part, h.parts),
            path: String::new(),
            size,
            done,
            state: self.state,
            crc_ok: None,
            message: self.message.clone(),
            resumable: false,
            incomplete: None,
        }
    }
}

/// Ergebnis von `Tap7::feed`.
#[derive(Default)]
pub(in crate::engine) struct TapOut {
    /// Text fürs Terminal (Rohbytes, in Reihenfolge).
    pub pass: Vec<u8>,
    /// Fertige Teile (Startzeile bis Stopzeile samt deren Zeilenende).
    pub parts: Vec<Vec<u8>>,
    /// Bytes wurden einem Teil zugeschlagen (nicht im Terminal).
    pub hidden: bool,
    /// Verworfene Teile (z. B. „Teil zu groß“) als Fehlerstand.
    pub dropped: Vec<SevenPlusInfo>,
    /// Mindestens ein Teil hat begonnen (geprüfte Startzeile).
    pub started: bool,
    /// Fortschritt der Teile in Reihenfolge (Übertragungsanzeige).
    pub bars: Vec<Bar>,
}

#[derive(Default)]
pub(in crate::engine) struct Tap7 {
    mode: Mode,
    /// Nicht am Zeilenanfang (Text).
    mid_line: bool,
    /// Zeilenende war CR: ein folgendes LF gehört noch zum Teilende.
    skip_lf: bool,
    /// Aktuelle Zeile (Held, Part, Swallow), ohne Zeilenende.
    line: Vec<u8>,
    /// Bytes des laufenden Teils.
    part: Vec<u8>,
    /// Kopf des laufenden Teils.
    header: Option<PartHeader>,
    /// Empfangene Codezeilen des laufenden Teils.
    code_lines: u32,
    /// Zuletzt als Fortschritt gemeldete Codezeilen.
    reported: u32,
}

fn is_eol(b: u8) -> bool {
    b == b'\r' || b == b'\n'
}

/// Länge jeder 7plus-Zeile (Start, Langname, Code, Stop) ohne Zeilenende.
const LINE_CHARS: usize = 69;
/// Längste noch geduldete Zeile im Teil (angehängter Leerraum).
const MAX_LINE: usize = LINE_CHARS + 3;

/// Die (unvollständige) Zeile im Teil ist sicher keine 7plus-Zeile: zu
/// lang, Start-/Stopmuster verletzt oder in einer Codezeile ein Zeichen
/// außerhalb des Codes (z. B. Leerzeichen eines Prompts). Wird Byte für
/// Byte geprüft, daher genügt der Blick aufs letzte Zeichen.
fn foreign_prefix(line: &[u8]) -> bool {
    let n = line.len();
    if n > MAX_LINE {
        return true;
    }
    match line[0] {
        b' ' => {
            let g = n.min(GO.len());
            let s = n.min(STOP.len());
            line[..g] != GO[..g] && line[..s] != STOP[..s]
        }
        // Langnamenzeile: der Name darf alles enthalten.
        b'/' => false,
        _ => {
            let last = line[n - 1];
            if n <= LINE_CHARS {
                !sevenplus::is_code_char(last)
            } else {
                last != b' ' && last != b'\t'
            }
        }
    }
}

/// Ganze Zeile hat die Länge einer 7plus-Zeile (Leerraum am Ende geduldet).
fn line_len_ok(line: &[u8]) -> bool {
    line.trim_ascii_end().len() == LINE_CHARS
}

/// Fehlerstand eines verworfenen Teils.
fn dropped_info(h: Option<&PartHeader>, msg: &str) -> SevenPlusInfo {
    SevenPlusInfo {
        name: h.map(|h| h.name83.clone()).unwrap_or_default(),
        part: h.map_or(0, |h| h.part),
        parts: h.map_or(0, |h| h.parts),
        have: 0,
        complete: false,
        path: None,
        message: Some(msg.into()),
    }
}

impl Tap7 {
    /// Nichts angefangen und nichts zurückgehalten.
    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Text
    }

    /// Ein Teil läuft (Bytes werden nicht ins Terminal gegeben).
    pub fn in_part(&self) -> bool {
        matches!(self.mode, Mode::Part | Mode::Swallow)
    }

    /// Verbindungsende: angefangene Teile verwerfen. Liefert eine
    /// zurückgehaltene, noch nicht geprüfte Zeile (bleibt Text).
    pub fn reset(&mut self) -> Vec<u8> {
        let held = if self.mode == Mode::Held {
            std::mem::take(&mut self.line)
        } else {
            Vec::new()
        };
        *self = Tap7::default();
        held
    }

    pub fn feed(&mut self, data: &[u8]) -> TapOut {
        let mut out = TapOut::default();
        for &b in data {
            if std::mem::take(&mut self.skip_lf) && b == b'\n' {
                out.hidden = true;
                continue;
            }
            match self.mode {
                Mode::Text => self.text(b, &mut out),
                Mode::Held => self.held(b, &mut out),
                Mode::Part | Mode::Swallow => self.in_part_byte(b, &mut out),
            }
        }
        if self.mode == Mode::Part && self.code_lines > self.reported {
            self.push_bar(&mut out, TransferState::Running, None);
        }
        out
    }

    /// Fortschritt des laufenden Teils melden.
    fn push_bar(&mut self, out: &mut TapOut, state: TransferState, message: Option<&str>) {
        if let Some(h) = &self.header {
            self.reported = self.code_lines;
            out.bars.push(Bar {
                header: h.clone(),
                lines: self.code_lines,
                state,
                message: message.map(Into::into),
            });
        }
    }

    /// Ein Teil läuft: sein Abbruchstand (für das Zurücksetzen).
    pub fn failed_bar(&self, why: &str) -> Option<Bar> {
        if self.mode != Mode::Part {
            return None;
        }
        self.header.as_ref().map(|h| Bar {
            header: h.clone(),
            lines: self.code_lines,
            state: TransferState::Failed,
            message: Some(why.into()),
        })
    }

    fn text(&mut self, b: u8, out: &mut TapOut) {
        if is_eol(b) {
            self.mid_line = false;
            out.pass.push(b);
        } else if !self.mid_line && b == GO[0] {
            self.mode = Mode::Held;
            self.line.clear();
            self.line.push(b);
        } else {
            self.mid_line = true;
            out.pass.push(b);
        }
    }

    /// Zurückgehaltene Zeile als Text ausgeben.
    fn release(&mut self, out: &mut TapOut) {
        out.pass.append(&mut self.line);
        self.mode = Mode::Text;
        self.mid_line = true;
    }

    fn held(&mut self, b: u8, out: &mut TapOut) {
        if is_eol(b) {
            match sevenplus::parse_start_line(&self.line) {
                Some(h) => {
                    self.begin_part(h, b, out);
                    out.hidden = true;
                    out.started = true;
                }
                None => {
                    self.release(out);
                    out.pass.push(b);
                    self.mid_line = false;
                }
            }
            return;
        }
        self.line.push(b);
        let n = self.line.len();
        if (n <= GO.len() && GO[..n] != self.line[..]) || n > MAX_HELD {
            self.release(out);
        }
    }

    /// Geprüfte Startzeile (in `line`) mit Zeilenende `eol` beginnt einen Teil.
    fn begin_part(&mut self, h: PartHeader, eol: u8, out: &mut TapOut) {
        self.part = std::mem::take(&mut self.line);
        self.part.push(eol);
        self.header = Some(h);
        self.mode = Mode::Part;
        self.code_lines = 0;
        self.push_bar(out, TransferState::Running, None);
    }

    fn in_part_byte(&mut self, b: u8, out: &mut TapOut) {
        let swallow = self.mode == Mode::Swallow;
        if !is_eol(b) {
            self.line.push(b);
            if foreign_prefix(&self.line) {
                // Kein 7plus mehr (z. B. Prompt der Box): Teil endet, die
                // Zeile ist schon Text.
                self.interrupt(out);
                out.pass.append(&mut self.line);
                self.mid_line = true;
                return;
            }
            out.hidden = true;
            if !swallow {
                self.part.push(b);
                if self.part.len() > MAX_PART_BYTES {
                    self.drop_part(out);
                }
            }
            return;
        }
        let line = std::mem::take(&mut self.line);
        if line.starts_with(STOP) {
            out.hidden = true;
            if !swallow {
                self.part.push(b);
                out.parts.push(std::mem::take(&mut self.part));
                self.push_bar(out, TransferState::Done, None);
            }
            self.end_part(b);
            return;
        }
        if line.starts_with(GO) {
            // Neue Startzeile ohne Stopzeile davor: alter Teil endet davor
            // (wie `find_parts`, der Sammler prüft die Zeilen).
            if let Some(h) = sevenplus::parse_start_line(&line) {
                out.hidden = true;
                if !swallow {
                    let keep = self.part.len() - line.len();
                    self.part.truncate(keep);
                    out.parts.push(std::mem::take(&mut self.part));
                    self.push_bar(out, TransferState::Done, None);
                }
                self.line = line;
                self.begin_part(h, b, out);
                out.started = true;
                return;
            }
        }
        if line.is_empty() || line_len_ok(&line) {
            out.hidden = true;
            if !swallow {
                self.part.push(b);
                // Codezeile (nicht die Langnamenzeile von Teil 1).
                if line.first().is_some_and(|&c| c != b'/') {
                    self.code_lines += 1;
                }
            }
            return;
        }
        // Ganze Zeile, aber keine 7plus-Zeile: ab hier wieder Text.
        self.interrupt(out);
        out.pass.extend_from_slice(&line);
        out.pass.push(b);
        self.mid_line = false;
    }

    /// Fremder Text im Teil: laufender Teil gilt als unvollständig
    /// (verworfen), beim Verschlucken endet nur das Verschlucken.
    fn interrupt(&mut self, out: &mut TapOut) {
        if self.mode == Mode::Part {
            out.dropped
                .push(dropped_info(self.header.as_ref(), MSG_INCOMPLETE));
            self.push_bar(out, TransferState::Failed, Some(MSG_INCOMPLETE));
        }
        self.mode = Mode::Text;
        self.part = Vec::new();
        self.header = None;
    }

    fn end_part(&mut self, eol: u8) {
        self.mode = Mode::Text;
        self.mid_line = false;
        self.skip_lf = eol == b'\r';
        self.part.clear();
        self.header = None;
    }

    /// Teil zu groß: verwerfen, Rest bis zur Stopzeile verschlucken.
    fn drop_part(&mut self, out: &mut TapOut) {
        self.push_bar(out, TransferState::Failed, Some(MSG_TOO_BIG));
        let h = self.header.take();
        out.dropped.push(dropped_info(h.as_ref(), MSG_TOO_BIG));
        self.part = Vec::new();
        self.mode = Mode::Swallow;
    }
}

impl Engine {
    /// Ergebnis des Abzweigs nach der Textausgabe: Hinweis beim Beginn eines
    /// Teils, fertige Teile an den Sammler, je Teil `Event::SevenPlus` und
    /// eine Debug-Zeile. Der Ordner `<download>/7plus/` entsteht erst hier.
    pub(in crate::engine) fn sevenplus_out(&mut self, id: SessionId, out: TapOut) {
        let Some(port) = self.sessions.get(&id).map(|s| s.port) else {
            return;
        };
        if out.started {
            self.debug(port, "7plus-Teil erkannt – erscheint nicht im Terminal");
        }
        for bar in &out.bars {
            self.emit(Event::Transfer {
                id,
                transfer: bar.info(),
            });
        }
        let mut infos = out.dropped;
        if !out.parts.is_empty() {
            let c = Collector::new(&self.settings.transfer.effective_download_dir());
            for raw in &out.parts {
                infos.push(c.add(raw).unwrap_or_else(|e| SevenPlusInfo::error(raw, e)));
            }
        }
        for info in infos {
            let why = info
                .message
                .as_deref()
                .map(|m| format!(" – {m}"))
                .unwrap_or_default();
            let line = if info.complete {
                format!(
                    "7plus: {} zusammengesetzt: {}{why}",
                    info.name,
                    info.path.as_deref().unwrap_or_default()
                )
            } else if info.have == 0 {
                format!(
                    "7plus: {} Teil {}/{} verworfen{why}",
                    info.name, info.part, info.parts
                )
            } else {
                format!(
                    "7plus: {} Teil {}/{} abgelegt ({} von {}){why}",
                    info.name, info.part, info.parts, info.have, info.parts
                )
            };
            self.debug(port, line);
            self.emit(Event::SevenPlus { id, info });
        }
    }

    /// Alle Sitzungen zurücksetzen (z. B. Empfang ausgeschaltet).
    pub(in crate::engine) fn tap7_reset_all(&mut self, why: &str) {
        let ids: Vec<SessionId> = self.sessions.keys().copied().collect();
        for id in ids {
            self.tap7_reset(id, why);
        }
    }

    /// Verbindungsende bzw. neu aufgebaut: angefangenen 7plus-Teil
    /// verwerfen; eine noch ungeprüft zurückgehaltene Zeile bleibt Text.
    pub(in crate::engine) fn tap7_reset(&mut self, id: SessionId, why: &str) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let port = s.port;
        let busy = s.tap7.in_part();
        let bar = s.tap7.failed_bar(&format!("Teil verworfen ({why})"));
        let held = s.tap7.reset();
        if busy {
            self.debug(port, format!("7plus: angefangener Teil verworfen ({why})"));
        }
        if let Some(bar) = bar {
            self.emit(Event::Transfer {
                id,
                transfer: bar.info(),
            });
        }
        if !held.is_empty() {
            self.flush_text(id, &held);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALLO: &[u8] = include_bytes!("../../../tests/fixtures/7plus/hallo.7pl");
    const BYTE256: &[u8] = include_bytes!("../../../tests/fixtures/7plus/byte256.7pl");
    const MULTI1: &[u8] = include_bytes!("../../../tests/fixtures/7plus/multi.p01");
    const MULTI2: &[u8] = include_bytes!("../../../tests/fixtures/7plus/multi.p02");

    fn cat(v: &[&[u8]]) -> Vec<u8> {
        v.concat()
    }

    /// Alle Ausgaben mehrerer `feed`-Aufrufe zusammen.
    fn feed_all(t: &mut Tap7, chunks: &[&[u8]]) -> (Vec<u8>, Vec<Vec<u8>>, bool) {
        let mut pass = Vec::new();
        let mut parts = Vec::new();
        let mut hidden = false;
        for c in chunks {
            let o = t.feed(c);
            pass.extend_from_slice(&o.pass);
            parts.extend(o.parts);
            hidden |= o.hidden;
        }
        (pass, parts, hidden)
    }

    fn crlf(b: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        for &c in b {
            if c == b'\n' {
                v.extend_from_slice(b"\r\n");
            } else {
                v.push(c);
            }
        }
        v
    }

    #[test]
    fn plain_text_passes_unchanged() {
        let mut t = Tap7::default();
        let text = b"Hallo Welt\r go_text\r\n  go_7+. x\rmitten go_7+. 001\rEnde";
        let o = t.feed(text);
        assert_eq!(o.pass, text);
        assert!(o.parts.is_empty() && !o.hidden && o.dropped.is_empty());
    }

    #[test]
    fn part_in_one_chunk() {
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[b"Text davor\r", HALLO, b"Text danach\r"]));
        assert_eq!(o.pass, b"Text davor\rText danach\r");
        assert_eq!(o.parts.len(), 1);
        assert_eq!(o.parts[0], HALLO);
        assert!(o.hidden);
    }

    #[test]
    fn split_at_every_byte_position_equal() {
        for input in [
            cat(&[b"vor\r", HALLO, b"nach\r"]),
            crlf(&cat(&[b"vor\n", MULTI1, b"mitte\n", MULTI2, b"nach"])),
        ] {
            let whole = feed_all(&mut Tap7::default(), &[&input]);
            assert!(!whole.1.is_empty());
            for k in 1..input.len() {
                let split = feed_all(&mut Tap7::default(), &[&input[..k], &input[k..]]);
                assert_eq!(split, whole, "Teilung bei {k}");
            }
            // Byteweise.
            let bytes: Vec<&[u8]> = input.chunks(1).collect();
            assert_eq!(feed_all(&mut Tap7::default(), &bytes), whole);
        }
    }

    #[test]
    fn crlf_part_hides_trailing_lf() {
        let input = crlf(&cat(&[b"vor\n", MULTI1, b"nach\n"]));
        let (pass, parts, _) = feed_all(&mut Tap7::default(), &[&input]);
        assert_eq!(pass, b"vor\r\nnach\r\n");
        assert_eq!(parts.len(), 1);
        assert!(parts[0].ends_with(b"\r"));
        assert_eq!(parts[0], crlf(MULTI1)[..crlf(MULTI1).len() - 1]);
    }

    #[test]
    fn bytes_above_0x80_intact() {
        let mut t = Tap7::default();
        let text: &[u8] = b"Gr\xfc\xdfe \xb0\xb1\xb2 \xfc\x80\r";
        let o = t.feed(&cat(&[text, BYTE256, text]));
        assert_eq!(o.pass, cat(&[text, text]));
        assert_eq!(o.parts, vec![BYTE256.to_vec()]);
        assert!(BYTE256.iter().any(|&b| b >= 0x80));
    }

    #[test]
    fn invalid_header_stays_text() {
        let mut raw = HALLO.to_vec();
        raw[66] = if raw[66] == 0x21 { 0x22 } else { 0x21 };
        let input = cat(&[b"vor\r", &raw, b"nach\r"]);
        let o = Tap7::default().feed(&input);
        assert_eq!(o.pass, input);
        assert!(o.parts.is_empty() && !o.hidden);
    }

    #[test]
    fn go_prefix_in_normal_text_released_at_line_end() {
        let mut t = Tap7::default();
        let o = t.feed(b"a\r go_7+. hal");
        assert_eq!(o.pass, b"a\r");
        let o = t.feed(b"lo\rweiter");
        assert_eq!(o.pass, b" go_7+. hallo\rweiter");
        assert!(o.parts.is_empty() && !o.hidden);
        // Präfix-Rest am Chunk-Ende, dann Abweichung: sofort Text.
        let mut t = Tap7::default();
        assert_eq!(t.feed(b" go_").pass, b"");
        assert_eq!(t.feed(b"x").pass, b" go_x");
    }

    #[test]
    fn part_over_64k_dropped() {
        let lines: Vec<&[u8]> = HALLO.split(|&c| c == b'\n').collect();
        let (start, data, stop) = (lines[0], lines[2], lines[3]);
        let mut input = b"vor\r".to_vec();
        input.extend_from_slice(start);
        input.push(b'\r');
        while input.len() < MAX_PART_BYTES + 1000 {
            input.extend_from_slice(data);
            input.push(b'\r');
        }
        input.extend_from_slice(stop);
        input.extend_from_slice(b"\rnach\r");
        let mut t = Tap7::default();
        let o = t.feed(&input);
        assert_eq!(o.pass, b"vor\rnach\r");
        assert!(o.parts.is_empty());
        assert!(o.hidden);
        assert_eq!(o.dropped.len(), 1);
        assert_eq!(o.dropped[0].message.as_deref(), Some(MSG_TOO_BIG));
        assert_eq!(o.dropped[0].name, "HALLO.TXT");
        // Danach wieder erkannt.
        let o = t.feed(HALLO);
        assert_eq!(o.parts, vec![HALLO.to_vec()]);
    }

    #[test]
    fn two_parts_in_stream() {
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[b"vor\r", MULTI1, b"mitte\r", MULTI2, b"ende\r"]));
        assert_eq!(o.pass, b"vor\rmitte\rende\r");
        assert_eq!(o.parts, vec![MULTI1.to_vec(), MULTI2.to_vec()]);
    }

    #[test]
    fn start_without_stop_ends_at_next_start() {
        let p1_no_stop = &MULTI1[..MULTI1.len() - 70];
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[p1_no_stop, MULTI2, b"ende\r"]));
        assert_eq!(o.pass, b"ende\r");
        assert_eq!(o.parts, vec![p1_no_stop.to_vec(), MULTI2.to_vec()]);
    }

    #[test]
    fn reset_drops_partial() {
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[b"vor\r", &HALLO[..100]]));
        assert_eq!(o.pass, b"vor\r");
        assert!(t.in_part());
        assert!(t.reset().is_empty());
        assert!(!t.in_part());
        let o = t.feed(&cat(&[b"nach\r", &HALLO[100..]]));
        assert!(o.parts.is_empty());
        assert!(o.pass.starts_with(b"nach\r"));
        // Zurückgehaltene Zeile kommt beim Zurücksetzen als Text zurück.
        let mut t = Tap7::default();
        assert!(t.feed(b" go_7+. 0").pass.is_empty());
        assert_eq!(t.reset(), b" go_7+. 0");
        assert_eq!(t.feed(b"x\r").pass, b"x\r");
    }

    /// Start- und erste Datenzeile von MULTI1 (2 × 70 Bytes, LF).
    fn multi1_head() -> &'static [u8] {
        &MULTI1[..140]
    }

    #[test]
    fn part_interrupted_by_prompt_returns_to_text() {
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[b"vor\r", multi1_head(), b"OE2XZR-8 de OE2WAO>"]));
        // Leerzeichen in einer Codezeile: sofort Text (Prompt ohne Zeilenende).
        assert_eq!(o.pass, b"vor\rOE2XZR-8 de OE2WAO>");
        assert!(o.parts.is_empty());
        assert_eq!(o.dropped.len(), 1);
        assert_eq!(o.dropped[0].name, "MULTI.BIN");
        assert_eq!(o.dropped[0].message.as_deref(), Some(MSG_INCOMPLETE));
        let o = t.feed(b" dir\rweiter\r");
        assert_eq!(o.pass, b" dir\rweiter\r");
        assert!(o.dropped.is_empty() && !t.in_part());
    }

    #[test]
    fn part_interrupted_by_short_line_at_line_end() {
        // Nur Codezeichen, aber nicht 69 Zeichen lang: am Zeilenende Text.
        for eol in [&b"\r"[..], b"\n", b"\r\n"] {
            let input = cat(&[multi1_head(), b"Ende", eol, b"danach", eol]);
            let whole = Tap7::default().feed(&input);
            assert_eq!(whole.pass, cat(&[b"Ende", eol, b"danach", eol]));
            assert_eq!(whole.dropped.len(), 1);
            for k in 1..input.len() {
                let mut t = Tap7::default();
                let a = t.feed(&input[..k]);
                let b = t.feed(&input[k..]);
                assert_eq!(cat(&[&a.pass, &b.pass]), whole.pass, "Teilung bei {k}");
                assert_eq!(a.dropped.len() + b.dropped.len(), 1, "Teilung bei {k}");
            }
        }
    }

    #[test]
    fn overlong_line_in_part_returns_to_text() {
        let long = [b'x'; 100];
        let o = Tap7::default().feed(&cat(&[multi1_head(), &long, b"\rnach\r"]));
        assert_eq!(o.pass, cat(&[&long, b"\rnach\r"]));
        assert_eq!(o.dropped.len(), 1);
    }

    #[test]
    fn swallow_interrupted_by_prompt_returns_to_text() {
        let lines: Vec<&[u8]> = HALLO.split(|&c| c == b'\n').collect();
        let mut input = cat(&[lines[0], b"\r"]);
        while input.len() < MAX_PART_BYTES + 1000 {
            input.extend_from_slice(lines[2]);
            input.push(b'\r');
        }
        input.extend_from_slice(b"OE2XZR-8 de OE2WAO>");
        let mut t = Tap7::default();
        let o = t.feed(&input);
        assert_eq!(o.pass, b"OE2XZR-8 de OE2WAO>");
        assert_eq!(o.dropped.len(), 1, "nur „Teil zu groß“");
        assert_eq!(o.dropped[0].message.as_deref(), Some(MSG_TOO_BIG));
        assert!(!t.in_part());
        assert_eq!(t.feed(b"\rText\r").pass, b"\rText\r");
    }

    #[test]
    fn started_only_when_part_begins() {
        let input = crlf(HALLO);
        let mut t = Tap7::default();
        let o = t.feed(&input[..input.len() - 1]);
        assert!(o.started && o.parts.len() == 1);
        // LF des CRLF der Stopzeile im eigenen Frame: kein neuer Teil.
        let o = t.feed(b"\n");
        assert!(!o.started && o.pass.is_empty());
        let o = t.feed(b"Text\r");
        assert!(!o.started);
    }

    #[test]
    fn bars_report_start_progress_and_done() {
        let mut t = Tap7::default();
        // Startzeile + erste Codezeile von MULTI1, dann der Rest.
        let o = t.feed(multi1_head());
        let states: Vec<_> = o.bars.iter().map(|b| (b.state, b.lines)).collect();
        assert_eq!(
            states,
            vec![(TransferState::Running, 0), (TransferState::Running, 1)]
        );
        let info = o.bars[1].info();
        assert_eq!(info.protocol, TransferProtocol::SevenPlus);
        assert_eq!(info.direction, TransferDirection::Rx);
        assert_eq!(info.name, "MULTI.BIN (1/2)");
        assert!(info.size > 0 && info.done == LINE_BYTES.min(info.size));
        let o = t.feed(&MULTI1[140..]);
        let last = o.bars.last().unwrap();
        assert_eq!(last.state, TransferState::Done);
        assert_eq!(last.info().done, last.info().size);
        // Ohne neue Zeilen keine weitere Meldung.
        assert!(t.feed(b"Text\r").bars.is_empty());
    }

    #[test]
    fn bar_sizes_match_part_payload() {
        // Einteilig: Größe = Dateigröße; Teil 1 von 2: volle Zeilen.
        let o = Tap7::default().feed(HALLO);
        assert_eq!(o.bars[0].info().size, 6);
        let o = Tap7::default().feed(&cat(&[MULTI1, MULTI2]));
        let done: Vec<_> = o
            .bars
            .iter()
            .filter(|b| b.state == TransferState::Done)
            .map(|b| b.info())
            .collect();
        assert_eq!(done.len(), 2);
        let h = &o.bars[0].header;
        assert_eq!(done[0].size + done[1].size, h.size);
    }

    #[test]
    fn bar_fails_on_interruption_and_reset() {
        let mut t = Tap7::default();
        let o = t.feed(&cat(&[multi1_head(), b"OE2XZR-8 de OE2WAO>"]));
        let last = o.bars.last().unwrap();
        assert_eq!(last.state, TransferState::Failed);
        assert_eq!(last.message.as_deref(), Some(MSG_INCOMPLETE));
        let mut t = Tap7::default();
        t.feed(multi1_head());
        let bar = t.failed_bar("weg").unwrap();
        assert_eq!((bar.state, bar.lines), (TransferState::Failed, 1));
        t.reset();
        assert!(t.failed_bar("weg").is_none());
    }

    // --- In der Engine (ohne Netz) ---

    #[tokio::test(start_paused = true)]
    async fn engine_transfer_start_resets_tap() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &cat(&[b"vor\r", &HALLO[..100]]));
        assert!(t.e.sessions[&t.id].tap7.in_part());
        // YAPP-Anfrage (eigener Frame) beginnt eine Übertragung.
        t.e.rx_stream(t.id, b"\x05\x01");
        assert!(t.e.sessions[&t.id].xfer.is_some());
        assert!(!t.e.sessions[&t.id].tap7.in_part());
        let ev = t.events();
        assert!(monitor_has(&ev, "angefangener Teil verworfen"));
        // Zurückgehaltene Zeile kommt als Text vor dem Start.
        let mut t = engine(true);
        t.e.rx_stream(t.id, b" go_7+. 0");
        t.e.rx_stream(t.id, b"\x05\x01");
        assert!(t.e.sessions[&t.id].xfer.is_some());
        assert_eq!(text_of(&t.events()), " go_7+. 0");
    }

    #[tokio::test(start_paused = true)]
    async fn engine_receive_off_resets_tap() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &cat(&[b"vor\r", &HALLO[..100]]));
        t.e.settings.transfer.autobin_receive = false;
        t.e.tap7_reset_all("7plus-Empfang ausgeschaltet");
        assert!(!t.e.sessions[&t.id].tap7.in_part());
        assert!(monitor_has(&t.events(), "ausgeschaltet"));
        // Auch ohne ausdrückliches Zurücksetzen: nächster Text gibt eine
        // zurückgehaltene Zeile frei.
        let mut t = engine(true);
        t.e.rx_stream(t.id, b" go_7+. 0");
        t.e.settings.transfer.autobin_receive = false;
        t.e.rx_stream(t.id, b"x\r");
        assert_eq!(text_of(&t.events()), " go_7+. 0x\n");
    }

    #[tokio::test(start_paused = true)]
    async fn engine_no_spurious_started_debug() {
        let mut t = engine(true);
        let input = crlf(HALLO);
        t.e.rx_stream(t.id, &input[..input.len() - 1]);
        t.e.rx_stream(t.id, b"\n");
        let n = t
            .events()
            .iter()
            .filter(|e| matches!(e, Event::Monitor(m) if m.text.contains("7plus-Teil erkannt")))
            .count();
        assert_eq!(n, 1);
    }

    use super::super::testkit::{engine, text_of};

    fn infos(ev: &[Event]) -> Vec<SevenPlusInfo> {
        ev.iter()
            .filter_map(|e| match e {
                Event::SevenPlus { info, .. } => Some(info.clone()),
                _ => None,
            })
            .collect()
    }

    fn monitor_has(ev: &[Event], needle: &str) -> bool {
        ev.iter()
            .any(|e| matches!(e, Event::Monitor(m) if m.text.contains(needle)))
    }

    #[tokio::test(start_paused = true)]
    async fn engine_assembles_and_hides() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &cat(&[b"vor\r", HALLO, b"nach\r"]));
        let ev = t.events();
        assert_eq!(text_of(&ev), "vor\nnach\n");
        let i = infos(&ev);
        assert_eq!(i.len(), 1);
        assert!(i[0].complete);
        assert_eq!(
            std::fs::read(t.dir.path().join("hallo.txt")).unwrap(),
            b"Hallo\n"
        );
        assert!(monitor_has(&ev, "7plus-Teil erkannt"));
        assert!(monitor_has(&ev, "7plus: HALLO.TXT zusammengesetzt"));
        let bars: Vec<_> = ev
            .iter()
            .filter_map(|e| match e {
                Event::Transfer { transfer, .. } => Some(transfer.state),
                _ => None,
            })
            .collect();
        assert_eq!(bars.first(), Some(&TransferState::Running));
        assert_eq!(bars.last(), Some(&TransferState::Done));
    }

    #[tokio::test(start_paused = true)]
    async fn engine_close_drops_partial_part() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, &cat(&[b"vor\r", &HALLO[..100]]));
        t.e.xfer_closed(t.id, "Verbindung getrennt");
        let ev = t.events();
        assert_eq!(text_of(&ev), "vor\n");
        assert!(monitor_has(
            &ev,
            "7plus: angefangener Teil verworfen (Verbindung getrennt)"
        ));
        assert!(ev.iter().any(|e| matches!(
            e,
            Event::Transfer { transfer, .. } if transfer.state == TransferState::Failed
        )));
        // Der Rest des alten Teils ist danach nur noch Text; ein neuer Teil
        // wird wieder erkannt.
        t.e.rx_stream(t.id, &HALLO[100..]);
        t.e.rx_stream(t.id, HALLO);
        let ev = t.events();
        assert!(text_of(&ev).contains("stop_7+."));
        assert_eq!(infos(&ev).len(), 1);
        assert!(infos(&ev)[0].complete);
        assert!(!t.dir.path().join("7plus").join("HALLO.TXT-6-1").exists());
    }

    #[tokio::test(start_paused = true)]
    async fn engine_close_releases_held_line() {
        let mut t = engine(true);
        t.e.rx_stream(t.id, b"a\r go_7+. 0");
        assert_eq!(text_of(&t.events()), "a\n");
        t.e.xfer_closed(t.id, "Verbindung getrennt");
        assert_eq!(text_of(&t.events()), " go_7+. 0");
    }

    #[tokio::test(start_paused = true)]
    async fn engine_receive_off_is_text() {
        let mut t = engine(false);
        t.e.rx_stream(t.id, HALLO);
        let ev = t.events();
        assert!(infos(&ev).is_empty());
        assert!(text_of(&ev).contains(" go_7+. 001 of 001 HALLO.TXT"));
    }

    #[tokio::test(start_paused = true)]
    async fn engine_reports_errors_with_have_zero() {
        let mut t = engine(true);
        // Kopf gültig (Mini-CRC), Werte widersprüchlich: Fehler, kein Text.
        let mut h = b" go_7+. 003 of 002 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) ".to_vec();
        h.extend_from_slice(&[0xB0, 0xB1, 0xB2, b'*']);
        let mut raw = sevenplus::special_line(h);
        raw.push(b'\n');
        let first = HALLO.iter().position(|&c| c == b'\n').unwrap();
        raw.extend_from_slice(&HALLO[first + 1..]);
        t.e.rx_stream(t.id, &raw);
        let ev = t.events();
        assert_eq!(text_of(&ev), "");
        let i = infos(&ev);
        assert_eq!(i.len(), 1);
        assert_eq!((i[0].have, i[0].complete), (0, false));
        assert!(i[0].message.as_deref().unwrap().contains("Teil 3 von 2"));
        assert!(monitor_has(&ev, "verworfen"));
    }
}
