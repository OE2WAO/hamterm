//! //COMP: Huffman-Kompression je I-Frame, kompatibel zu TNT/LinPac.
//!
//! Alle Sendungen einer Sitzung laufen über `link_send`: bei aktivem //COMP
//! werden die Bytes in Stücke zu höchstens `min(255, paclen − 1)` geteilt,
//! jedes Stück einzeln gepackt und als eigene Link-Sendung übergeben (ein
//! Stück = ein I-Frame). Gemeldet wird nur die Zustellung des letzten
//! Stücks; die Zwischenmeldungen verschluckt `hidden_sends`.
//!
//! Empfang: `unpack` entpackt jeden Frame (ungültig gepackte Frames bleiben
//! unverändert, wie LinPac), `comp_switch_in` sucht darin eine Zeile
//! `//COMP 1|0|ON|OFF` (nur im Textmodus, siehe `Session::text_mode`).
//! Nach dem eigenen Ausschalten wird weiter entpackt, bis die Zeile
//! `//COMP 0` bestätigt ist (`Session::comp_rx_until`): Bis dahin kann die
//! Gegenstelle noch gepackt senden.

use std::borrow::Cow;

use super::hmode::{HState, MSG_MODE_COMP};
use super::state::Engine;
use super::xfer::MSG_TX_BUSY;
use super::{CommandReply, Event, SessionId};
use crate::transfer::huffman;

/// Höchstzahl ungepackter Bytes je //COMP-Frame bei `paclen`: das Ergebnis
/// darf ein Byte länger sein als die Eingabe (Längenbyte, `255` + roh) und
/// muss in einen I-Frame passen.
pub(super) fn comp_chunk(paclen: usize) -> usize {
    paclen.saturating_sub(1).clamp(1, 255)
}

/// Erkennt eine Zeile `//COMP 1|0|ON|OFF` (Groß/klein egal, Leerraum außen
/// egal, mindestens ein Leerzeichen/Tab vor dem Wert). `Some(true)` = ein.
pub(super) fn parse_comp_line(line: &[u8]) -> Option<bool> {
    let line = line.trim_ascii();
    if line.iter().any(|&b| b == b'\r' || b == b'\n') {
        return None;
    }
    let (head, rest) = line.split_at_checked(6)?;
    if !head.eq_ignore_ascii_case(b"//comp")
        || !rest.first().is_some_and(|&b| b == b' ' || b == b'\t')
    {
        return None;
    }
    let arg = rest.trim_ascii();
    if arg == b"1" || arg.eq_ignore_ascii_case(b"on") {
        Some(true)
    } else if arg == b"0" || arg.eq_ignore_ascii_case(b"off") {
        Some(false)
    } else {
        None
    }
}

/// Letzte //COMP-Zeile in den (entpackten) Bytes eines Frames.
pub(super) fn comp_switch_in(data: &[u8]) -> Option<bool> {
    data.split(|&b| b == b'\r' || b == b'\n')
        .filter_map(parse_comp_line)
        .next_back()
}

impl Engine {
    /// Übergibt Bytes an den Link der Sitzung; bei aktivem //COMP geteilt und
    /// je Stück gepackt. Liefert die Sende-Id, deren `Delivered` gemeldet
    /// wird (die des letzten Stücks). Leere Daten sind ein Fehler.
    pub(super) fn link_send(&mut self, id: SessionId, data: &[u8]) -> Result<u64, String> {
        if data.is_empty() {
            // Link::send meldete sonst `Delivered` vor der Antwort `Sent`.
            return Err("Nichts zu senden".into());
        }
        let now = self.now_ms();
        let s = self
            .sessions
            .get_mut(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        let mut out = Vec::new();
        let mut last = None;
        if s.comp {
            for part in data.chunks(comp_chunk(s.link.paclen())) {
                if let Some(prev) = last {
                    s.hidden_sends.insert(prev);
                }
                let (sid, o) = s.link.send(&huffman::compress(part), now);
                out.extend(o);
                last = Some(sid.0);
            }
        } else {
            let (sid, o) = s.link.send(data, now);
            out = o;
            last = Some(sid.0);
        }
        self.handle_outputs(id, out);
        last.ok_or_else(|| "Nichts zu senden".into())
    }

    /// Übergibt eine kurze Marke als genau einen I-Frame, auch bei kleinerem
    /// `paclen`; bei aktivem //COMP gepackt. Ihre Zustellung wird verschluckt.
    pub(super) fn link_send_marker(&mut self, id: SessionId, marker: &[u8]) {
        let now = self.now_ms();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let (sid, out) = if s.comp {
            s.link.send_whole(&huffman::compress(marker), now)
        } else {
            s.link.send_whole(marker, now)
        };
        s.hidden_sends.insert(sid.0);
        self.handle_outputs(id, out);
    }

    /// `Command::SetCompression`: schaltet um, falls nötig (siehe dort).
    pub fn set_compression(&mut self, id: SessionId, on: bool) -> Result<CommandReply, String> {
        let s = self
            .sessions
            .get(&id)
            .ok_or_else(|| format!("Sitzung {} nicht vorhanden", id.0))?;
        if on && !matches!(s.hmode, HState::Off) {
            return Err(MSG_MODE_COMP.into());
        }
        if s.comp != on {
            if s.xfer.is_some() {
                // Umschalten mitten in Binärdaten verfälschte die Datei.
                return Err(MSG_TX_BUSY.into());
            }
            let sid = self.switch_comp(id, on)?;
            // Interne Sendung: ihre Zustellung meldet niemand ab.
            if let Some(s) = self.sessions.get_mut(&id) {
                s.hidden_sends.insert(sid);
            }
        }
        Ok(CommandReply::None)
    }

    /// Sendet die Schaltzeile (ein: noch ungepackt, aus: noch gepackt) und
    /// schaltet danach um. Liefert die Sende-Id der Zeile.
    pub(super) fn switch_comp(&mut self, id: SessionId, on: bool) -> Result<u64, String> {
        let line = if on { "//COMP 1\n" } else { "//COMP 0\n" };
        let sid = self.send_id(id, line)?;
        self.set_comp_state(id, on, false);
        if !on {
            self.comp_drain_until(id, sid);
        }
        Ok(sid)
    }

    /// Eigenes //COMP-Aus mit der Zeile `sid` gesendet: bis zu deren
    /// Bestätigung weiter entpacken.
    pub(super) fn comp_drain_until(&mut self, id: SessionId, sid: u64) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.comp_rx_until = Some(sid);
        }
    }

    /// Nachlauf beendet: ab jetzt kommt alles ungepackt.
    pub(super) fn comp_drain_end(&mut self, id: SessionId) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.comp_rx_until = None;
        }
    }

    /// //COMP nur hier ausschalten, ohne `//COMP 0` zu senden (die
    /// Gegenstelle steckt mitten in Binärdaten). Sie packt weiter: Empfang
    /// wird bis zum Verbindungsende bzw. bis zu ihrem `//COMP 0` entpackt.
    pub(super) fn comp_off_local(&mut self, id: SessionId) {
        if !self.sessions.get(&id).is_some_and(|s| s.comp) {
            return;
        }
        self.set_comp_state(id, false, false);
        self.comp_drain_until(id, u64::MAX);
    }

    /// Getippte Zeile `//COMP …`, die den Zustand ändert: wie
    /// `SetCompression`, aber mit gemeldeter Zustellung. `None` = keine
    /// solche Zeile (normal senden).
    pub(super) fn typed_comp(&mut self, id: SessionId, text: &str) -> Option<Result<u64, String>> {
        let on = parse_comp_line(text.as_bytes())?;
        let cur = self.sessions.get(&id)?.comp;
        (cur != on).then(|| self.switch_comp(id, on))
    }

    /// Setzt den Zustand und meldet eine Änderung.
    pub(super) fn set_comp_state(&mut self, id: SessionId, on: bool, by_peer: bool) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.comp == on {
            return;
        }
        s.comp = on;
        if on {
            s.comp_rx_until = None;
        }
        let port = s.port;
        let who = if by_peer {
            "Gegenstelle"
        } else {
            "eigene Seite"
        };
        let what = if on { "ein" } else { "aus" };
        self.debug(port, format!("//COMP {what} ({who})"));
        self.emit(Event::Compression { id, on, by_peer });
    }

    /// Verbindung beendet: //COMP aus (Meldung nur, wenn es an war),
    /// verschluckte Zwischenmeldungen verfallen.
    pub(super) fn comp_closed(&mut self, id: SessionId) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.hidden_sends.clear();
            s.comp_rx_until = None;
        }
        self.set_comp_state(id, false, false);
    }

    /// Entpackt einen empfangenen Frame bei aktivem //COMP bzw. im Nachlauf
    /// nach dem eigenen Ausschalten; nicht gültig gepackte Frames bleiben
    /// unverändert.
    pub(super) fn unpack<'a>(&self, id: SessionId, d: &'a [u8]) -> Cow<'a, [u8]> {
        match self.sessions.get(&id) {
            Some(s) if s.comp || s.comp_rx_until.is_some() => match huffman::decompress(d) {
                Some(v) => Cow::Owned(v),
                None => Cow::Borrowed(d),
            },
            _ => Cow::Borrowed(d),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comp_lines_are_recognized() {
        for (l, want) in [
            (&b"//COMP 1"[..], Some(true)),
            (b"//comp 0", Some(false)),
            (b"  //Comp  ON \t", Some(true)),
            (b"//COMP\toff", Some(false)),
            (b"//COMP1", None),
            (b"//COMP 2", None),
            (b"//COMP", None),
            (b"x //COMP 1", None),
            (b"//COMP 1 x", None),
            (b"//COMP \n1", None),
            (b"", None),
        ] {
            assert_eq!(parse_comp_line(l), want, "{:?}", String::from_utf8_lossy(l));
        }
    }

    #[test]
    fn switch_found_on_any_line_last_wins() {
        assert_eq!(comp_switch_in(b"Hallo\r//COMP 1\r"), Some(true));
        assert_eq!(comp_switch_in(b"//COMP 1\r//COMP 0\r"), Some(false));
        assert_eq!(comp_switch_in(b"//COMP 1\r\n"), Some(true));
        assert_eq!(comp_switch_in(b"Text //COMP 1\r"), None);
        assert_eq!(comp_switch_in(&[0xff, 0x00, b'/']), None);
    }

    #[test]
    fn chunk_fits_one_iframe() {
        assert_eq!(comp_chunk(256), 255);
        assert_eq!(comp_chunk(128), 127);
        assert_eq!(comp_chunk(2), 1);
        assert_eq!(comp_chunk(1), 1);
        assert_eq!(comp_chunk(0), 1);
    }
}
