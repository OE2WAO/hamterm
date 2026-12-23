//! KISS-Rahmen: `C0 <cmd> <Daten mit Escapes> C0`.
//!
//! `cmd` ist `(Kanal << 4) | Befehl`; Befehl 0 heißt Daten (ein AX.25-Frame
//! ohne FCS, die prüft der TNC). `C0` wird als `DB DC`, `DB` als `DB DD`
//! übertragen, in den Daten wie im `cmd`-Byte (Kanal 12, Daten: `C0`).

/// Rahmenbegrenzer (FEND).
pub const FEND: u8 = 0xC0;
/// Escape-Zeichen (FESC).
pub const FESC: u8 = 0xDB;
/// Ersatz für `FEND` nach `FESC` (TFEND).
pub const TFEND: u8 = 0xDC;
/// Ersatz für `FESC` nach `FESC` (TFESC).
pub const TFESC: u8 = 0xDD;
/// Höchstlänge der Daten eines Rahmens nach dem Entpacken (ohne `cmd`).
pub const KISS_MAX_FRAME: usize = 1024;

/// Packt ein AX.25-Frame (ohne FCS) als KISS-Datenrahmen für `channel` (0–15).
pub fn kiss_encode(channel: u8, frame: &[u8]) -> Vec<u8> {
    kiss_frame((channel & 0x0F) << 4, frame)
}

/// Rahmen mit beliebigem `cmd`-Byte; dieses und die Daten mit Escapes.
fn kiss_frame(cmd: u8, data: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(data.len() + 4);
    v.push(FEND);
    for &b in std::iter::once(&cmd).chain(data) {
        match b {
            FEND => v.extend_from_slice(&[FESC, TFEND]),
            FESC => v.extend_from_slice(&[FESC, TFESC]),
            _ => v.push(b),
        }
    }
    v.push(FEND);
    v
}

/// Parameter des TNC, die hamterm per KISS-Befehl setzt (statt der
/// Einstellungen am Gerät bzw. in Direwolf). Zeiten in Millisekunden,
/// übertragen in 10-ms-Schritten (0–2550 ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TncParams {
    pub txdelay_ms: u16,
    /// Persistenz 0–255 (Sendewahrscheinlichkeit (p + 1) / 256).
    pub persist: u8,
    pub slottime_ms: u16,
    pub txtail_ms: u16,
    pub full_duplex: bool,
}

/// Höchste Zeit eines TNC-Parameters (255 × 10 ms).
pub const TNC_TIME_MAX_MS: u16 = 2550;

impl Default for TncParams {
    fn default() -> Self {
        Self {
            txdelay_ms: 300,
            persist: 63,
            slottime_ms: 100,
            txtail_ms: 10,
            full_duplex: false,
        }
    }
}

/// KISS-Befehle 1–5 (TXDELAY, P, SlotTime, TXtail, FullDuplex) für `channel`.
pub fn kiss_param_frames(channel: u8, p: &TncParams) -> Vec<Vec<u8>> {
    let ten = |ms: u16| (ms.min(TNC_TIME_MAX_MS) / 10) as u8;
    let ch = (channel & 0x0F) << 4;
    [
        (1, ten(p.txdelay_ms)),
        (2, p.persist),
        (3, ten(p.slottime_ms)),
        (4, ten(p.txtail_ms)),
        (5, u8::from(p.full_duplex)),
    ]
    .into_iter()
    .map(|(cmd, v)| kiss_frame(ch | cmd, &[v]))
    .collect()
}

/// Ergebnis des Entpackens.
#[derive(Debug, PartialEq, Eq)]
pub enum KissItem {
    /// Datenrahmen des eigenen Kanals: AX.25-Frame ohne FCS.
    Frame(Vec<u8>),
    /// Rahmen eines anderen Kanals oder anderer Befehl (z. B. `0x06`, `0xFF`);
    /// `len` ist die Länge der Daten ohne `cmd`.
    Other { cmd: u8, len: usize },
    /// Rahmen verworfen, weil er länger als [`KISS_MAX_FRAME`] ist oder ein
    /// ungültiges Escape (`DB` gefolgt von etwas anderem als `DC`/`DD`) enthält.
    /// Der Puffer wird zurückgesetzt; gelesen wird ab dem nächsten `C0`.
    Overflow,
}

/// Zerlegt einen Bytestrom in KISS-Rahmen; Rahmen dürfen beliebig aufgeteilt
/// ankommen. Bytes vor dem ersten `C0` werden verworfen.
#[derive(Debug)]
pub struct KissDecoder {
    channel: u8,
    /// Ein `C0` wurde gesehen: Bytes gehören zu einem Rahmen.
    in_frame: bool,
    /// Letztes Byte war `FESC`.
    escape: bool,
    /// Aktueller Rahmen ist verworfen (bis zum nächsten `C0`).
    discard: bool,
    /// Entpackte Bytes inklusive `cmd`.
    buf: Vec<u8>,
    /// Rohbytes seit dem letzten `C0` (höchstens [`TAIL_CAP`], die letzten).
    tail: Vec<u8>,
}

/// Wie viele Rohbytes seit dem letzten `C0` aufgehoben werden.
const TAIL_CAP: usize = 64;

impl KissDecoder {
    /// Decoder für Datenrahmen von `channel` (0–15).
    pub fn new(channel: u8) -> Self {
        Self {
            channel: channel & 0x0F,
            in_frame: false,
            escape: false,
            discard: false,
            buf: Vec::new(),
            tail: Vec::new(),
        }
    }

    /// Rohbytes seit dem letzten `C0` (die letzten 64). Ein TNC, der den
    /// KISS-Modus verlassen hat, schreibt hier Klartext wie `cmd:`.
    pub fn since_last_fend(&self) -> &[u8] {
        &self.tail
    }

    /// Verarbeitet empfangene Bytes und liefert alle darin abgeschlossenen Rahmen.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<KissItem> {
        let mut items = Vec::new();
        for &b in bytes {
            if b == FEND {
                self.tail.clear();
            } else {
                if self.tail.len() == TAIL_CAP {
                    self.tail.remove(0);
                }
                self.tail.push(b);
            }
            if b == FEND {
                if self.escape && !self.discard {
                    // `DB C0`: Rahmen unvollständig/fehlerhaft.
                    items.push(KissItem::Overflow);
                } else if !self.discard {
                    if let Some(item) = self.finish() {
                        items.push(item);
                    }
                }
                self.in_frame = true;
                self.reset();
                continue;
            }
            if !self.in_frame || self.discard {
                continue;
            }
            let byte = if self.escape {
                self.escape = false;
                match b {
                    TFEND => FEND,
                    TFESC => FESC,
                    _ => {
                        self.discard = true;
                        items.push(KissItem::Overflow);
                        continue;
                    }
                }
            } else if b == FESC {
                self.escape = true;
                continue;
            } else {
                b
            };
            // `buf` enthält zusätzlich das `cmd`-Byte.
            if self.buf.len() > KISS_MAX_FRAME {
                self.discard = true;
                self.buf.clear();
                items.push(KissItem::Overflow);
                continue;
            }
            self.buf.push(byte);
        }
        items
    }

    fn reset(&mut self) {
        self.escape = false;
        self.discard = false;
        self.buf.clear();
    }

    /// Wertet den Rahmen bei einem schließenden `C0` aus; leere Rahmen ergeben nichts.
    fn finish(&mut self) -> Option<KissItem> {
        let (&cmd, data) = self.buf.split_first()?;
        if cmd == self.channel << 4 {
            if data.is_empty() {
                return None;
            }
            Some(KissItem::Frame(data.to_vec()))
        } else {
            Some(KissItem::Other {
                cmd,
                len: data.len(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_escapes_fend_and_fesc() {
        assert_eq!(
            kiss_encode(0, &[0xC0, 0xDB, 1]),
            vec![0xC0, 0x00, 0xDB, 0xDC, 0xDB, 0xDD, 0x01, 0xC0]
        );
    }

    #[test]
    fn channel_nibble() {
        assert_eq!(kiss_encode(3, &[1])[1], 0x30);
    }

    #[test]
    fn channel_12_escapes_the_cmd_byte() {
        // `cmd` ist hier selbst `C0`, unmaskiert begänne ein neuer Rahmen.
        assert_eq!(
            kiss_encode(12, &[1, 2]),
            vec![0xC0, 0xDB, 0xDC, 0x01, 0x02, 0xC0]
        );
    }

    #[test]
    fn every_channel_roundtrip() {
        for channel in 0..16 {
            let mut d = KissDecoder::new(channel);
            assert_eq!(
                d.push(&kiss_encode(channel, b"abc")),
                vec![KissItem::Frame(b"abc".to_vec())],
                "Kanal {channel}"
            );
        }
    }

    #[test]
    fn decode_roundtrip_split_anywhere() {
        // Binärdaten mit C0 und DB gehen unverändert durch.
        let frame: Vec<u8> = vec![0x82, 0xC0, 0xDB, 0xDB, 0xC0, 0x00, 0xDC, 0xDD, 0xFF];
        let enc = kiss_encode(0, &frame);
        let mut d = KissDecoder::new(0);
        let mut items = Vec::new();
        for b in &enc {
            items.extend(d.push(std::slice::from_ref(b)));
        }
        assert_eq!(items, vec![KissItem::Frame(frame.clone())]);
        // In einem Stück ebenso.
        let mut d = KissDecoder::new(0);
        assert_eq!(d.push(&enc), vec![KissItem::Frame(frame)]);
    }

    #[test]
    fn decode_other_channel_and_command() {
        let mut d = KissDecoder::new(0);
        assert_eq!(
            d.push(&kiss_encode(1, b"abc")),
            vec![KissItem::Other { cmd: 0x10, len: 3 }]
        );
        assert_eq!(
            d.push(&[0xC0, 0x06, 0x01, 0xC0]),
            vec![KissItem::Other { cmd: 0x06, len: 1 }]
        );
        // Eigener Kanal ungleich 0.
        let mut d = KissDecoder::new(1);
        assert_eq!(
            d.push(&kiss_encode(1, b"x")),
            vec![KissItem::Frame(b"x".to_vec())]
        );
    }

    #[test]
    fn empty_frames_ignored() {
        let mut d = KissDecoder::new(0);
        assert!(d.push(&[0xC0, 0xC0, 0xC0]).is_empty());
        // Datenrahmen ohne Daten ebenfalls.
        assert!(d.push(&[0x00, 0xC0]).is_empty());
    }

    #[test]
    fn overflow_resets() {
        let mut d = KissDecoder::new(0);
        let mut big = vec![0xC0, 0x00];
        big.extend(std::iter::repeat_n(0x41, KISS_MAX_FRAME + 1));
        big.push(0xC0);
        assert_eq!(d.push(&big), vec![KissItem::Overflow]);
        assert_eq!(
            d.push(&kiss_encode(0, b"ok")),
            vec![KissItem::Frame(b"ok".to_vec())]
        );
        // Genau die Höchstlänge ist erlaubt.
        let max = vec![0x42; KISS_MAX_FRAME];
        assert_eq!(d.push(&kiss_encode(0, &max)), vec![KissItem::Frame(max)]);
    }

    #[test]
    fn bad_escape_dropped() {
        // Gewählt: ungültiges Escape verwirft den Rahmen als `Overflow`.
        let mut d = KissDecoder::new(0);
        assert_eq!(
            d.push(&[0xC0, 0x00, 0x01, 0xDB, 0x41, 0x02, 0xC0]),
            vec![KissItem::Overflow]
        );
        assert_eq!(
            d.push(&kiss_encode(0, b"ok")),
            vec![KissItem::Frame(b"ok".to_vec())]
        );
        // `DB` direkt vor `C0` ebenso.
        assert_eq!(d.push(&[0x00, 0x01, 0xDB, 0xC0]), vec![KissItem::Overflow]);
    }

    #[test]
    fn param_frames_per_channel() {
        let p = TncParams {
            txdelay_ms: 1920, // 192 = 0xC0 muss maskiert werden
            persist: 0xDB,
            slottime_ms: 100,
            txtail_ms: 9999, // begrenzt auf 2550 ms
            full_duplex: true,
        };
        assert_eq!(
            kiss_param_frames(1, &p),
            vec![
                vec![0xC0, 0x11, 0xDB, 0xDC, 0xC0],
                vec![0xC0, 0x12, 0xDB, 0xDD, 0xC0],
                vec![0xC0, 0x13, 10, 0xC0],
                vec![0xC0, 0x14, 255, 0xC0],
                vec![0xC0, 0x15, 1, 0xC0],
            ]
        );
        let d = kiss_param_frames(0, &TncParams::default());
        assert_eq!(d[0], vec![0xC0, 0x01, 30, 0xC0]);
        assert_eq!(d[1], vec![0xC0, 0x02, 63, 0xC0]);
    }

    #[test]
    fn text_since_last_fend() {
        let mut d = KissDecoder::new(0);
        d.push(b"vorher");
        assert_eq!(d.since_last_fend(), b"vorher");
        d.push(&kiss_encode(0, b"x"));
        assert!(d.since_last_fend().is_empty());
        // TNC verlässt KISS nach einem Rahmen: Klartext steht im offenen Rahmen.
        d.push(b"\r\ncmd:");
        assert!(d.since_last_fend().ends_with(b"cmd:"));
        let long = vec![b'a'; 100];
        d.push(&long);
        assert_eq!(d.since_last_fend().len(), 64);
    }

    #[test]
    fn bytes_before_first_fend_ignored() {
        let mut d = KissDecoder::new(0);
        let mut v = b"cmd:".to_vec();
        v.extend(kiss_encode(0, b"x"));
        assert_eq!(d.push(&v), vec![KissItem::Frame(b"x".to_vec())]);
    }
}
