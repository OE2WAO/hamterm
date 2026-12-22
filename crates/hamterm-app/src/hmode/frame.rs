//! Blockformat des hamterm-Modus (rein, ohne I/O).
//!
//! `1A 68 | H | L | Nutzdaten (L Byte) | CRC lo | CRC hi`, siehe
//! `docs/protokolle/hamterm.md`.

use hamterm_ax25::fcs::crc16_x25;

/// Kennmarke eines Blocks.
pub const MARKER: [u8; 2] = [0x1A, 0x68];
/// Bytes je Block ohne Nutzdaten (Kennmarke, H, L, CRC).
pub const OVERHEAD: usize = 6;
/// Größte Nutzdatenlänge je Block.
pub const MAX_PAYLOAD: usize = 250;
/// So lange wird ein angefangener Block höchstens gehalten (ms).
pub const HOLD_MS: u64 = 10_000;

pub const CH_CONTROL: u8 = 0;
pub const CH_CHAT: u8 = 1;
pub const CH_FILE: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub channel: u8,
    pub kind: u8,
    pub payload: Vec<u8>,
}

/// Block in Bytes umsetzen.
pub fn encode(b: &Block) -> Result<Vec<u8>, String> {
    if b.channel > 15 {
        return Err(format!("Kanal {} zu groß (max. 15)", b.channel));
    }
    if b.kind > 15 {
        return Err(format!("Art {} zu groß (max. 15)", b.kind));
    }
    if b.payload.len() > MAX_PAYLOAD {
        return Err(format!(
            "Nutzdaten zu lang ({} > {MAX_PAYLOAD})",
            b.payload.len()
        ));
    }
    let mut out = Vec::with_capacity(OVERHEAD + b.payload.len());
    out.extend_from_slice(&MARKER);
    out.push((b.channel << 4) | b.kind);
    out.push(b.payload.len() as u8);
    out.extend_from_slice(&b.payload);
    let crc = crc16_x25(&out[2..]);
    out.extend_from_slice(&crc.to_le_bytes());
    Ok(out)
}

/// Ergebnis der Prüfung eines Puffers, der am möglichen Blockanfang beginnt.
enum Probe {
    /// Gültiger Block mit der gegebenen Gesamtlänge.
    Block(Block, usize),
    /// Noch zu kurz, um zu entscheiden.
    Partial,
    /// Kein Block (Kennmarke oder Prüfsumme falsch).
    No,
}

fn probe(buf: &[u8]) -> Probe {
    if buf.first() != Some(&MARKER[0]) {
        return Probe::No;
    }
    if buf.len() < 2 {
        return Probe::Partial;
    }
    if buf[1] != MARKER[1] {
        return Probe::No;
    }
    if buf.len() < 4 {
        return Probe::Partial;
    }
    let len = usize::from(buf[3]);
    if len > MAX_PAYLOAD {
        return Probe::No;
    }
    let total = OVERHEAD + len;
    if buf.len() < total {
        return Probe::Partial;
    }
    let crc = crc16_x25(&buf[2..4 + len]);
    if buf[4 + len..total] != crc.to_le_bytes() {
        return Probe::No;
    }
    Probe::Block(
        Block {
            channel: buf[2] >> 4,
            kind: buf[2] & 0x0F,
            payload: buf[4..4 + len].to_vec(),
        },
        total,
    )
}

fn push_text(out: &mut Vec<Piece>, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    if let Some(Piece::Text(t)) = out.last_mut() {
        t.extend_from_slice(bytes);
    } else {
        out.push(Piece::Text(bytes.to_vec()));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    Text(Vec<u8>),
    Block(Block),
}

/// Zerlegt einen Bytestrom in Text und Blöcke.
#[derive(Default)]
pub struct BlockDecoder {
    held: Vec<u8>,
    held_since: Option<u64>,
}

impl BlockDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, data: &[u8], now_ms: u64) -> Vec<Piece> {
        let had_held = !self.held.is_empty();
        let mut buf = std::mem::take(&mut self.held);
        buf.extend_from_slice(data);
        let mut out = Vec::new();
        let mut i = 0;
        while i < buf.len() {
            let Some(rel) = buf[i..].iter().position(|&b| b == MARKER[0]) else {
                push_text(&mut out, &buf[i..]);
                break;
            };
            let p = i + rel;
            push_text(&mut out, &buf[i..p]);
            match probe(&buf[p..]) {
                Probe::Block(b, total) => {
                    out.push(Piece::Block(b));
                    i = p + total;
                }
                Probe::No => {
                    push_text(&mut out, &buf[p..=p]);
                    i = p + 1;
                }
                Probe::Partial => {
                    // Beginnt der gehaltene Rest wie zuvor, läuft die alte Frist weiter.
                    if !(had_held && p == 0) || self.held_since.is_none() {
                        self.held_since = Some(now_ms);
                    }
                    self.held = buf[p..].to_vec();
                    return out;
                }
            }
        }
        self.held_since = None;
        out
    }

    /// Zeitpunkt (ms), zu dem ein gehaltener Anfang als Text freizugeben ist.
    pub fn next_deadline(&self) -> Option<u64> {
        if self.held.is_empty() {
            None
        } else {
            self.held_since.map(|t| t + HOLD_MS)
        }
    }

    /// Frist abgelaufen: Vom gehaltenen Anfang geht nur das erste Byte als
    /// Text hinaus, der Rest wird neu zerlegt (darin liegende echte Blöcke
    /// gehen nicht verloren). Danach ist nichts mehr gehalten; ein weiterer
    /// unvollständiger Rest wird ebenfalls Byte für Byte als Text freigegeben.
    pub fn flush(&mut self) -> Vec<Piece> {
        let mut out = Vec::new();
        let mut buf = std::mem::take(&mut self.held);
        self.held_since = None;
        while !buf.is_empty() {
            push_text(&mut out, &buf[..1]);
            for piece in self.push(&buf[1..], 0) {
                match piece {
                    Piece::Text(t) => push_text(&mut out, &t),
                    b @ Piece::Block(_) => out.push(b),
                }
            }
            buf = std::mem::take(&mut self.held);
            self.held_since = None;
        }
        out
    }
}

/// Erster Block am Anfang von `info`; `None`, wenn dort kein gültiger Block beginnt.
pub fn first_block(info: &[u8]) -> Option<Block> {
    match probe(info) {
        Probe::Block(b, _) => Some(b),
        _ => None,
    }
}

/// Kurzbeschreibung für den Monitor; `None`, wenn `info` nicht mit einem
/// gültigen Block beginnt. Beschrieben wird nur der erste Block. Gepackter
/// Chat (CHAT/1) trägt `Z`, mit Neuvorladen `Z reset`.
pub fn describe(info: &[u8]) -> Option<String> {
    let b = first_block(info)?;
    let ch = match b.channel {
        CH_CONTROL => "CTRL".to_string(),
        CH_CHAT => "CHAT".to_string(),
        CH_FILE => "FILE".to_string(),
        super::sec::CH_SEC => "SEC".to_string(),
        n => format!("K{n}"),
    };
    // Ab Version 3 tragen die Steuerblöcke 1..6 ihren Namen; bei SEC ist die
    // Art der innere Kanal, Inhalt und innere Art bleiben verborgen.
    let z = match (b.channel, b.kind, b.payload.first()) {
        (CH_CHAT, 1, Some(f)) if f & super::zchat::FLAG_RESET != 0 => " Z reset",
        (CH_CHAT, 1, _) => " Z",
        (CH_CONTROL, 1, _) => " HELLO",
        (CH_CONTROL, 2, _) => " ENC_REQ",
        (CH_CONTROL, 3, _) => " ENC_ACK",
        (CH_CONTROL, 4, _) => " ENC_NO",
        (CH_CONTROL, 5, _) => " ENC_OFF",
        (CH_CONTROL, 6, _) => " CONFIRM",
        _ => "",
    };
    Some(format!("hamterm {ch}/{}{z} {} B", b.kind, b.payload.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blk(channel: u8, kind: u8, payload: Vec<u8>) -> Block {
        Block {
            channel,
            kind,
            payload,
        }
    }
    fn dec_all(w: &[u8]) -> Vec<Piece> {
        BlockDecoder::new().push(w, 0)
    }
    fn feed_bytewise(w: &[u8]) -> Vec<Piece> {
        let mut d = BlockDecoder::new();
        let mut out = Vec::new();
        for (i, b) in w.iter().enumerate() {
            for p in d.push(&[*b], i as u64) {
                match p {
                    Piece::Text(t) => push_text(&mut out, &t),
                    b @ Piece::Block(_) => out.push(b),
                }
            }
        }
        for p in d.flush() {
            match p {
                Piece::Text(t) => push_text(&mut out, &t),
                b @ Piece::Block(_) => out.push(b),
            }
        }
        out
    }
    fn rebuild(p: &[Piece]) -> Vec<u8> {
        p.iter()
            .flat_map(|x| match x {
                Piece::Text(t) => t.clone(),
                Piece::Block(b) => encode(b).unwrap(),
            })
            .collect()
    }
    fn join_text(p: &[Piece]) -> Vec<u8> {
        p.iter()
            .filter_map(|x| match x {
                Piece::Text(t) => Some(t.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }
    fn no_blocks(p: &[Piece]) -> bool {
        p.iter().all(|x| matches!(x, Piece::Text(_)))
    }

    #[test]
    fn roundtrip_all_lengths() {
        for n in [0, 1, 249, 250] {
            let b = blk(CH_CHAT, 0, vec![0xAB; n]);
            assert_eq!(dec_all(&encode(&b).unwrap()), vec![Piece::Block(b)]);
        }
    }
    #[test]
    fn overhead_is_six() {
        assert_eq!(encode(&blk(1, 0, vec![1; 10])).unwrap().len(), 16);
    }
    #[test]
    fn payload_too_long_is_error() {
        assert!(encode(&blk(1, 0, vec![0; 251])).is_err());
    }
    #[test]
    fn channel_or_kind_too_big_is_error() {
        assert!(encode(&blk(16, 0, vec![])).is_err());
        assert!(encode(&blk(0, 16, vec![])).is_err());
    }
    #[test]
    fn wire_bytes_exact() {
        let w = encode(&blk(CH_FILE, 3, vec![1, 2])).unwrap();
        let crc = crc16_x25(&[0x23, 2, 1, 2]).to_le_bytes();
        assert_eq!(w, vec![0x1A, 0x68, 0x23, 2, 1, 2, crc[0], crc[1]]);
    }
    #[test]
    fn text_around_blocks_stays_text() {
        let b = blk(CH_CHAT, 0, b"hi".to_vec());
        let mut w = b"*** reconnected to OE2XZR\r".to_vec();
        w.extend(encode(&b).unwrap());
        w.push(b'x');
        assert_eq!(
            dec_all(&w),
            vec![
                Piece::Text(b"*** reconnected to OE2XZR\r".to_vec()),
                Piece::Block(b),
                Piece::Text(b"x".to_vec())
            ]
        );
    }
    #[test]
    fn block_split_over_two_pushes() {
        let b = blk(CH_FILE, 2, (0..40).collect());
        let w = encode(&b).unwrap();
        for i in 1..w.len() {
            let mut d = BlockDecoder::new();
            let mut out = d.push(&w[..i], 0);
            out.extend(d.push(&w[i..], 1));
            assert_eq!(out, vec![Piece::Block(b.clone())], "Teilung bei {i}");
        }
    }
    #[test]
    fn marker_in_text_with_bad_crc_is_text() {
        let mut d = BlockDecoder::new();
        let mut out = d.push(b"abc\x1Ahxyz-garbage-long-enough", 0);
        out.extend(d.flush());
        assert_eq!(join_text(&out), b"abc\x1Ahxyz-garbage-long-enough");
        assert!(no_blocks(&out));
    }
    #[test]
    fn bad_crc_resumes_at_next_byte() {
        // Kaputter Block, darin ein echter Block: der echte muss erkannt werden.
        let inner = blk(CH_CHAT, 0, b"ok".to_vec());
        let mut w = vec![0x1A, 0x68, 0x10, 12, 0x00];
        w.extend(encode(&inner).unwrap());
        w.extend_from_slice(&[0; 10]);
        w.insert(0, b'a');
        w.push(b'z');
        let expect = vec![
            Piece::Text(vec![0x61, 0x1A, 0x68, 0x10, 12, 0x00]),
            Piece::Block(inner),
            Piece::Text([0u8; 10].iter().copied().chain(*b"z").collect()),
        ];
        assert_eq!(dec_all(&w), expect);
        assert_eq!(feed_bytewise(&w), expect);
    }
    #[test]
    fn marker_bytes_in_payload_survive() {
        let b = blk(CH_FILE, 1, vec![0x1A, 0x68, 0x01, 0xFA, 0x1A]);
        let w = encode(&b).unwrap();
        assert_eq!(dec_all(&w), vec![Piece::Block(b.clone())]);
        for i in 1..w.len() {
            let mut d = BlockDecoder::new();
            let mut out = d.push(&w[..i], 0);
            out.extend(d.push(&w[i..], 1));
            assert_eq!(out, vec![Piece::Block(b.clone())], "Teilung bei {i}");
        }
        assert_eq!(feed_bytewise(&w), vec![Piece::Block(b)]);
    }
    #[test]
    fn bytewise_feed_conserves_input() {
        let b1 = blk(CH_CHAT, 0, vec![0x1A, 0x68, 9]);
        let b2 = blk(CH_FILE, 4, (0..30).collect());
        let mut w = b"hi\r".to_vec();
        w.extend([0x1A, 0x68, 0x30, 3]); // falsche Kennmarke
        w.extend(encode(&b1).unwrap());
        w.push(0x1A);
        w.extend(encode(&b2).unwrap());
        w.extend(b"end");
        let out = feed_bytewise(&w);
        assert_eq!(rebuild(&out), w);
        assert_eq!(
            out.iter().filter(|p| matches!(p, Piece::Block(_))).count(),
            2
        );
    }
    #[test]
    fn flush_does_not_lose_block_inside_held_false_marker() {
        // Falsche Kennmarke mit großem L hält den Anfang; echter Block folgt darin.
        let b = blk(CH_CHAT, 0, b"ok".to_vec());
        let mut w = vec![0x1A, 0x68, 0x10, 200];
        w.extend(encode(&b).unwrap());
        let mut d = BlockDecoder::new();
        assert!(d.push(&w, 0).is_empty());
        assert_eq!(
            d.flush(),
            vec![Piece::Text(vec![0x1A, 0x68, 0x10, 200]), Piece::Block(b)]
        );
        assert_eq!(d.next_deadline(), None);
        assert!(d.flush().is_empty());
    }
    #[test]
    fn trailing_lone_marker_byte_is_held() {
        let mut d = BlockDecoder::new();
        assert_eq!(d.push(b"ab\x1A", 5), vec![Piece::Text(b"ab".to_vec())]);
        assert_eq!(d.next_deadline(), Some(5 + HOLD_MS));
        let b = blk(1, 0, b"z".to_vec());
        let w = encode(&b).unwrap();
        assert_eq!(d.push(&w[1..], 6), vec![Piece::Block(b)]);
        assert_eq!(d.next_deadline(), None);
        assert_eq!(d.push(b"x\x1A", 7), vec![Piece::Text(b"x".to_vec())]);
        assert_eq!(d.push(b"q", 8), vec![Piece::Text(b"\x1Aq".to_vec())]);
    }
    #[test]
    fn held_partial_block_has_deadline_and_flushes() {
        let mut d = BlockDecoder::new();
        let w = encode(&blk(1, 0, vec![7; 20])).unwrap();
        assert!(d.push(&w[..5], 100).is_empty());
        assert_eq!(d.next_deadline(), Some(100 + HOLD_MS));
        // Weitere Bytes desselben Blocks verlängern die Frist nicht.
        assert!(d.push(&w[5..8], 200).is_empty());
        assert_eq!(d.next_deadline(), Some(100 + HOLD_MS));
        assert_eq!(d.flush(), vec![Piece::Text(w[..8].to_vec())]);
        assert_eq!(d.next_deadline(), None);
        assert_eq!(d.next_deadline(), None);
    }
    #[test]
    fn describe_names_channel_kind_len() {
        assert_eq!(
            describe(&encode(&blk(CH_CHAT, 0, b"hallo".to_vec())).unwrap()).as_deref(),
            Some("hamterm CHAT/0 5 B")
        );
        assert_eq!(
            describe(&encode(&blk(7, 1, vec![])).unwrap()).as_deref(),
            Some("hamterm K7/1 0 B")
        );
        assert_eq!(describe(b"hallo"), None);
        assert_eq!(
            describe(&encode(&blk(CH_CONTROL, 1, vec![0; 143])).unwrap()).as_deref(),
            Some("hamterm CTRL/1 HELLO 143 B")
        );
        assert_eq!(
            describe(&encode(&blk(CH_CONTROL, 6, vec![0; 8])).unwrap()).as_deref(),
            Some("hamterm CTRL/6 CONFIRM 8 B")
        );
        assert_eq!(
            describe(&encode(&blk(CH_CONTROL, 2, vec![0; 9])).unwrap()).as_deref(),
            Some("hamterm CTRL/2 ENC_REQ 9 B")
        );
        assert_eq!(
            describe(&encode(&blk(3, 1, vec![0; 52])).unwrap()).as_deref(),
            Some("hamterm SEC/1 52 B")
        );
        assert_eq!(
            describe(&encode(&blk(CH_CHAT, 1, vec![0, 9, 9])).unwrap()).as_deref(),
            Some("hamterm CHAT/1 Z 3 B")
        );
        assert_eq!(
            describe(&encode(&blk(CH_CHAT, 1, vec![1, 9])).unwrap()).as_deref(),
            Some("hamterm CHAT/1 Z reset 2 B")
        );
    }
}
