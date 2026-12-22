//! LZHUF-Kompression im B2-Format, wie Winlink B2F sie für Nachrichten
//! verwendet (FBB-Protokoll B2).
//!
//! Aufbau eines gepackten Blocks:
//! `CRC16 (2 Bytes, little endian) | Länge (4 Bytes, little endian) | Daten`.
//! Die CRC (CRC-16/XMODEM) läuft über Länge und Daten, die Länge ist die
//! Zahl der ungepackten Bytes.
//!
//! Verfahren: LZSS (Fenster N = 2048, Vorschau F = 60, THRESHOLD = 2) mit
//! adaptivem Huffman-Code, nach LZHUF.C von Haruhiko Okumura (LZSS) und
//! Haruyasu Yoshizaki (adaptiver Huffman-Code), englisch bearbeitet von
//! Kenji Rikitake (1988/89). Lizenz laut den Autoren (comp.compression,
//! Russell Marks, 15.08.2001): „Use, distribute, and modify this program
//! freely“; Okumura ausdrücklich: als GPL verwendbar.
//!
//! Portiert nach dem Go-Paket `lzhuf` aus wl2k-go
//! (github.com/la5nta/wl2k-go, Copyright (c) 2014-2017 Martin Hebnes
//! Pedersen LA5NTA, MIT-Lizenz), das seinerseits auf lzhuf.c aus JNOS 2
//! (Maiko Langelaar VE4KLM) beruht. Gleiche Ausgabe Byte für Byte wie
//! wl2k-go (geprüft an dessen Testdaten). Die Dekodiertabellen werden hier
//! aus den Kodiertabellen berechnet, die CRC bitweise ohne Tabelle.
//! Lizenzhinweise: `ui/public/third-party-licenses.txt`.

use std::fmt;

/// Fenstergröße (Ringpuffer).
const N: usize = 2048;
/// Länge der Vorschau (längster Treffer).
const F: usize = 60;
/// Treffer bis zu dieser Länge werden als Einzelzeichen kodiert.
const THRESHOLD: usize = 2;
/// Kennzeichnet „kein Knoten“ im Suchbaum.
const NIL: usize = N;
/// Zahl der Huffman-Symbole: 256 Zeichen plus Trefferlängen.
const N_CHAR: usize = 256 - THRESHOLD + F;
/// Größe der Huffman-Tabelle.
const T: usize = N_CHAR * 2 - 1;
/// Wurzel des Huffman-Baums.
const R: usize = T - 1;
/// Ab dieser Häufigkeit an der Wurzel wird der Baum neu aufgebaut.
const MAX_FREQ: u32 = 0x8000;
/// Länge des Kopfes (CRC + Länge).
const HEADER: usize = 6;

/// Kodiertabelle für die oberen 6 Bit einer Trefferposition (LZHUF.C).
const P_CODE: [u8; 64] = [
    0x00, 0x20, 0x30, 0x40, 0x50, 0x58, 0x60, 0x68, 0x70, 0x78, 0x80, 0x88, 0x90, 0x94, 0x98, 0x9C,
    0xA0, 0xA4, 0xA8, 0xAC, 0xB0, 0xB4, 0xB8, 0xBC, 0xC0, 0xC2, 0xC4, 0xC6, 0xC8, 0xCA, 0xCC, 0xCE,
    0xD0, 0xD2, 0xD4, 0xD6, 0xD8, 0xDA, 0xDC, 0xDE, 0xE0, 0xE2, 0xE4, 0xE6, 0xE8, 0xEA, 0xEC, 0xEE,
    0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF,
];

/// Bitlängen zu `P_CODE`.
const P_LEN: [u8; 64] = [
    3, 4, 4, 4, 5, 5, 5, 5, 5, 5, 5, 5, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 7, 7, 7, 7, 7, 7, 7, 7,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
];

/// Dekodiertabellen (obere 6 Bit, Bitlänge) je erstem Byte, aus
/// `P_CODE`/`P_LEN` berechnet: Jeder Code belegt alle Bytes, die mit ihm
/// beginnen.
const D_TABLES: ([u8; 256], [u8; 256]) = {
    let mut code = [0u8; 256];
    let mut len = [0u8; 256];
    let mut i = 0;
    while i < 64 {
        let start = P_CODE[i] as usize;
        let count = 1usize << (8 - P_LEN[i]);
        let mut b = 0;
        while b < count {
            code[start + b] = i as u8;
            len[start + b] = P_LEN[i];
            b += 1;
        }
        i += 1;
    }
    (code, len)
};

/// Fehler beim Entpacken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LzhufError {
    /// Daten enden vor dem Kopf oder vor dem letzten Zeichen.
    Truncated,
    /// Prüfsumme stimmt nicht.
    Checksum,
    /// Entpackte Länge passt nicht zur Länge im Kopf.
    Length,
}

impl fmt::Display for LzhufError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            LzhufError::Truncated => "LZHUF: Daten unvollständig",
            LzhufError::Checksum => "LZHUF: Prüfsumme falsch",
            LzhufError::Length => "LZHUF: Länge falsch",
        })
    }
}

impl std::error::Error for LzhufError {}

/// CRC-16/XMODEM (Polynom 0x1021, Startwert 0), wie B2F sie verwendet.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &b in data {
        crc ^= u16::from(b) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// Adaptiver Huffman-Baum (gemeinsam für Packen und Entpacken).
struct Huffman {
    /// Häufigkeiten; `freq[T]` ist ein Wächter.
    freq: [u32; T + 1],
    /// Elternknoten; `prnt[T..T + N_CHAR]` zeigt auf die Blätter der Symbole.
    prnt: [usize; T + N_CHAR],
    /// Kindknoten (Werte ≥ T sind Blätter: Symbol + T).
    son: [usize; T],
}

impl Huffman {
    fn new() -> Box<Huffman> {
        let mut h = Box::new(Huffman {
            freq: [0; T + 1],
            prnt: [0; T + N_CHAR],
            son: [0; T],
        });
        for i in 0..N_CHAR {
            h.freq[i] = 1;
            h.son[i] = i + T;
            h.prnt[i + T] = i;
        }
        let (mut i, mut j) = (0, N_CHAR);
        while j <= R {
            h.freq[j] = h.freq[i] + h.freq[i + 1];
            h.son[j] = i;
            h.prnt[i] = j;
            h.prnt[i + 1] = j;
            i += 2;
            j += 1;
        }
        h.freq[T] = 0xffff;
        h.prnt[R] = 0;
        h
    }

    /// Baut den Baum mit halbierten Häufigkeiten neu auf.
    fn reconst(&mut self) {
        // Blätter in die erste Hälfte sammeln, Häufigkeit (f + 1) / 2.
        let mut j = 0;
        for i in 0..T {
            if self.son[i] >= T {
                self.freq[j] = self.freq[i].div_ceil(2);
                self.son[j] = self.son[i];
                j += 1;
            }
        }
        // Innere Knoten verbinden, sortiert einfügen.
        let (mut i, mut j) = (0, N_CHAR);
        while j < T {
            let f = self.freq[i] + self.freq[i + 1];
            self.freq[j] = f;
            let mut k = j;
            while f < self.freq[k - 1] {
                k -= 1;
            }
            self.freq.copy_within(k..j, k + 1);
            self.freq[k] = f;
            self.son.copy_within(k..j, k + 1);
            self.son[k] = i;
            i += 2;
            j += 1;
        }
        // Elternverweise neu setzen.
        for i in 0..T {
            let k = self.son[i];
            self.prnt[k] = i;
            if k < T {
                self.prnt[k + 1] = i;
            }
        }
    }

    /// Erhöht die Häufigkeit von Symbol `c` und hält den Baum sortiert.
    fn update(&mut self, c: usize) {
        if self.freq[R] == MAX_FREQ {
            self.reconst();
        }
        let mut c = self.prnt[c + T];
        loop {
            self.freq[c] += 1;
            let k = self.freq[c];
            if k > self.freq[c + 1] && c + 2 < self.freq.len() {
                // Knoten nach rechts tauschen.
                let mut l = c + 1;
                while k > self.freq[l + 1] {
                    l += 1;
                }
                self.freq[c] = self.freq[l];
                self.freq[l] = k;

                let i = self.son[c];
                self.prnt[i] = l;
                if i < T {
                    self.prnt[i + 1] = l;
                }
                let j = self.son[l];
                self.son[l] = i;
                self.prnt[j] = c;
                if j < T {
                    self.prnt[j + 1] = c;
                }
                self.son[c] = j;
                c = l;
            }
            c = self.prnt[c];
            if c == 0 {
                break;
            }
        }
    }
}

/// Packt `data` im B2-Format (CRC, Länge, LZHUF-Daten).
///
/// Eingaben über 4 GiB sind im Format nicht darstellbar (B2F-Nachrichten
/// sind weit kleiner).
pub fn compress(data: &[u8]) -> Vec<u8> {
    let size = u32::try_from(data.len()).expect("LZHUF: Eingabe über 4 GiB");
    let mut enc = Encoder::new();
    enc.write(data);
    let body = enc.finish();

    let mut out = Vec::with_capacity(HEADER + body.len());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&body);
    let sum = crc16(&out[2..]);
    out[..2].copy_from_slice(&sum.to_le_bytes());
    out
}

/// LZSS-Packer mit binärem Suchbaum und Huffman-Ausgabe.
struct Encoder {
    huff: Box<Huffman>,
    dad: Vec<usize>,
    lson: Vec<usize>,
    rson: Vec<usize>,
    text: Vec<u8>,
    match_length: usize,
    match_position: usize,
    out: Vec<u8>,
    putbuf: u32,
    putlen: u32,
    /// Bytes in der Vorschau.
    len: usize,
    /// Kodierposition im Ringpuffer.
    r: usize,
    /// Nächste Schreibposition im Ringpuffer.
    s: usize,
    last_match_length: isize,
    pre_filled: bool,
}

impl Encoder {
    fn new() -> Encoder {
        let mut e = Encoder {
            huff: Huffman::new(),
            dad: vec![NIL; N + 1],
            lson: vec![0; N + 1],
            rson: vec![0; N + 257],
            text: vec![0; N + F - 1],
            match_length: 0,
            match_position: 0,
            out: Vec::new(),
            putbuf: 0,
            putlen: 0,
            len: 0,
            r: N - F,
            s: 0,
            last_match_length: 0,
            pre_filled: false,
        };
        // Wurzeln der Suchbäume je erstem Zeichen.
        e.rson[N + 1..=N + 256].fill(NIL);
        // Vorbelegung des Fensters mit Leerzeichen.
        for b in &mut e.text[..N - F] {
            *b = b' ';
        }
        e
    }

    fn write(&mut self, data: &[u8]) {
        let mut n = 0;
        // Vorschau füllen.
        while !self.pre_filled && n < data.len() {
            self.text[self.r + self.len] = data[n];
            n += 1;
            self.len += 1;
            self.insert_node(self.r - self.len);
            self.last_match_length = 1;
            self.pre_filled = self.len == F;
        }
        for &c in &data[n..] {
            self.advance(Some(c));
        }
    }

    fn finish(mut self) -> Vec<u8> {
        while self.len > 0 {
            self.advance(None);
        }
        self.encode();
        if self.putlen != 0 {
            self.out.push((self.putbuf >> 8) as u8);
        }
        self.out
    }

    fn advance(&mut self, c: Option<u8>) {
        if let Some(c) = c {
            self.text[self.s] = c;
            if self.s < F - 1 {
                self.text[self.s + N] = c;
            }
            self.len += 1;
        }
        self.insert_node(self.r);
        self.last_match_length -= 1;
        if self.last_match_length == 0 {
            self.encode();
        }
        self.delete_node(self.s);
        self.s = (self.s + 1) & (N - 1);
        self.r = (self.r + 1) & (N - 1);
        self.len -= 1;
    }

    fn encode(&mut self) {
        if self.len == 0 {
            return;
        }
        if self.match_length > self.len {
            self.match_length = self.len;
        }
        if self.match_length <= THRESHOLD {
            self.match_length = 1;
            self.encode_char(usize::from(self.text[self.r]));
        } else {
            self.encode_char(255 - THRESHOLD + self.match_length);
            self.encode_position(self.match_position);
        }
        self.last_match_length = self.match_length as isize;
    }

    /// Fügt die Zeichenkette ab `r` in den Suchbaum ein und sucht dabei
    /// den längsten (bei Gleichstand den nächstgelegenen) Treffer.
    fn insert_node(&mut self, r: usize) {
        let mut cmp: i32 = 1;
        let mut p = N + 1 + usize::from(self.text[r]);
        self.rson[r] = NIL;
        self.lson[r] = NIL;
        self.match_length = 0;
        loop {
            if cmp >= 0 {
                if self.rson[p] != NIL {
                    p = self.rson[p];
                } else {
                    self.rson[p] = r;
                    self.dad[r] = p;
                    return;
                }
            } else if self.lson[p] != NIL {
                p = self.lson[p];
            } else {
                self.lson[p] = r;
                self.dad[r] = p;
                return;
            }
            let mut i = 1;
            while i < F {
                cmp = i32::from(self.text[r + i]) - i32::from(self.text[p + i]);
                if cmp != 0 {
                    break;
                }
                i += 1;
            }
            if i > THRESHOLD {
                let dist = (r.wrapping_sub(p) & (N - 1)) - 1;
                if i > self.match_length {
                    self.match_position = dist;
                    self.match_length = i;
                    if i >= F {
                        break;
                    }
                }
                if i == self.match_length && dist < self.match_position {
                    self.match_position = dist;
                }
            }
        }
        // Gleicher Inhalt: `r` ersetzt `p` im Baum.
        self.dad[r] = self.dad[p];
        self.lson[r] = self.lson[p];
        self.rson[r] = self.rson[p];
        self.dad[self.lson[p]] = r;
        self.dad[self.rson[p]] = r;
        let d = self.dad[p];
        if self.rson[d] == p {
            self.rson[d] = r;
        } else {
            self.lson[d] = r;
        }
        self.dad[p] = NIL;
    }

    fn delete_node(&mut self, p: usize) {
        if self.dad[p] == NIL {
            return;
        }
        let q = if self.rson[p] == NIL {
            self.lson[p]
        } else if self.lson[p] == NIL {
            self.rson[p]
        } else {
            let mut q = self.lson[p];
            if self.rson[q] != NIL {
                while self.rson[q] != NIL {
                    q = self.rson[q];
                }
                self.rson[self.dad[q]] = self.lson[q];
                self.dad[self.lson[q]] = self.dad[q];
                self.lson[q] = self.lson[p];
                self.dad[self.lson[p]] = q;
            }
            self.rson[q] = self.rson[p];
            self.dad[self.rson[p]] = q;
            q
        };
        self.dad[q] = self.dad[p];
        let d = self.dad[p];
        if self.rson[d] == p {
            self.rson[d] = q;
        } else {
            self.lson[d] = q;
        }
        self.dad[p] = NIL;
    }

    /// Schreibt die obersten `l` Bits von `c` (16-Bit-Wert, linksbündig).
    fn put_code(&mut self, l: u32, c: u32) {
        self.putbuf |= c >> self.putlen;
        self.putlen += l;
        if self.putlen < 8 {
            return;
        }
        self.out.push((self.putbuf >> 8) as u8);
        self.putlen -= 8;
        if self.putlen >= 8 {
            self.out.push(self.putbuf as u8);
            self.putlen -= 8;
            self.putbuf = c << (l - self.putlen);
        } else {
            self.putbuf <<= 8;
        }
    }

    fn encode_char(&mut self, c: usize) {
        // Vom Blatt zur Wurzel: ungerade Knotennummer = rechter Zweig (Bit 1).
        let mut code: u32 = 0;
        let mut bits = 0;
        let mut k = self.huff.prnt[c + T];
        loop {
            code >>= 1;
            bits += 1;
            if k & 1 != 0 {
                code += 0x8000;
            }
            k = self.huff.prnt[k];
            if k == R {
                break;
            }
        }
        self.put_code(bits, code);
        self.huff.update(c);
    }

    fn encode_position(&mut self, c: usize) {
        let i = c >> 6;
        self.put_code(u32::from(P_LEN[i]), u32::from(P_CODE[i]) << 8);
        self.put_code(6, ((c & 0x3f) as u32) << 10);
    }
}

/// Liest Bits, höchstwertiges zuerst.
struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    bits: u32,
}

impl BitReader<'_> {
    fn bits(&mut self, n: u32) -> Result<u32, LzhufError> {
        while self.bits < n {
            let b = *self.data.get(self.pos).ok_or(LzhufError::Truncated)?;
            self.pos += 1;
            self.buf = (self.buf << 8) | u32::from(b);
            self.bits += 8;
        }
        self.bits -= n;
        Ok((self.buf >> self.bits) & ((1 << n) - 1))
    }
}

/// Entpackt einen Block im B2-Format; prüft CRC und Länge.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, LzhufError> {
    if data.len() < HEADER {
        return Err(LzhufError::Truncated);
    }
    let sum = u16::from_le_bytes([data[0], data[1]]);
    if crc16(&data[2..]) != sum {
        return Err(LzhufError::Checksum);
    }
    let size = u32::from_le_bytes([data[2], data[3], data[4], data[5]]) as usize;
    let mut input = BitReader {
        data: &data[HEADER..],
        pos: 0,
        buf: 0,
        bits: 0,
    };

    let mut huff = Huffman::new();
    let mut text = [0u8; N];
    for b in &mut text[..N - F] {
        *b = b' ';
    }
    // Startposition `N - F` wie Decode() in LZHUF.C und wie der Packer
    // (wl2k-go writer.go Zeile 50). wl2k-go startet den Entpacker abweichend
    // bei `N - R` (reader.go Zeile 58, Commit 1d59b0a7). Treffer sind relativ
    // zu `r`: Mit `N - F` liegt das Fenster genau wie beim Packer, also auch
    // bei Packern, die auf das ganze vorbelegte Fenster verweisen (andere
    // Winlink-Programme). Ausgaben von wl2k-go/LZHUF.C fügen vor dem Start nur
    // die F Positionen direkt vor `r` ein und werden mit beiden Werten gleich
    // entpackt (Referenzdaten, Test `roundtrip_leading_spaces`).
    let mut r = N - F;
    // Höchstens 60 Bytes je Bit: Speicher nicht nach der Kopf-Angabe reservieren.
    let mut out = Vec::with_capacity(size.min(data.len().saturating_mul(8)));

    while out.len() < size {
        let c = decode_char(&mut huff, &mut input)?;
        if c < 256 {
            out.push(c as u8);
            text[r] = c as u8;
            r = (r + 1) & (N - 1);
        } else {
            let pos = decode_position(&mut input)?;
            let i = r.wrapping_sub(pos + 1) & (N - 1);
            for k in 0..c - 255 + THRESHOLD {
                let b = text[(i + k) & (N - 1)];
                out.push(b);
                text[r] = b;
                r = (r + 1) & (N - 1);
            }
        }
    }
    if out.len() != size {
        return Err(LzhufError::Length);
    }
    Ok(out)
}

fn decode_char(huff: &mut Huffman, input: &mut BitReader) -> Result<usize, LzhufError> {
    // Von der Wurzel zum Blatt: Bit 0 = kleineres Kind, 1 = größeres.
    let mut c = huff.son[R];
    while c < T {
        c = huff.son[c + input.bits(1)? as usize];
    }
    let c = c - T;
    huff.update(c);
    Ok(c)
}

fn decode_position(input: &mut BitReader) -> Result<usize, LzhufError> {
    let (d_code, d_len) = &D_TABLES;
    // Obere 6 Bit aus der Tabelle, untere 6 Bit direkt.
    let mut i = input.bits(8)?;
    let c = u32::from(d_code[i as usize]) << 6;
    let j = u32::from(d_len[i as usize]);
    for _ in 0..j - 2 {
        i = (i << 1) + input.bits(1)?;
    }
    Ok((c | (i & 0x3f)) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GETTYSBURG: &[u8] = include_bytes!("fixtures/gettysburg.txt");
    const GETTYSBURG_LZH: &[u8] = include_bytes!("fixtures/gettysburg.txt.lzh");
    const PI: &[u8] = include_bytes!("fixtures/pi.txt");
    const PI_LZH: &[u8] = include_bytes!("fixtures/pi.txt.lzh");

    /// Reproduzierbare Pseudo-Zufallsbytes (xorshift64).
    fn noise(len: usize) -> Vec<u8> {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }

    fn text(len: usize) -> Vec<u8> {
        let words = [
            "Winlink ",
            "Packet ",
            "Radio ",
            "OE2WAO ",
            "73 ",
            "de ",
            "QSL ",
            "Mailbox\r\n",
        ];
        let mut out = Vec::new();
        let mut i = 0usize;
        while out.len() < len {
            out.extend_from_slice(words[(i * 7 + i / 3) % words.len()].as_bytes());
            i += 1;
        }
        out.truncate(len);
        out
    }

    /// Setzt die CRC im Kopf passend zu den (veränderten) übrigen Bytes.
    fn fix_crc(mut b: Vec<u8>) -> Vec<u8> {
        let sum = crc16(&b[2..]);
        b[..2].copy_from_slice(&sum.to_le_bytes());
        b
    }

    #[test]
    fn crc16_is_xmodem() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
        assert_eq!(crc16(b""), 0);
    }

    #[test]
    fn roundtrip_empty_short_long_binary() {
        for data in [Vec::new(), b"Hallo".to_vec(), text(50_000), noise(10_000)] {
            let packed = compress(&data);
            assert!(packed.len() >= 6, "Kopf fehlt bei {} Bytes", data.len());
            assert_eq!(&packed[2..6], &(data.len() as u32).to_le_bytes());
            assert_eq!(decompress(&packed).unwrap(), data, "Länge {}", data.len());
        }
        // Text wird tatsächlich kleiner.
        assert!(compress(&text(50_000)).len() < 25_000);
    }

    #[test]
    fn decompress_reference_vectors() {
        assert_eq!(decompress(GETTYSBURG_LZH).unwrap(), GETTYSBURG);
        assert_eq!(decompress(PI_LZH).unwrap(), PI);
    }

    #[test]
    fn compress_matches_reference() {
        assert_eq!(compress(GETTYSBURG), GETTYSBURG_LZH);
        assert_eq!(compress(PI), PI_LZH);
    }

    #[test]
    fn corrupt_input_is_error() {
        let good = GETTYSBURG_LZH.to_vec();
        // Abgeschnitten (auch mitten im Kopf).
        for cut in [0, 1, 2, 5, 6, 7, 100, good.len() - 1] {
            assert!(decompress(&good[..cut]).is_err(), "abgeschnitten bei {cut}");
        }
        // Abgeschnitten, aber mit passender CRC: Datenstrom endet zu früh.
        for cut in [6, 7, 100, good.len() - 1] {
            assert_eq!(
                decompress(&fix_crc(good[..cut].to_vec())),
                Err(LzhufError::Truncated),
                "abgeschnitten mit CRC bei {cut}"
            );
        }
        // Falsche CRC.
        let mut bad = good.clone();
        bad[0] ^= 0x01;
        assert_eq!(decompress(&bad), Err(LzhufError::Checksum));
        // Verändertes Datenbyte.
        let mut bad = good.clone();
        bad[300] ^= 0x40;
        assert_eq!(decompress(&bad), Err(LzhufError::Checksum));
        // Länge im Kopf zu groß (CRC passend).
        let mut big = good.clone();
        big[2..6].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decompress(&fix_crc(big)).is_err());
        // Länge im Kopf zu klein, Schnitt an Zeichengrenze: Anfang des Texts.
        for len in [0u32, 1, 2, 3, 700] {
            let mut short = good.clone();
            short[2..6].copy_from_slice(&len.to_le_bytes());
            assert_eq!(
                decompress(&fix_crc(short)).unwrap(),
                &GETTYSBURG[..len as usize],
                "Länge {len}"
            );
        }
        // Länge im Kopf zu klein, Schnitt mitten in einem Treffer: Fehler.
        for len in [34u32, 35, 36, 43, 44] {
            let mut short = good.clone();
            short[2..6].copy_from_slice(&len.to_le_bytes());
            assert_eq!(
                decompress(&fix_crc(short)),
                Err(LzhufError::Length),
                "Länge {len}"
            );
        }
        // Zufallsbytes mit passender CRC: keine Panik.
        for n in [6, 7, 50, 2000] {
            let mut b = vec![0, 0];
            b.extend_from_slice(&noise(n));
            let _ = decompress(&fix_crc(b));
        }
    }

    #[test]
    fn roundtrip_leading_spaces() {
        // Lange Leerzeichen-Folgen am Anfang treffen das vorbelegte Fenster.
        for spaces in [1500usize, 1990, 2100, 5000] {
            let mut data = vec![b' '; spaces];
            data.extend_from_slice(GETTYSBURG);
            data.extend(std::iter::repeat_n(b' ', spaces));
            assert_eq!(decompress(&compress(&data)).unwrap(), data, "{spaces}");
        }
    }

    #[test]
    fn mutated_input_never_panics() {
        // Einzelne Bytes der Referenz verändert, CRC passend: Ergebnis egal,
        // aber keine Panik und keine Länge über der Kopf-Angabe.
        let good = GETTYSBURG_LZH.to_vec();
        let rnd = noise(2 * 400);
        for k in 0..400 {
            let mut b = good.clone();
            let at = HEADER + usize::from(rnd[2 * k]) * (good.len() - HEADER) / 256;
            b[at] ^= rnd[2 * k + 1] | 1;
            if let Ok(out) = decompress(&fix_crc(b)) {
                assert_eq!(out.len(), GETTYSBURG.len());
            }
        }
    }
}
