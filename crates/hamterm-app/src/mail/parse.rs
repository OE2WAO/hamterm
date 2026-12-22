//! Nachrichten lesen und Text kodieren: tolerant gegenüber der Box
//! (fehlende Leerzeile, fehlendes Datum, Latin-1).

use base64::Engine as _;
use chrono::NaiveDate;

use crate::settings::MailCharset;

/// Ergebnis von [`parse_message`]. `msgid` ohne spitze Klammern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub date_ms: Option<i64>,
    pub msgid: String,
    pub headers: String,
    pub body: String,
}

/// CP437 für 0x80..=0xFF.
const CP437_HIGH: [char; 128] = [
    'Ç', 'ü', 'é', 'â', 'ä', 'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', //
    'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù', 'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', //
    'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬', '½', '¼', '¡', '«', '»', //
    '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜', '╛', '┐', //
    '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', //
    '╨', '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', //
    'α', 'ß', 'Γ', 'π', 'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', //
    '≡', '±', '≥', '≤', '⌠', '⌡', '÷', '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{a0}',
];

/// Rohbytes → Text. Gültiges UTF-8 wird bevorzugt, sonst der Zeichensatz
/// (bei `Utf8`: ungültige Bytes werden zu U+FFFD).
pub fn decode_text(raw: &[u8], charset: MailCharset) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    match charset {
        MailCharset::Utf8 => String::from_utf8_lossy(raw).into_owned(),
        MailCharset::Latin1 => raw.iter().map(|&b| b as char).collect(),
        MailCharset::Cp437 => raw
            .iter()
            .map(|&b| {
                if b < 0x80 {
                    b as char
                } else {
                    CP437_HIGH[(b - 0x80) as usize]
                }
            })
            .collect(),
    }
}

/// Text → Bytes im Zeichensatz; nicht darstellbare Zeichen werden `?`.
pub fn encode_text(s: &str, charset: MailCharset) -> Vec<u8> {
    match charset {
        MailCharset::Utf8 => s.as_bytes().to_vec(),
        MailCharset::Latin1 => s
            .chars()
            .map(|c| {
                if (c as u32) < 256 {
                    c as u32 as u8
                } else {
                    b'?'
                }
            })
            .collect(),
        MailCharset::Cp437 => s
            .chars()
            .map(|c| {
                if (c as u32) < 0x80 {
                    c as u8
                } else {
                    CP437_HIGH
                        .iter()
                        .position(|&h| h == c)
                        .map(|i| 0x80 + i as u8)
                        .unwrap_or(b'?')
                }
            })
            .collect(),
    }
}

fn zone_offset_secs(z: &str) -> i64 {
    let b = z.as_bytes();
    if b.len() == 5 && (b[0] == b'+' || b[0] == b'-') && z[1..].bytes().all(|c| c.is_ascii_digit())
    {
        let h: i64 = z[1..3].parse().unwrap_or(0);
        let m: i64 = z[3..5].parse().unwrap_or(0);
        let v = h * 3600 + m * 60;
        return if b[0] == b'-' { -v } else { v };
    }
    match z.to_ascii_uppercase().as_str() {
        "EST" | "CDT" => -5 * 3600,
        "EDT" => -4 * 3600,
        "CST" | "MDT" => -6 * 3600,
        "MST" | "PDT" => -7 * 3600,
        "PST" => -8 * 3600,
        "CET" => 3600,
        "CEST" => 2 * 3600,
        _ => 0,
    }
}

/// `[Wdy,] d Mon yyyy hh:mm[:ss] [Zone]`; ohne Zone gilt UTC.
pub fn parse_date(s: &str) -> Option<i64> {
    let s = s.trim();
    let s = match s.find(',') {
        Some(i) if i < 12 => &s[i + 1..],
        _ => s,
    };
    let mut toks: Vec<&str> = s.split_whitespace().collect();
    // Wochentag ohne Komma
    if toks.len() >= 4 && toks[0].chars().all(|c| c.is_ascii_alphabetic()) {
        toks.remove(0);
    }
    if toks.len() < 4 {
        return None;
    }
    let day: u32 = toks[0].parse().ok()?;
    let mon = match toks[1].to_ascii_lowercase().get(..3)? {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let mut year: i32 = toks[2].parse().ok()?;
    if toks[2].len() <= 2 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let mut t = toks[3].split(':');
    let h: u32 = t.next()?.parse().ok()?;
    let mi: u32 = t.next()?.parse().ok()?;
    let sec: u32 = match t.next() {
        Some(x) => x.parse().ok()?,
        None => 0,
    };
    let off = toks.get(4).map(|z| zone_offset_secs(z)).unwrap_or(0);
    let dt = NaiveDate::from_ymd_opt(year, mon, day)?.and_hms_opt(h, mi, sec)?;
    Some(dt.and_utc().timestamp_millis() - off * 1000)
}

fn hex(b: u8) -> Option<u8> {
    (b as char).to_digit(16).map(|d| d as u8)
}

/// RFC 2047 (`=?cs?B|Q?...?=`) in einem Kopfwert auflösen.
pub(crate) fn decode_encoded_words(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    let mut prev_encoded = false;
    while let Some(start) = rest.find("=?") {
        let after = &rest[start + 2..];
        let parsed = (|| {
            let (cs, r) = after.split_once('?')?;
            let (enc, r) = r.split_once('?')?;
            let end = r.find("?=")?;
            let text = &r[..end];
            let consumed = start + 2 + cs.len() + 1 + enc.len() + 1 + end + 2;
            let bytes = if enc.eq_ignore_ascii_case("b") {
                base64::engine::general_purpose::STANDARD
                    .decode(text.trim())
                    .ok()?
            } else if enc.eq_ignore_ascii_case("q") {
                let tb = text.as_bytes();
                let mut v = Vec::new();
                let mut i = 0;
                while i < tb.len() {
                    match tb[i] {
                        b'_' => v.push(b' '),
                        b'=' if i + 2 < tb.len() && hex(tb[i + 1]).is_some() => {
                            v.push(hex(tb[i + 1])? * 16 + hex(tb[i + 2])?);
                            i += 2;
                        }
                        c => v.push(c),
                    }
                    i += 1;
                }
                v
            } else {
                return None;
            };
            let txt = if cs.eq_ignore_ascii_case("utf-8") || cs.eq_ignore_ascii_case("utf8") {
                String::from_utf8_lossy(&bytes).into_owned()
            } else {
                bytes.iter().map(|&b| b as char).collect()
            };
            Some((txt, consumed))
        })();
        match parsed {
            Some((txt, consumed)) => {
                let gap = &rest[..start];
                if !(prev_encoded && gap.trim().is_empty()) {
                    out.push_str(gap);
                }
                out.push_str(&txt);
                rest = &rest[consumed..];
                prev_encoded = true;
            }
            None => {
                out.push_str(&rest[..start + 2]);
                rest = &rest[start + 2..];
                prev_encoded = false;
            }
        }
    }
    out.push_str(rest);
    out
}

fn is_header_line(l: &str) -> bool {
    match l.split_once(':') {
        Some((name, _)) => {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        }
        None => false,
    }
}

/// Nachricht zerlegen. Fehlt die Leerzeile, beginnt der Text mit der ersten
/// Zeile, die kein Kopf ist.
pub fn parse_message(raw: &[u8], charset: MailCharset) -> Parsed {
    let text = decode_text(raw, charset).replace("\r\n", "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    // split liefert nach abschließendem \n ein leeres Schlusselement
    let lines = if text.ends_with('\n') {
        &lines[..lines.len() - 1]
    } else {
        &lines[..]
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut head_lines: Vec<&str> = Vec::new();
    let mut body_start = lines.len();
    for (i, l) in lines.iter().enumerate() {
        if l.is_empty() {
            body_start = i + 1;
            break;
        }
        if (l.starts_with(' ') || l.starts_with('\t')) && !headers.is_empty() {
            let last = headers.last_mut().expect("nicht leer");
            last.1.push(' ');
            last.1.push_str(l.trim());
            head_lines.push(l);
        } else if is_header_line(l) {
            let (n, v) = l.split_once(':').expect("Doppelpunkt");
            headers.push((n.trim().to_string(), v.trim().to_string()));
            head_lines.push(l);
        } else {
            // Heuristik: Die Box liefert teils keine Leerzeile zwischen Kopf und
            // Text; die erste Zeile, die weder Kopf noch Fortsetzung ist, beginnt
            // den Text. Ein Textanfang wie "Name: x" ohne Leerzeile gilt als Kopf.
            body_start = i;
            break;
        }
    }
    let get = |name: &str| -> String {
        headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let mut body = lines[body_start.min(lines.len())..].join("\n");
    if body_start < lines.len() {
        body.push('\n');
    }
    Parsed {
        from: get("From"),
        to: get("To"),
        subject: decode_encoded_words(&get("Subject")),
        date_ms: parse_date(&get("Date")),
        msgid: get("Message-ID")
            .trim_matches(|c| c == '<' || c == '>' || c == ' ')
            .to_string(),
        headers: head_lines.join("\n"),
        body,
    }
}
