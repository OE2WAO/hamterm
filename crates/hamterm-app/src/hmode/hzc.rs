//! Codec „hzc1“ für die Chat-Kompression (siehe `zchat`): LZ77 über ein
//! Fenster aus Wörterbuch + Verbindungsverlauf, kodiert mit **festen**
//! kanonischen Huffman-Tabellen, die beide Seiten beim Start deterministisch
//! aus dem Wörterbuch selbst ableiten. Damit entfällt der Tabellenkopf je
//! Nachricht (Deflate: fest = 8 Bit je Literal, dynamisch = Kopf je Block).
//!
//! Bitstrom (MSB zuerst): Folge von Symbolen aus dem Literal/Länge-Alphabet
//! (0–255 Literal, 256 Nachrichtenende, 257–280 Länge wie Deflate 3–130 mit
//! Zusatzbits), nach jeder Länge ein Abstandssymbol (Deflate-Abstandscodes
//! 1–32768 mit Zusatzbits). Nach dem Nachrichtenende wird mit 0-Bits auf
//! volle Byte aufgefüllt.

use std::collections::BinaryHeap;
use std::sync::OnceLock;

use super::zchat::DICT_V1;

/// Fenster: so weit zurück darf ein Verweis reichen.
pub(super) const WINDOW: usize = 32 * 1024;
/// Kürzester Verweis.
const MIN_MATCH: usize = 3;
/// Längster Verweis (letzter Deflate-Längencode 280 endet bei 130).
const MAX_MATCH: usize = 130;
/// Höchstzahl geprüfter Kandidaten je Position.
const MAX_CHAIN: usize = 128;
/// Längste Codewörter.
const MAX_BITS: usize = 15;
const HASH_BITS: u32 = 15;
const NONE: u32 = u32::MAX;

const EOM: usize = 256;
/// Literal/Länge-Alphabet: 256 Literale, Ende, 24 Längencodes.
pub(super) const NLIT: usize = 281;
/// Abstands-Alphabet.
pub(super) const NDIST: usize = 30;

const LEN_BASE: [u16; 24] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
];
const LEN_EXTRA: [u8; 24] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn len_code(len: usize) -> usize {
    debug_assert!((MIN_MATCH..=MAX_MATCH).contains(&len));
    LEN_BASE
        .iter()
        .rposition(|&b| usize::from(b) <= len)
        .unwrap_or(0)
}

fn dist_code(dist: usize) -> usize {
    debug_assert!((1..=WINDOW).contains(&dist));
    DIST_BASE
        .iter()
        .rposition(|&b| usize::from(b) <= dist)
        .unwrap_or(0)
}

/// Ein Token der Zerlegung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Lit(u8),
    Match { len: u16, dist: u16 },
}

// ---------------------------------------------------------------------------
// Huffman-Tabellen

/// Kanonischer Huffman-Code eines Alphabets.
pub(super) struct Code {
    pub(super) lens: Vec<u8>,
    codes: Vec<u16>,
    /// Anzahl Codewörter je Länge (Index 0 ungenutzt).
    counts: [u16; MAX_BITS + 1],
    /// Symbole sortiert nach (Länge, Symbol).
    sorted: Vec<u16>,
}

impl Code {
    /// Baut aus Häufigkeiten (alle ≥ 1) einen längenbegrenzten kanonischen
    /// Code. Gleichstände werden über die Symbolnummer aufgelöst
    /// (deterministisch auf jeder Plattform).
    fn from_freqs(freqs: &[u64]) -> Code {
        let mut f: Vec<u64> = freqs.iter().map(|&x| x.max(1)).collect();
        loop {
            let lens = huffman_lengths(&f);
            if lens.iter().all(|&l| usize::from(l) <= MAX_BITS) {
                return Code::from_lens(lens);
            }
            // Zu tief: Häufigkeiten stauchen und neu bauen.
            for x in &mut f {
                *x = (*x >> 1).max(1);
            }
        }
    }

    fn from_lens(lens: Vec<u8>) -> Code {
        let mut counts = [0u16; MAX_BITS + 1];
        for &l in &lens {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut next = [0u16; MAX_BITS + 2];
        let mut code = 0u16;
        for bits in 1..=MAX_BITS {
            code = (code + counts[bits - 1]) << 1;
            next[bits] = code;
        }
        // Obige Formel wie RFC 1951 mit counts[0] = 0.
        let mut codes = vec![0u16; lens.len()];
        for (s, &l) in lens.iter().enumerate() {
            if l > 0 {
                codes[s] = next[usize::from(l)];
                next[usize::from(l)] += 1;
            }
        }
        let mut sorted: Vec<u16> = (0..lens.len() as u16)
            .filter(|&s| lens[usize::from(s)] > 0)
            .collect();
        sorted.sort_by_key(|&s| (lens[usize::from(s)], s));
        Code {
            lens,
            codes,
            counts,
            sorted,
        }
    }

    fn put(&self, w: &mut BitWriter, sym: usize) {
        w.put(u32::from(self.codes[sym]), u32::from(self.lens[sym]));
    }

    /// Liest ein Symbol (kanonisch, Bit für Bit wie `puff`); `None` bei
    /// Datenende oder ungültigem Code.
    fn get(&self, r: &mut BitReader) -> Option<usize> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= r.bit()? as i32;
            let count = i32::from(self.counts[len]);
            if code - first < count {
                return Some(usize::from(self.sorted[(index + code - first) as usize]));
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

/// Codelängen eines (nicht begrenzten) Huffman-Baums.
fn huffman_lengths(freqs: &[u64]) -> Vec<u8> {
    use std::cmp::Reverse;
    // Knoten: (Häufigkeit, Nummer); Blätter 0..n, innere Knoten danach.
    let n = freqs.len();
    let mut parent = vec![usize::MAX; 2 * n];
    let mut heap: BinaryHeap<Reverse<(u64, usize)>> = freqs
        .iter()
        .enumerate()
        .map(|(i, &f)| Reverse((f, i)))
        .collect();
    let mut next = n;
    while heap.len() > 1 {
        let Reverse((fa, a)) = heap.pop().expect("Heap");
        let Reverse((fb, b)) = heap.pop().expect("Heap");
        parent[a] = next;
        parent[b] = next;
        heap.push(Reverse((fa + fb, next)));
        next += 1;
    }
    (0..n)
        .map(|i| {
            let mut d = 0u32;
            let mut k = i;
            while parent[k] != usize::MAX {
                k = parent[k];
                d += 1;
            }
            d.min(255) as u8
        })
        .collect()
}

/// Beide Tabellen.
pub(super) struct Tables {
    pub(super) lit: Code,
    pub(super) dist: Code,
}

impl Tables {
    /// Deflate-Festtabelle: Startpunkt der Ableitung.
    fn fixed() -> Tables {
        let lit = (0..NLIT)
            .map(|s| match s {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            })
            .collect();
        Tables {
            lit: Code::from_lens(lit),
            dist: Code::from_lens(vec![5; NDIST]),
        }
    }

    fn lit_bits(&self, b: u8) -> u32 {
        u32::from(self.lit.lens[usize::from(b)])
    }

    fn len_bits(&self, len: usize) -> u32 {
        let c = len_code(len);
        u32::from(self.lit.lens[257 + c]) + u32::from(LEN_EXTRA[c])
    }

    fn dist_bits(&self, dist: usize) -> u32 {
        let c = dist_code(dist);
        u32::from(self.dist.lens[c]) + u32::from(DIST_EXTRA[c])
    }
}

// ---------------------------------------------------------------------------
// Bit-Ein-/Ausgabe (MSB zuerst)

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter {
            out: Vec::new(),
            acc: 0,
            n: 0,
        }
    }

    fn put(&mut self, v: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.acc = (self.acc << 1) | ((v >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                self.out.push(self.acc as u8);
                self.acc = 0;
                self.n = 0;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push((self.acc << (8 - self.n)) as u8);
        }
        self.out
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.data.get(self.pos / 8)?;
        let b = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(u32::from(b))
    }

    fn bits(&mut self, n: u8) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
}

// ---------------------------------------------------------------------------
// Suche (nur Sender)

/// Verlauf mit Hash-Ketten für die Treffersuche.
pub(super) struct Matcher {
    pub(super) buf: Vec<u8>,
    head: Vec<u32>,
    prev: Vec<u32>,
    /// Nächste noch nicht eingetragene Position.
    inserted: usize,
}

fn hash3(b: &[u8]) -> usize {
    let v = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
    (v.wrapping_mul(2_654_435_761) >> (32 - HASH_BITS)) as usize
}

impl Matcher {
    fn new(data: &[u8]) -> Matcher {
        let mut m = Matcher {
            buf: Vec::with_capacity(data.len()),
            head: vec![NONE; 1 << HASH_BITS],
            prev: Vec::new(),
            inserted: 0,
        };
        m.buf.extend_from_slice(data);
        m.insert_upto(m.buf.len());
        m
    }

    /// Neuer Verlauf im Zustand von `other` (Wörterbuch) mit Platz für den
    /// ganzen Verlauf bis zum Neuvorladen (keine Umreservierung später).
    pub(super) fn fresh_from(other: &Matcher) -> Matcher {
        let cap = other.buf.len() + super::zchat::RESET_AFTER + 1024;
        let mut m = Matcher {
            buf: Vec::with_capacity(cap),
            head: Vec::new(),
            prev: Vec::with_capacity(cap),
            inserted: 0,
        };
        m.reset_to(other);
        m
    }

    /// Übernimmt den Zustand von `other` (Wörterbuch), ohne neu zu reservieren.
    pub(super) fn reset_to(&mut self, other: &Matcher) {
        self.buf.clear();
        self.buf.extend_from_slice(&other.buf);
        self.head.clone_from(&other.head);
        self.prev.clear();
        self.prev.extend_from_slice(&other.prev);
        self.inserted = other.inserted;
    }

    /// Trägt alle Positionen `< end` ein, für die drei Byte vorliegen.
    fn insert_upto(&mut self, end: usize) {
        let end = end.min(self.buf.len().saturating_sub(MIN_MATCH - 1));
        if self.prev.len() < self.buf.len() {
            self.prev.resize(self.buf.len(), NONE);
        }
        while self.inserted < end {
            let p = self.inserted;
            let h = hash3(&self.buf[p..]);
            self.prev[p] = self.head[h];
            self.head[h] = p as u32;
            self.inserted += 1;
        }
    }

    /// Hängt `text` an und zerlegt ihn kostenoptimal (bezogen auf `t`).
    fn parse(&mut self, text: &[u8], t: &Tables) -> Vec<Tok> {
        let start = self.buf.len();
        self.buf.extend_from_slice(text);
        let n = text.len();
        // cost[i]: Bits für text[..i]; from[i]: (Länge, Abstand) des letzten Schritts.
        let mut cost = vec![u32::MAX; n + 1];
        let mut from = vec![(0u16, 0u16); n + 1];
        cost[0] = 0;
        let mut best = vec![(u32::MAX, 0u16); MAX_MATCH + 1];
        for i in 0..n {
            let cur = start + i;
            self.insert_upto(cur);
            let base = cost[i];
            let lc = base + t.lit_bits(text[i]);
            if lc < cost[i + 1] {
                cost[i + 1] = lc;
                from[i + 1] = (1, 0);
            }
            let maxlen = (n - i).min(MAX_MATCH);
            if maxlen < MIN_MATCH {
                continue;
            }
            for b in best.iter_mut() {
                *b = (u32::MAX, 0);
            }
            let mut longest = 0usize;
            let mut cand = self.head[hash3(&self.buf[cur..])];
            let mut steps = 0;
            while cand != NONE && steps < MAX_CHAIN {
                let p = cand as usize;
                let dist = cur - p;
                if dist > WINDOW {
                    break;
                }
                let mut l = 0;
                while l < maxlen && self.buf[p + l] == self.buf[cur + l] {
                    l += 1;
                }
                if l >= MIN_MATCH {
                    let dc = t.dist_bits(dist);
                    for b in best.iter_mut().take(l + 1).skip(MIN_MATCH) {
                        if dc < b.0 {
                            *b = (dc, dist as u16);
                        }
                    }
                    longest = longest.max(l);
                }
                cand = self.prev[p];
                steps += 1;
            }
            for (l, &(dc, dist)) in best.iter().enumerate().take(longest + 1).skip(MIN_MATCH) {
                if dc == u32::MAX {
                    continue;
                }
                let c = base + t.len_bits(l) + dc;
                if c < cost[i + l] {
                    cost[i + l] = c;
                    from[i + l] = (l as u16, dist);
                }
            }
        }
        self.insert_upto(self.buf.len());
        // Rückwärts auflösen.
        let mut toks = Vec::new();
        let mut i = n;
        while i > 0 {
            let (l, d) = from[i];
            if d == 0 {
                toks.push(Tok::Lit(text[i - 1]));
                i -= 1;
            } else {
                toks.push(Tok::Match { len: l, dist: d });
                i -= usize::from(l);
            }
        }
        toks.reverse();
        toks
    }
}

// ---------------------------------------------------------------------------
// Modell: Tabellen + Wörterbuch-Index, einmal je Programmlauf

pub(super) struct Model {
    pub(super) tables: Tables,
    pub(super) dict: Matcher,
}

static MODEL: OnceLock<Model> = OnceLock::new();

pub(super) fn model() -> &'static Model {
    MODEL.get_or_init(derive_model)
}

/// Zählt die Token einer Zerlegung des letzten Wörterbuch-Viertels (zeilenweise
/// als Nachrichten, alles davor als Verlauf). Das letzte Viertel enthält die
/// häufigsten Wendungen und kommt Chatzeilen am nächsten (gemessen: bessere
/// Tabellen als mit der zweiten Hälfte oder dem ganzen Wörterbuch).
fn count(t: &Tables) -> (Vec<u64>, Vec<u64>) {
    // +1 je Symbol: jedes Symbol bleibt kodierbar.
    let mut lit = vec![1u64; NLIT];
    let mut dist = vec![1u64; NDIST];
    let half = DICT_V1.len() * 3 / 4;
    let split = DICT_V1[half..]
        .iter()
        .position(|&b| b == b'\r')
        .map_or(half, |p| half + p + 1);
    let mut m = Matcher::new(&DICT_V1[..split]);
    for line in DICT_V1[split..].split_inclusive(|&b| b == b'\r') {
        for tok in m.parse(line, t) {
            match tok {
                Tok::Lit(b) => lit[usize::from(b)] += 1,
                Tok::Match { len, dist: d } => {
                    lit[257 + len_code(usize::from(len))] += 1;
                    dist[dist_code(usize::from(d))] += 1;
                }
            }
        }
        lit[EOM] += 1;
    }
    (lit, dist)
}

fn derive_model() -> Model {
    let mut t = Tables::fixed();
    for _ in 0..2 {
        let (lit, dist) = count(&t);
        t = Tables {
            lit: Code::from_freqs(&lit),
            dist: Code::from_freqs(&dist),
        };
    }
    Model {
        tables: t,
        dict: Matcher::new(DICT_V1),
    }
}

// ---------------------------------------------------------------------------
// Kodieren / Dekodieren einer Nachricht

/// Hängt `text` an den Verlauf von `m` und liefert den Bitstrom.
pub(super) fn encode(m: &mut Matcher, text: &[u8]) -> Vec<u8> {
    let t = &model().tables;
    let mut w = BitWriter::new();
    for tok in m.parse(text, t) {
        match tok {
            Tok::Lit(b) => t.lit.put(&mut w, usize::from(b)),
            Tok::Match { len, dist } => {
                let (len, dist) = (usize::from(len), usize::from(dist));
                let lc = len_code(len);
                t.lit.put(&mut w, 257 + lc);
                w.put(
                    (len - usize::from(LEN_BASE[lc])) as u32,
                    u32::from(LEN_EXTRA[lc]),
                );
                let dc = dist_code(dist);
                t.dist.put(&mut w, dc);
                w.put(
                    (dist - usize::from(DIST_BASE[dc])) as u32,
                    u32::from(DIST_EXTRA[dc]),
                );
            }
        }
    }
    t.lit.put(&mut w, EOM);
    w.finish()
}

/// Dekodiert `data` und hängt das Ergebnis an `buf` (Verlauf). Höchstens
/// `max_out` Byte; `buf` darf höchstens `max_buf` lang werden. Bei Fehler
/// bleibt `buf` unverändert.
pub(super) fn decode(
    buf: &mut Vec<u8>,
    data: &[u8],
    max_out: usize,
    max_buf: usize,
) -> Result<Vec<u8>, String> {
    let start = buf.len();
    let r = decode_into(buf, data, max_out, max_buf);
    match r {
        Ok(()) => Ok(buf[start..].to_vec()),
        Err(e) => {
            buf.truncate(start);
            Err(e)
        }
    }
}

fn decode_into(
    buf: &mut Vec<u8>,
    data: &[u8],
    max_out: usize,
    max_buf: usize,
) -> Result<(), String> {
    const TRUNC: &str = "Chat-Block: Daten unvollständig";
    let t = &model().tables;
    let start = buf.len();
    let mut r = BitReader { data, pos: 0 };
    loop {
        let sym = t.lit.get(&mut r).ok_or(TRUNC)?;
        let add = match sym {
            0..=255 => 1,
            EOM => break,
            _ => {
                let lc = sym - 257;
                usize::from(LEN_BASE[lc]) + r.bits(LEN_EXTRA[lc]).ok_or(TRUNC)? as usize
            }
        };
        if buf.len() - start + add > max_out || buf.len() + add > max_buf {
            return Err("Chat-Block: zu viel Text".into());
        }
        if sym < 256 {
            buf.push(sym as u8);
            continue;
        }
        let dc = t.dist.get(&mut r).ok_or(TRUNC)?;
        let dist = usize::from(DIST_BASE[dc]) + r.bits(DIST_EXTRA[dc]).ok_or(TRUNC)? as usize;
        if dist > WINDOW || dist > buf.len() {
            return Err(format!("Chat-Block: Abstand {dist} außerhalb des Fensters"));
        }
        for _ in 0..add {
            let b = buf[buf.len() - dist];
            buf.push(b);
        }
    }
    // Nur Auffüll-Nullen bis zum Byte-Ende erlaubt.
    let total = data.len() * 8;
    if total - r.pos >= 8 {
        return Err("Chat-Block: Daten nach dem Ende".into());
    }
    while r.pos < total {
        if r.bit() != Some(0) {
            return Err("Chat-Block: Auffüllung ungleich 0".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_complete_prefix_codes() {
        let t = &model().tables;
        for c in [&t.lit, &t.dist] {
            let kraft: f64 = c.lens.iter().map(|&l| 0.5f64.powi(i32::from(l))).sum();
            assert!((kraft - 1.0).abs() < 1e-9, "Kraft {kraft}");
            assert!(c.lens.iter().all(|&l| (1..=MAX_BITS as u8).contains(&l)));
        }
    }

    #[test]
    fn len_and_dist_codes_cover_range() {
        for l in MIN_MATCH..=MAX_MATCH {
            let c = len_code(l);
            assert!(l - usize::from(LEN_BASE[c]) < 1 << LEN_EXTRA[c]);
        }
        for d in 1..=WINDOW {
            let c = dist_code(d);
            assert!(d - usize::from(DIST_BASE[c]) < 1 << DIST_EXTRA[c]);
        }
    }

    /// Misst die Ableitung (Ausgabe mit `--nocapture`).
    #[test]
    fn derive_time() {
        let t0 = std::time::Instant::now();
        let m = derive_model();
        println!("derive_model: {} ms", t0.elapsed().as_millis());
        assert_eq!(m.tables.lit.lens, model().tables.lit.lens);
    }
}
