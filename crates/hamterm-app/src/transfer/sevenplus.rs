//! 7plus-v2.x-Codec (DG1BBQ, Format von v2.25): Kodieren in Teile,
//! Teile in rohem Mailtext finden und dekodieren. Reiner Codec ohne I/O;
//! alles auf Byte-Ebene (Codezeichen 0x80..0xFC), nie als UTF-8-Text.
//! Formatwerte siehe `docs/protokolle/7plus.md` und `tools/ref7plus.py`.

/// Standard-Zeilen je Teil (138 × 62 = 8556 B).
pub const DEFAULT_BLOCK_LINES: u16 = 138;
/// Höchstens 512 Zeilen je Teil (Zeilennummer 9 Bit).
pub const MAX_BLOCK_LINES: u16 = 512;
/// Höchstens 255 Teile.
pub const MAX_PARTS: u16 = 255;
/// Nutzbytes je Codezeile.
pub const LINE_BYTES: usize = 62;
/// Größte mit 7plus versendbare Datei: 255 × 512 × 62 Byte.
pub const MAX_SIZE: u64 = MAX_PARTS as u64 * MAX_BLOCK_LINES as u64 * LINE_BYTES as u64;

/// Zeichen einer Codezeile (64 Daten + 3 Nummer/CRC1 + 2 CRC2).
const LINE_CHARS: usize = 69;
/// Marker vor dem Erweiterungszeichen in Start-, Langnamen- und Stopzeile.
const MARKER: [u8; 3] = [0xB0, 0xB1, 0xB2];
/// Erweiterungszeichen: Langnamen-Variante bzw. nur 8.3.
const EXT_LONG: u8 = b'*';
const EXT_SHORT: u8 = 0xDB;
const GO: &[u8] = b" go_7+. ";
const STOP: &[u8] = b" stop_7+.";
/// Längster Originalname in der Langnamenzeile.
const MAX_LONG_NAME: usize = 60;

const CODE: [u8; 216] = {
    let mut t = [0u8; 216];
    let mut i = 0;
    let mut b: u16 = 0x21;
    while b <= 0xFC {
        if b != 0x2A && b != 0x7F && b != 0x91 && b != 0x93 {
            t[i] = b as u8;
            i += 1;
        }
        b += 1;
    }
    t
};

/// Umkehrung von `CODE`; 255 = kein Codezeichen.
const DECODE: [u8; 256] = {
    let mut t = [255u8; 256];
    let mut i = 0;
    while i < 216 {
        t[CODE[i] as usize] = i as u8;
        i += 1;
    }
    t
};

const CRC_TABLE: [u16; 256] = {
    const B: [u16; 8] = [
        0x9188, 0x48C4, 0x2462, 0x1231, 0x8108, 0x4084, 0x2042, 0x1021,
    ];
    let mut t = [0u16; 256];
    let mut n = 0;
    while n < 256 {
        let mut r = 0u16;
        let mut m = 0;
        while m < 8 {
            if n & (0x80 >> m) != 0 {
                r ^= B[m];
            }
            m += 1;
        }
        t[n] = r;
        n += 1;
    }
    t
};

/// Die 216 Codezeichen (radix 216): `0x21..0x29, 0x2B..0x7E, 0x80..0x90,
/// 0x92, 0x94..0xFC`.
pub fn code_table() -> &'static [u8; 216] {
    &CODE
}

/// `b` ist eines der 216 Codezeichen.
pub fn is_code_char(b: u8) -> bool {
    DECODE[usize::from(b)] != 255
}

/// 7plus-CRC fortschreiben: `crc = T[crc >> 8] ^ (((crc & 0xFF) << 8) | b)`,
/// Start 0. Eigene Tabelle aus 7plus, nicht `autobin::crc_thp`.
pub fn crc16(crc: u16, data: &[u8]) -> u16 {
    data.iter().fold(crc, |crc, &b| {
        CRC_TABLE[usize::from(crc >> 8)] ^ (((crc & 0xFF) << 8) | u16::from(b))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncodeOpts {
    /// Zeilen je Teil, 1..=512 (Standard 138).
    pub block_lines: u16,
    /// Langnamen-Variante (`*`, Zusatzzeile in Teil 1); `false` = `0xDB`,
    /// nur für Tests/Lesen.
    pub extended: bool,
}

impl Default for EncodeOpts {
    fn default() -> Self {
        EncodeOpts {
            block_lines: DEFAULT_BLOCK_LINES,
            extended: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedPart {
    pub number: u16,
    pub parts: u16,
    /// Fertiger 7plus-Text, Zeilenende `\n`, endet mit `\n`.
    pub bytes: Vec<u8>,
}

/// CRC2 (rückwärts über Index 66..0, `& 0x7FFF`) an 67 Zeichen anhängen.
fn push_crc2(line: &mut Vec<u8>) {
    debug_assert_eq!(line.len(), 67);
    let mut c = 0u16;
    for &b in line.iter().rev() {
        c = crc16(c, &[b]);
    }
    let c = c & 0x7FFF;
    line.push(CODE[usize::from(c % 216)]);
    line.push(CODE[usize::from(c / 216)]);
}

/// Mini-CRC einer Sonderzeile über die ersten 66 Zeichen.
fn mini_crc(prefix: &[u8]) -> u8 {
    CODE[usize::from(crc16(0, prefix) % 216)]
}

/// Sonderzeile (Start, Langname, Stop) aus 66 Zeichen: Mini-CRC + CRC2.
pub(crate) fn special_line(prefix: Vec<u8>) -> Vec<u8> {
    debug_assert_eq!(prefix.len(), 66);
    let mut l = prefix;
    let m = mini_crc(&l);
    l.push(m);
    push_crc2(&mut l);
    l
}

/// Eine Codezeile aus höchstens 62 Bytes (Rest mit 0 aufgefüllt).
fn encode_line(group: &[u8], lineno: u16) -> Vec<u8> {
    let mut g = [0u8; LINE_BYTES];
    g[..group.len()].copy_from_slice(group);
    let mut out = Vec::with_capacity(LINE_CHARS);
    for blk in g.chunks(31) {
        let mut af = [0u32; 8];
        for (j, v) in af.iter_mut().enumerate() {
            let n = if j < 7 { 4 } else { 3 };
            *v = blk[j * 4..j * 4 + n]
                .iter()
                .fold(0u32, |a, &b| (a << 8) | u32::from(b));
        }
        af[7] |= (af[6] & 127) << 24;
        af[6] = (af[6] >> 7) | ((af[5] & 63) << 25);
        af[5] = (af[5] >> 6) | ((af[4] & 31) << 26);
        af[4] = (af[4] >> 5) | ((af[3] & 15) << 27);
        af[3] = (af[3] >> 4) | ((af[2] & 7) << 28);
        af[2] = (af[2] >> 3) | ((af[1] & 3) << 29);
        af[1] = (af[1] >> 2) | ((af[0] & 1) << 30);
        af[0] >>= 1;
        for mut v in af {
            for _ in 0..3 {
                out.push(CODE[(v % 216) as usize]);
                v /= 216;
            }
            out.push(CODE[v as usize]);
        }
    }
    let cs = u32::from(crc16(0, &out) & 0x3FFF);
    let mut v = (u32::from(lineno & 0x1FF) << 14) | cs;
    for _ in 0..2 {
        out.push(CODE[(v % 216) as usize]);
        v /= 216;
    }
    out.push(CODE[v as usize]);
    push_crc2(&mut out);
    out
}

/// Originalname für die Langnamenzeile: nicht Latin-1-darstellbare Zeichen,
/// Steuerzeichen (< 0x20) und `/` → `_`, höchstens 60 Zeichen (kurze Endung bleibt erhalten).
fn long_name_bytes(name: &str) -> Vec<u8> {
    let b: Vec<u8> = name
        .chars()
        .map(|c| match c as u32 {
            0x2F => b'_',
            v if v < 0x20 => b'_',
            v if v < 256 => v as u8,
            _ => b'_',
        })
        .collect();
    if b.len() <= MAX_LONG_NAME {
        return b;
    }
    let ext = match b.iter().rposition(|&c| c == b'.') {
        Some(i) if i > 0 && b.len() - i <= 16 => &b[i..],
        _ => &[][..],
    };
    let mut out = b[..MAX_LONG_NAME - ext.len()].to_vec();
    out.extend_from_slice(ext);
    out
}

/// Kodiert `data` in 7plus-Teile (immer `\n` als Zeilenende). `name` ist
/// der Originalname (ohne Pfad), daraus werden 8.3-Name und Langname
/// gebildet; `dos_time` steht in der Stopzeile (0 = unbekannt).
/// Fehler: leere Daten, > 255 Teile, block_lines außerhalb 1..=512.
pub fn encode(
    data: &[u8],
    name: &str,
    dos_time: u32,
    o: &EncodeOpts,
) -> Result<Vec<EncodedPart>, String> {
    if data.is_empty() {
        return Err("7plus: leere Datei".into());
    }
    if !(1..=MAX_BLOCK_LINES).contains(&o.block_lines) {
        return Err(format!(
            "7plus: {} Zeilen je Teil (erlaubt 1 bis {MAX_BLOCK_LINES})",
            o.block_lines
        ));
    }
    let size = data.len();
    let bs = (usize::from(o.block_lines) * LINE_BYTES).min(size);
    let parts = size.div_ceil(bs);
    if parts > usize::from(MAX_PARTS) {
        return Err(format!(
            "7plus: {parts} Teile (höchstens {MAX_PARTS}), mehr Zeilen je Teil wählen"
        ));
    }
    let lines_hex = bs.div_ceil(LINE_BYTES);
    let (stem, ext) = dos_name(name);
    let stem_up = stem.to_ascii_uppercase();
    let name83 = if ext.is_empty() {
        stem_up.clone()
    } else {
        format!("{stem_up}.{}", ext.to_ascii_uppercase())
    };
    let mut out = Vec::with_capacity(parts);
    for (idx, chunk) in data.chunks(bs).enumerate() {
        let part = idx + 1;
        let cur = if part == parts && parts > 1 {
            chunk.len().div_ceil(LINE_BYTES) * LINE_BYTES
        } else {
            bs
        };
        let chars = cur.div_ceil(LINE_BYTES) * 64;
        let mut h = format!(
            " go_7+. {part:03} of {parts:03} {name83:<12} {size:07} {chars:04X} {lines_hex:03X} (7PLUS v2.2) "
        )
        .into_bytes();
        h.extend_from_slice(&MARKER);
        h.push(if o.extended { EXT_LONG } else { EXT_SHORT });
        let mut lines = vec![special_line(h)];
        if part == 1 && o.extended {
            let mut l = vec![b'/'; 62];
            let nb = long_name_bytes(name);
            l[1..1 + nb.len()].copy_from_slice(&nb);
            l.extend_from_slice(&MARKER);
            l.push(EXT_LONG);
            lines.push(special_line(l));
        }
        for (n, g) in chunk.chunks(LINE_BYTES).enumerate() {
            lines.push(encode_line(g, n as u16));
        }
        let stop = if parts > 1 {
            format!(" stop_7+. ({stem_up}.P{part:02X}/{parts:02X}) [{dos_time:X}]")
        } else {
            format!(" stop_7+. ({stem_up}.7PL) [{dos_time:X}]")
        };
        let mut l = stop.into_bytes();
        l.resize(62, b' ');
        l.extend_from_slice(&MARKER);
        l.push(EXT_SHORT);
        lines.push(special_line(l));
        let mut bytes = Vec::with_capacity(lines.len() * (LINE_CHARS + 1));
        for l in lines {
            bytes.extend_from_slice(&l);
            bytes.push(b'\n');
        }
        out.push(EncodedPart {
            number: part as u16,
            parts: parts as u16,
            bytes,
        });
    }
    Ok(out)
}

/// 8.3-Name wie 7plus `build_DOS_name`: (Stamm ≤ 8, Endung ≤ 3), klein;
/// Zeichen < 32 oder > 126 sowie `` <>=,';:*?&[]{}|^()/.\"~+@`` → `_`.
/// Die Endung beginnt nach dem letzten Punkt; ein leerer Stamm wird `_`.
pub fn dos_name(original: &str) -> (String, String) {
    fn clean(s: &str, max: usize) -> String {
        s.chars()
            .take(max)
            .map(|c| {
                let v = c as u32;
                if !(32..=126).contains(&v) || " <>=,';:*?&[]{}|^()/.\\\"~+@".contains(c) {
                    '_'
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect()
    }
    let (stem, ext) = match original.rfind('.') {
        Some(i) => (&original[..i], &original[i + 1..]),
        None => (original, ""),
    };
    let mut stem = clean(stem, 8);
    if stem.is_empty() {
        stem.push('_');
    }
    (stem, clean(ext, 3))
}

/// Betreff einer 7plus-Mail: `HALLO.TXT 01/05 7+` (Teil/Teile hex).
pub fn subject(name83_upper: &str, part: u16, parts: u16) -> String {
    format!("{name83_upper} {part:02X}/{parts:02X} 7+")
}

/// Zeilen je Teil und Teilezahl für `size` Byte: beginnt mit
/// `requested_lines` (auf 1..=512 begrenzt) und erhöht die Zeilen, bis
/// höchstens 255 Teile entstehen. Bei kleinen Dateien sind die Zeilen die
/// tatsächlich benötigten (wie `%03X` im Kopf). Fehler über 8 094 720 B.
pub fn plan(size: u64, requested_lines: u16) -> Result<(u16, u16), String> {
    if size == 0 {
        return Err("7plus: leere Datei".into());
    }
    if size > MAX_SIZE {
        return Err(format!(
            "7plus: Datei zu groß ({size} Byte, höchstens {MAX_SIZE})"
        ));
    }
    let lb = LINE_BYTES as u64;
    let min_lines = size.div_ceil(u64::from(MAX_PARTS) * lb);
    let lines = u64::from(requested_lines.clamp(1, MAX_BLOCK_LINES))
        .max(min_lines)
        .min(size.div_ceil(lb));
    let parts = size.div_ceil(lines * lb);
    Ok((lines as u16, parts as u16))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartHeader {
    pub part: u16,
    pub parts: u16,
    /// 8.3-Name wie im Kopf (GROSS).
    pub name83: String,
    pub size: u64,
    /// Zeichen in diesem Teil (`%04X`).
    pub chars_hex: u16,
    /// Zeilen je vollem Teil (`%03X`, in allen Teilen gleich).
    pub lines_hex: u16,
    /// `*` im Kopf: Langnamenzeile folgt in Teil 1.
    pub extended: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedPart {
    pub header: PartHeader,
    /// Originalname aus der Langnamenzeile (nur bei gültiger Mini-CRC).
    pub long_name: Option<String>,
    /// DOS-Zeit aus der Stopzeile (nur bei gültiger Mini-CRC).
    pub timestamp: Option<u32>,
    /// Nur Zeilen mit gültiger CRC1, je Zeilennummer die erste.
    pub lines: Vec<(u16, [u8; 62])>,
    /// Codezeilen mit falscher CRC1 oder unzulässigen Zeichen.
    pub bad_lines: u32,
    /// Stopzeile gefunden.
    pub complete_stop: bool,
}

/// Zeilen ohne Zeilenende (CR, LF oder CRLF), jeweils mit Anfangs- und
/// Endposition (Ende ohne Zeilenende).
fn split_lines(raw: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < raw.len() {
        match raw[i] {
            b'\r' => {
                out.push((start, i));
                if raw.get(i + 1) == Some(&b'\n') {
                    i += 1;
                }
                start = i + 1;
            }
            b'\n' => {
                out.push((start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    if start < raw.len() {
        out.push((start, raw.len()));
    }
    out
}

/// Findet alle Teile (Startzeile `" go_7+. "` bis Stopzeile `" stop_7+."`
/// einschließlich, ohne deren Zeilenende) in rohen Bytes (CR/LF/CRLF).
/// Fehlt die Stopzeile, endet der Teil vor der nächsten Startzeile bzw. am
/// Ende der Daten (`decode_part` meldet dann `complete_stop == false`).
pub fn find_parts(raw: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut open: Option<(usize, usize)> = None;
    for (s, e) in split_lines(raw) {
        let l = &raw[s..e];
        if l.starts_with(GO) {
            if let Some((a, b)) = open {
                out.push(&raw[a..b]);
            }
            open = Some((s, e));
        } else if let Some((a, _)) = open {
            open = Some((a, e));
            if l.starts_with(STOP) {
                out.push(&raw[a..e]);
                open = None;
            }
        }
    }
    if let Some((a, b)) = open {
        out.push(&raw[a..b]);
    }
    out
}

/// Prüft die Mini-CRC einer Sonderzeile: `B0 B1 B2` + Erweiterungszeichen,
/// danach das Prüfzeichen über alles davor. Liefert die Markerposition
/// (erstes Vorkommen; Start- und Stopzeile enthalten davor nur ASCII).
fn check_special(line: &[u8]) -> Option<usize> {
    let p = line.windows(3).position(|w| w == MARKER)?;
    check_special_at(line, p).then_some(p)
}

/// Wie `check_special`, aber mit Marker an fester Position `p`
/// (Langnamenzeile: 62, der Name davor darf `°±²` enthalten).
fn check_special_at(line: &[u8], p: usize) -> bool {
    line.get(p..p + 3) == Some(&MARKER[..])
        && line
            .get(p + 4)
            .is_some_and(|&m| mini_crc(&line[..p + 4]) == m)
}

fn latin1_string(b: &[u8]) -> String {
    b.iter().map(|&c| char::from(c)).collect()
}

/// Startzeile (ohne Zeilenende) prüfen (Mini-CRC) und lesen; `None` =
/// keine gültige 7plus-Startzeile.
pub fn parse_start_line(line: &[u8]) -> Option<PartHeader> {
    if !line.starts_with(GO) {
        return None;
    }
    parse_header(line)
}

fn parse_header(line: &[u8]) -> Option<PartHeader> {
    let p = check_special(line)?;
    let ext = line[p + 3];
    let text = std::str::from_utf8(&line[GO.len()..p]).ok()?;
    let f: Vec<&str> = text.split_ascii_whitespace().collect();
    if f.len() < 7 || f[1] != "of" {
        return None;
    }
    Some(PartHeader {
        part: f[0].parse().ok()?,
        parts: f[2].parse().ok()?,
        name83: f[3].to_string(),
        size: f[4].parse().ok()?,
        chars_hex: u16::from_str_radix(f[5], 16).ok()?,
        lines_hex: u16::from_str_radix(f[6], 16).ok()?,
        extended: ext == EXT_LONG,
    })
}

/// Eine Codezeile dekodieren: (Zeilennummer, 62 Bytes), wenn alle Zeichen
/// gültig sind und die CRC1 stimmt.
fn decode_line(line: &[u8]) -> Option<(u16, [u8; 62])> {
    if line.len() < 67 {
        return None;
    }
    let mut d = [0u32; 67];
    for (o, &c) in d.iter_mut().zip(line) {
        let v = DECODE[usize::from(c)];
        if v == 255 {
            return None;
        }
        *o = u32::from(v);
    }
    let cs = d[64] + 216 * d[65] + 46656 * d[66];
    if u32::from(crc16(0, &line[..64]) & 0x3FFF) != cs & 0x3FFF {
        return None;
    }
    let lineno = (cs >> 14) as u16;
    let mut out = [0u8; 62];
    for (i, grp) in d[..64].chunks(32).enumerate() {
        let mut af = [0u32; 8];
        for (k, v) in af.iter_mut().enumerate() {
            let q = &grp[k * 4..k * 4 + 4];
            let x = ((u64::from(q[3]) * 216 + u64::from(q[2])) * 216 + u64::from(q[1])) * 216
                + u64::from(q[0]);
            *v = x as u32;
        }
        let a = af;
        let w = [
            (a[0] << 1) | (a[1] >> 30),
            (a[1] << 2) | (a[2] >> 29),
            (a[2] << 3) | (a[3] >> 28),
            (a[3] << 4) | (a[4] >> 27),
            (a[4] << 5) | (a[5] >> 26),
            (a[5] << 6) | (a[6] >> 25),
            (a[6] << 7) | (a[7] >> 24),
            a[7] << 8,
        ];
        let dst = &mut out[i * 31..(i + 1) * 31];
        for (j, v) in w.iter().enumerate() {
            let be = v.to_be_bytes();
            let n = if j < 7 { 4 } else { 3 };
            dst[j * 4..j * 4 + n].copy_from_slice(&be[..n]);
        }
    }
    Some((lineno, out))
}

/// Zeitstempel aus `" stop_7+. (...) [hex]"`.
fn parse_stop_time(line: &[u8]) -> Option<u32> {
    let a = line.iter().position(|&c| c == b'[')?;
    let b = a + line[a..].iter().position(|&c| c == b']')?;
    u32::from_str_radix(std::str::from_utf8(&line[a + 1..b]).ok()?, 16).ok()
}

/// Dekodiert einen Teil (Text vor der Startzeile wird übersprungen). Die
/// Startzeile wird über die Mini-CRC geprüft, sonst Fehler
/// "Kopfzeile beschädigt". CRC2 wird nicht verlangt.
pub fn decode_part(part: &[u8]) -> Result<DecodedPart, String> {
    let lines = split_lines(part);
    let start = lines
        .iter()
        .position(|&(s, e)| part[s..e].starts_with(GO))
        .ok_or_else(|| "keine 7plus-Startzeile".to_string())?;
    let (s, e) = lines[start];
    let header = parse_header(&part[s..e]).ok_or_else(|| "Kopfzeile beschädigt".to_string())?;
    let mut rest = lines[start + 1..]
        .iter()
        .map(|&(s, e)| &part[s..e])
        .filter(|l| !l.is_empty())
        .peekable();
    let mut long_name = None;
    if header.extended && header.part == 1 {
        // Langnamenzeile: beginnt mit '/', Marker + '*' an Position 62.
        if let Some(l) = rest.next_if(|l| {
            l.starts_with(b"/") && l.get(62..66) == Some(&[0xB0, 0xB1, 0xB2, EXT_LONG][..])
        }) {
            if check_special_at(l, LINE_BYTES) {
                let n: Vec<u8> = l[1..]
                    .iter()
                    .take_while(|&&c| c != b'/')
                    .take(MAX_LONG_NAME)
                    .copied()
                    .collect();
                if !n.is_empty() {
                    long_name = Some(latin1_string(&n));
                }
            }
        }
    }
    let mut out = DecodedPart {
        header,
        long_name,
        timestamp: None,
        lines: Vec::new(),
        bad_lines: 0,
        complete_stop: false,
    };
    for l in rest {
        if l.starts_with(STOP) {
            out.complete_stop = true;
            if check_special(l).is_some() {
                out.timestamp = parse_stop_time(l);
            }
            break;
        }
        if l.starts_with(b" ") {
            continue;
        }
        let l = &l[..l.len().min(LINE_CHARS)];
        match decode_line(l) {
            Some((n, d)) => {
                if !out.lines.iter().any(|(m, _)| *m == n) {
                    out.lines.push((n, d));
                }
            }
            None => out.bad_lines += 1,
        }
    }
    Ok(out)
}

/// Erwartete Codezeilen eines Teils: `lines_hex` für Teile vor dem letzten,
/// beim letzten der Rest `ceil((size - (parts-1)·lines_hex·62) / 62)`.
pub fn expected_lines(h: &PartHeader) -> u16 {
    if h.part < h.parts {
        return h.lines_hex;
    }
    let before = u64::from(h.parts.saturating_sub(1)) * u64::from(h.lines_hex) * LINE_BYTES as u64;
    let rest = h.size.saturating_sub(before);
    u16::try_from(rest.div_ceil(LINE_BYTES as u64)).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HALLO: &[u8] = include_bytes!("../../tests/fixtures/7plus/hallo.7pl");
    const BYTE256: &[u8] = include_bytes!("../../tests/fixtures/7plus/byte256.7pl");
    const MULTI1: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p01");
    const MULTI2: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p02");
    /// DOS-Zeit 2024-05-17 13:45:30 (aus `ref7plus.dos_time`).
    const TS: u32 = 0x58B1_6DAF;

    fn lines(b: &[u8]) -> Vec<&[u8]> {
        b.split(|&c| c == b'\n').filter(|l| !l.is_empty()).collect()
    }

    fn stop_text(text: &str) -> Vec<u8> {
        let mut v = text.as_bytes().to_vec();
        v.resize(62, b' ');
        v
    }

    /// Setzt alle Teile über `expected_lines` zusammen (wie der spätere
    /// Empfänger): Zeile n von Teil p liegt bei ((p-1)·lines_hex + n)·62.
    fn assemble(parts: &[DecodedPart]) -> Vec<u8> {
        let h0 = &parts[0].header;
        let mut out = vec![0u8; h0.size as usize + LINE_BYTES];
        for p in parts {
            let h = &p.header;
            let n = expected_lines(h);
            assert_eq!(p.lines.len(), usize::from(n), "Teil {}", h.part);
            for (no, data) in &p.lines {
                let off = (usize::from(h.part - 1) * usize::from(h.lines_hex) + usize::from(*no))
                    * LINE_BYTES;
                out[off..off + LINE_BYTES].copy_from_slice(data);
            }
        }
        out.truncate(h0.size as usize);
        out
    }

    #[test]
    fn code_table_has_216_unique_values_in_order() {
        let t = code_table();
        assert_eq!(t.len(), 216);
        assert_eq!(t[0], 0x21);
        assert_eq!(t[9], 0x2B);
        assert_eq!(t[93], 0x80);
        assert_eq!(t[110], 0x92);
        assert_eq!(t[111], 0x94);
        assert_eq!(t[215], 0xFC);
        assert!(t.windows(2).all(|w| w[0] < w[1]), "aufsteigend, eindeutig");
        assert!(!t.contains(&b'*') && !t.contains(&0x91) && !t.contains(&0x93));
    }

    #[test]
    fn crc16_matches_ref() {
        // Wert aus `python -I tools/gen_7plus_fixtures.py` (ref7plus.crc_buf).
        assert_eq!(crc16(0, b"123456789"), 0xBEEF);
        // Fortschreiben in Stücken ergibt dasselbe.
        assert_eq!(crc16(crc16(0, b"1234"), b"56789"), 0xBEEF);
    }

    #[test]
    fn encode_hallo_matches_fixture() {
        let parts = encode(b"Hallo\n", "hallo.txt", TS, &EncodeOpts::default()).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!((parts[0].number, parts[0].parts), (1, 1));
        assert_eq!(parts[0].bytes, HALLO);
        let l = lines(&parts[0].bytes);
        assert_eq!(l.len(), 4);
        assert!(l.iter().all(|x| x.len() == 69));
        assert_eq!(
            &l[0][..62],
            b" go_7+. 001 of 001 HALLO.TXT    0000006 0040 001 (7PLUS v2.2) "
        );
        assert_eq!(&l[0][62..], &[0xB0, 0xB1, 0xB2, 0x2A, 0x52, 0x55, 0x5C]);
        assert!(l[1].starts_with(b"/hallo.txt//"));
        assert_eq!(&l[1][62..], &[0xB0, 0xB1, 0xB2, 0x2A, 0x57, 0x78, 0x9A]);
        assert_eq!(
            &l[2][..8],
            &[0x48, 0xD3, 0x57, 0x5E, 0xC5, 0x56, 0x50, 0x50]
        );
        assert!(l[2][8..64].iter().all(|&c| c == 0x21));
        assert_eq!(&l[2][64..], &[0x86, 0x63, 0x21, 0x57, 0xA9]);
        assert_eq!(
            &l[3][..62],
            &stop_text(" stop_7+. (HALLO.7PL) [58B16DAF]")[..]
        );
        assert_eq!(&l[3][62..], &[0xB0, 0xB1, 0xB2, 0xDB, 0x4A, 0x37, 0xBA]);
    }

    #[test]
    fn encode_byte256_matches_fixture() {
        let data: Vec<u8> = (0..=255).collect();
        let parts = encode(&data, "byte256.bin", TS, &EncodeOpts::default()).unwrap();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].bytes, BYTE256);
        let l = lines(&parts[0].bytes);
        assert_eq!(l.len(), 2 + 5 + 1, "Start, Langname, 5 Daten, Stop");
        assert_eq!(
            &l[0][..62],
            b" go_7+. 001 of 001 BYTE256.BIN  0000256 0140 005 (7PLUS v2.2) "
        );
        assert_eq!(&l[0][62..], &[0xB0, 0xB1, 0xB2, 0x2A, 0xBD, 0xD3, 0x76]);
        assert_eq!(
            &l[7][..62],
            &stop_text(" stop_7+. (BYTE256.7PL) [58B16DAF]")[..]
        );
        assert_eq!(&l[7][62..], &[0xB0, 0xB1, 0xB2, 0xDB, 0xC8, 0x2D, 0x2C]);
    }

    #[test]
    fn encode_multi_matches_fixtures() {
        let data: Vec<u8> = (0..200).collect();
        let o = EncodeOpts {
            block_lines: 2,
            extended: false,
        };
        let parts = encode(&data, "multi.bin", TS, &o).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!((parts[1].number, parts[1].parts), (2, 2));
        assert_eq!(parts[0].bytes, MULTI1);
        assert_eq!(parts[1].bytes, MULTI2);
        let l1 = lines(&parts[0].bytes);
        assert_eq!(
            &l1[0][..62],
            b" go_7+. 001 of 002 MULTI.BIN    0000200 0080 002 (7PLUS v2.2) "
        );
        assert_eq!(&l1[0][62..], &[0xB0, 0xB1, 0xB2, 0xDB, 0x4D, 0xD3, 0x89]);
        let l2 = lines(&parts[1].bytes);
        let stop = l2.last().unwrap();
        assert_eq!(
            &stop[..62],
            &stop_text(" stop_7+. (MULTI.P02/02) [58B16DAF]")[..]
        );
        assert_eq!(&stop[62..], &[0xB0, 0xB1, 0xB2, 0xDB, 0xCA, 0x50, 0x84]);
    }

    #[test]
    fn encode_rejects_empty_and_over_255_parts() {
        let o = EncodeOpts::default();
        assert!(encode(b"", "x.bin", 0, &o).is_err());
        // 256 Teile zu je 1 Zeile.
        let o1 = EncodeOpts {
            block_lines: 1,
            extended: true,
        };
        assert!(encode(&[0u8; 255 * 62], "x.bin", 0, &o1).is_ok());
        assert!(encode(&[0u8; 255 * 62 + 1], "x.bin", 0, &o1).is_err());
        for bad in [0u16, 513] {
            let ob = EncodeOpts {
                block_lines: bad,
                extended: true,
            };
            assert!(encode(b"x", "x.bin", 0, &ob).is_err(), "{bad}");
        }
    }

    #[test]
    fn dos_name_rules() {
        assert_eq!(
            dos_name("Mein Bild (1).JPEG"),
            ("mein_bil".to_string(), "jpe".to_string())
        );
        assert_eq!(
            dos_name("a.b.tar.gz"),
            ("a_b_tar".to_string(), "gz".to_string())
        );
        assert_eq!(dos_name("ÄÖ.txt"), ("__".to_string(), "txt".to_string()));
        assert_eq!(dos_name("README"), ("readme".to_string(), String::new()));
    }

    #[test]
    fn subject_format() {
        assert_eq!(subject("HALLO.TXT", 1, 5), "HALLO.TXT 01/05 7+");
        assert_eq!(subject("HALLO.TXT", 10, 15), "HALLO.TXT 0A/0F 7+");
    }

    #[test]
    fn plan_rules() {
        assert_eq!(plan(100_000, 138), Ok((138, 12)));
        // 2 000 000 B passen schon mit 138 Zeilen in 234 Teile.
        assert_eq!(plan(2_000_000, 138), Ok((138, 234)));
        // Mit 20 Zeilen wären es 1613 Teile: Zeilen werden erhöht.
        let (l, p) = plan(2_000_000, 20).unwrap();
        assert!(l > 20 && p <= 255, "{l} {p}");
        assert_eq!((l, p), (127, 255));
        assert_eq!(plan(MAX_SIZE, 138), Ok((512, 255)));
        assert!(plan(MAX_SIZE + 1, 138).is_err());
        assert!(plan(9_000_000, 138).is_err());
        assert!(plan(0, 138).is_err());
    }

    #[test]
    fn decode_hallo() {
        let d = decode_part(HALLO).unwrap();
        assert_eq!(
            d.header,
            PartHeader {
                part: 1,
                parts: 1,
                name83: "HALLO.TXT".into(),
                size: 6,
                chars_hex: 0x40,
                lines_hex: 1,
                extended: true,
            }
        );
        assert_eq!(d.long_name.as_deref(), Some("hallo.txt"));
        assert_eq!(d.timestamp, Some(TS));
        assert_eq!(d.bad_lines, 0);
        assert!(d.complete_stop);
        assert_eq!(expected_lines(&d.header), 1);
        assert_eq!(assemble(&[d]), b"Hallo\n");
    }

    #[test]
    fn decode_tolerates_cr_lf_crlf() {
        for eol in [&b"\r"[..], &b"\r\n"[..]] {
            let mut raw = Vec::new();
            for l in lines(BYTE256) {
                raw.extend_from_slice(l);
                raw.extend_from_slice(eol);
            }
            let found = find_parts(&raw);
            assert_eq!(found.len(), 1);
            let d = decode_part(found[0]).unwrap();
            assert_eq!(d.bad_lines, 0);
            assert!(d.complete_stop);
            assert_eq!(assemble(&[d]), (0..=255).collect::<Vec<u8>>(), "{eol:?}");
        }
    }

    #[test]
    fn decode_skips_text_before_go() {
        let mut raw = b"From: OE2WAO\r\nSubject: HALLO.TXT 01/01 7+\r\n\r\n go_text.\r\n".to_vec();
        raw.extend_from_slice(HALLO);
        raw.extend_from_slice(b"\nGruss Mike\n");
        let d = decode_part(&raw).unwrap();
        assert_eq!(d.long_name.as_deref(), Some("hallo.txt"));
        assert_eq!(assemble(&[d]), b"Hallo\n");
        let found = find_parts(&raw);
        assert_eq!(found.len(), 1);
        assert!(found[0].starts_with(b" go_7+. "));
        assert!(lines(found[0]).last().unwrap().starts_with(b" stop_7+."));
    }

    #[test]
    fn decode_flipped_data_char_marks_bad_line() {
        let mut raw = BYTE256.to_vec();
        // Zeile 3 (erste Datenzeile, Nr. 0) beginnt bei 2·70.
        let i = 2 * 70 + 5;
        raw[i] = if raw[i] == 0x22 { 0x23 } else { 0x22 };
        let d = decode_part(&raw).unwrap();
        assert_eq!(d.bad_lines, 1);
        assert_eq!(d.lines.len(), 4);
        assert!(d.lines.iter().all(|(n, _)| *n != 0));
    }

    #[test]
    fn decode_bad_header_minicrc_errors() {
        let mut raw = HALLO.to_vec();
        raw[66] = if raw[66] == 0x21 { 0x22 } else { 0x21 };
        assert_eq!(decode_part(&raw).unwrap_err(), "Kopfzeile beschädigt");
        // Feld im Kopftext verändert (Größe): Mini-CRC passt nicht mehr.
        let mut raw = HALLO.to_vec();
        raw[38] = b'7';
        assert_eq!(decode_part(&raw).unwrap_err(), "Kopfzeile beschädigt");
        assert!(decode_part(b"kein 7plus\n").is_err());
    }

    #[test]
    fn decode_extended_false_has_no_longname_line() {
        let d1 = decode_part(MULTI1).unwrap();
        assert!(!d1.header.extended);
        assert_eq!(d1.long_name, None);
        assert_eq!(d1.timestamp, Some(TS));
        assert_eq!(d1.bad_lines, 0);
        assert_eq!(d1.lines.len(), 2);
        assert_eq!((d1.header.part, d1.header.parts), (1, 2));
        assert_eq!(d1.header.name83, "MULTI.BIN");
        let d2 = decode_part(MULTI2).unwrap();
        assert_eq!(expected_lines(&d2.header), 2);
        assert_eq!(assemble(&[d1, d2]), (0..200).collect::<Vec<u8>>());
    }

    #[test]
    fn find_parts_in_concatenated_multi() {
        let mut raw = b"Teil 1:\n".to_vec();
        raw.extend_from_slice(MULTI1);
        raw.extend_from_slice(b"\nTeil 2:\r\n");
        raw.extend_from_slice(MULTI2);
        let found = find_parts(&raw);
        assert_eq!(found.len(), 2);
        let d: Vec<DecodedPart> = found.iter().map(|p| decode_part(p).unwrap()).collect();
        assert_eq!(d[0].header.part, 1);
        assert_eq!(d[1].header.part, 2);
        assert_eq!(assemble(&d), (0..200).collect::<Vec<u8>>());
    }

    /// Einfacher deterministischer Zufall (xorshift), ohne Zusatz-Crate.
    fn pseudo_random(n: usize, seed: u32) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (x >> 7) as u8
            })
            .collect()
    }

    #[test]
    fn roundtrip_random_sizes() {
        for size in [1usize, 61, 62, 63, 8556, 8557, 20_000] {
            let data = pseudo_random(size, size as u32);
            for block_lines in [5u16, 138, 512] {
                for extended in [true, false] {
                    let o = EncodeOpts {
                        block_lines,
                        extended,
                    };
                    let enc = encode(&data, "Zufall Daten.bin", TS, &o).unwrap();
                    let mut raw = Vec::new();
                    for p in &enc {
                        raw.extend_from_slice(&p.bytes);
                    }
                    let found = find_parts(&raw);
                    assert_eq!(found.len(), enc.len());
                    let d: Vec<DecodedPart> =
                        found.iter().map(|p| decode_part(p).unwrap()).collect();
                    assert!(d.iter().all(|p| p.bad_lines == 0 && p.complete_stop));
                    if extended {
                        assert_eq!(d[0].long_name.as_deref(), Some("Zufall Daten.bin"));
                    }
                    assert_eq!(assemble(&d), data, "{size} {block_lines} {extended}");
                }
            }
        }
    }

    #[test]
    fn bytes_0x80_to_0xfc_survive() {
        let data: Vec<u8> = (0x80..=0xFC).cycle().take(1000).collect();
        let enc = encode(&data, "hoch.bin", TS, &EncodeOpts::default()).unwrap();
        let raw: &[u8] = &enc[0].bytes;
        assert!(
            raw.iter().any(|&b| b >= 0x80),
            "Codezeichen >= 0x80 vorhanden"
        );
        assert!(
            std::str::from_utf8(raw).is_err(),
            "kein gültiges UTF-8 nötig"
        );
        let d = decode_part(raw).unwrap();
        assert_eq!(assemble(&[d]), data);
    }

    #[test]
    fn long_name_with_marker_chars_keeps_name() {
        // „°±²“ sind in Latin-1 genau die Markerbytes B0 B1 B2.
        let enc = encode(b"x", "a°±²b.txt", 0, &EncodeOpts::default()).unwrap();
        let d = decode_part(&enc[0].bytes).unwrap();
        assert_eq!(d.long_name.as_deref(), Some("a°±²b.txt"));
    }

    #[test]
    fn long_name_control_chars_become_underscore() {
        let enc = encode(b"x", "a\u{1}b\tc.txt", 0, &EncodeOpts::default()).unwrap();
        let d = decode_part(&enc[0].bytes).unwrap();
        assert_eq!(d.long_name.as_deref(), Some("a_b_c.txt"));
    }

    #[test]
    fn long_name_latin1_and_limits() {
        let long: String = std::iter::repeat_n('x', 70).collect();
        let enc = encode(b"x", &format!("{long}.bin"), 0, &EncodeOpts::default()).unwrap();
        let d = decode_part(&enc[0].bytes).unwrap();
        assert_eq!(d.long_name.as_ref().map(|n| n.chars().count()), Some(60));
        assert!(d.long_name.unwrap().ends_with("xx.bin"));
        let enc = encode(b"x", "Grüße€/a.txt", 0, &EncodeOpts::default()).unwrap();
        let d = decode_part(&enc[0].bytes).unwrap();
        assert_eq!(d.long_name.as_deref(), Some("Grüße__a.txt"));
        assert_eq!(d.header.name83, "GR__E__A.TXT");
        assert_eq!(d.timestamp, Some(0));
    }
}
