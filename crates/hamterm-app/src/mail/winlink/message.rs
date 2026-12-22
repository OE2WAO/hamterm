//! Winlink-Nachrichtenformat (B2F) und Wandlung von/nach MIME.
//!
//! Aufbau einer Nachricht auf der Leitung (Winlink „B2F“-Dokument,
//! winlink.org/B2F, und Paket `fbb` aus wl2k-go, github.com/la5nta/wl2k-go,
//! Copyright (c) Martin Hebnes Pedersen LA5NTA, MIT-Lizenz; `message.go`,
//! `header.go`, `message_body.go`, `mid.go`):
//!
//! ```text
//! Mid: <12 Zeichen>\r\n  Date: 2006/01/02 15:04 (UTC)\r\n  Type: Private\r\n
//! From: / To: / Cc: / Subject: / Mbo: / Body: <n> / File: <n> <Name>\r\n
//! \r\n
//! <Text, n Bytes>[\r\n]  <Anhang 1, n Bytes>\r\n  <Anhang 2>\r\n ...
//! ```
//!
//! `To`, `Cc` und `File` dürfen mehrfach vorkommen; die Reihenfolge der
//! `File`-Zeilen ist die der Anhänge. Nach dem Text steht eine Leerzeile
//! (CRLF) nur, wenn Anhänge folgen (wie `Message.Write` in wl2k-go).
//!
//! Zeichensatz-Regel (Entscheidung zu „Zeichensatz des Textes“ in der
//! Spezifikation): Das B2F-Format kennt nur ASCII im Kopf; wl2k-go und
//! Winlink Express schreiben ISO-8859-1 (`Content-Type: text/plain;
//! charset=ISO-8859-1`, Betreff und Dateinamen als RFC-2047-Q-Wort) und
//! lesen auch UTF-8, wenn der CMS Betreffs umgesetzt hat. Hier gilt:
//! - Senden: Lässt sich ein Text vollständig in ISO-8859-1 darstellen, geht
//!   er so hinaus (größte Verträglichkeit); sonst UTF-8 mit passender
//!   Angabe (`charset=UTF-8`, `=?UTF-8?Q?…?=`). Kopfzeilen bleiben ASCII.
//! - Lesen: gültiges UTF-8 wird als UTF-8 gelesen, sonst als ISO-8859-1
//!   (Windows-1252-Sonderzeichen wie „–“ würden in dem Fall als Steuerzeichen
//!   erscheinen; Windows-1252 wird bewusst nicht geraten, weil UTF-8 zuerst
//!   geprüft wird und die Angabe `charset` unzuverlässig ist).
//! - `WlMessage::body` ist daher immer UTF-8 mit CRLF-Zeilenenden; erst
//!   `encode` setzt es in den Zeichensatz der Leitung um.

use rand::RngCore;

use super::address;
use crate::mail::mime::{self, OutFile};
use crate::mail::parse::{decode_encoded_words, parse_date};

/// Anhang einer Winlink-Nachricht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WlFile {
    pub name: String,
    pub data: Vec<u8>,
}

/// Winlink-Nachricht. `to`/`cc`/`from` stehen in Leitungsform (siehe
/// [`address::to_wire`]); `body` ist UTF-8 mit CRLF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WlMessage {
    pub mid: String,
    /// Zeitpunkt in ms seit 1970 (UTC); auf der Leitung nur auf die Minute genau.
    pub date_ms: i64,
    pub msg_type: String,
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub mbo: String,
    pub body: Vec<u8>,
    pub files: Vec<WlFile>,
}

/// Neue Nachrichtenkennung: 12 Zeichen aus `A–Z0–9` (Zufall; wl2k-go
/// nimmt die ersten 12 Zeichen von base32(md5(Zeit-Rufzeichen)), das
/// Format ist gleich, nur die Herkunft der Zeichen anders).
pub fn new_mid() -> String {
    const ALPHABET: &[u8; 36] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut out = String::with_capacity(12);
    let mut rng = rand::rngs::OsRng;
    while out.len() < 12 {
        let mut b = [0u8; 1];
        rng.fill_bytes(&mut b);
        // 252 = 7 * 36: größere Werte verwerfen, damit alle Zeichen gleich wahrscheinlich sind.
        if b[0] < 252 {
            out.push(ALPHABET[(b[0] % 36) as usize] as char);
        }
    }
    out
}

// ------------------------------------------------------------ Zeichensätze

/// Bytes als Text: UTF-8, sonst ISO-8859-1.
fn bytes_to_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Text als ISO-8859-1, wenn jedes Zeichen hineinpasst.
fn to_latin1(s: &str) -> Option<Vec<u8>> {
    s.chars()
        .map(|c| u8::try_from(c as u32).ok())
        .collect::<Option<Vec<u8>>>()
}

/// Zeilenenden auf CRLF, Text endet mit CRLF (wie `StringToBody` in wl2k-go;
/// Zeilen über 998 Byte werden dort ebenfalls umgebrochen).
fn crlf(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for line in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split_terminator('\n')
    {
        let mut rest = line;
        loop {
            // Höchstens 998 Byte je Zeile, an Zeichengrenze.
            let mut n = rest.len().min(998);
            while !rest.is_char_boundary(n) {
                n -= 1;
            }
            out.push_str(&rest[..n]);
            out.push_str("\r\n");
            rest = &rest[n..];
            if rest.is_empty() {
                break;
            }
        }
    }
    out
}

/// RFC-2047-Q-Wörter für Betreff und Dateinamen (nur wenn nicht ASCII).
pub(super) fn q_encode(s: &str) -> String {
    if s.is_ascii() && !s.contains("=?") {
        return s.replace(['\r', '\n'], " ");
    }
    let (cs, bytes_of): (&str, fn(char) -> Vec<u8>) = if to_latin1(s).is_some() {
        ("ISO-8859-1", |c| vec![c as u32 as u8])
    } else {
        ("UTF-8", |c| c.to_string().into_bytes())
    };
    let mut words: Vec<String> = Vec::new();
    let mut cur = String::new();
    for c in s
        .chars()
        .map(|c| if c == '\r' || c == '\n' { ' ' } else { c })
    {
        let mut piece = String::new();
        for b in bytes_of(c) {
            if b.is_ascii_alphanumeric() {
                piece.push(b as char);
            } else if b == b' ' {
                piece.push('_');
            } else {
                piece.push_str(&format!("={b:02X}"));
            }
        }
        // Ein Wort höchstens 75 Zeichen: 12 Zeichen Rahmen, hier Nutzlast bis 60.
        if cur.len() + piece.len() > 60 {
            words.push(std::mem::take(&mut cur));
        }
        cur.push_str(&piece);
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
        .iter()
        .map(|w| format!("=?{cs}?Q?{w}?="))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Kopfwert lesen: RFC-2047-Wörter auflösen, rohe Bytes als UTF-8/ISO-8859-1.
fn header_text(b: &[u8]) -> String {
    clean(&decode_encoded_words(&bytes_to_text(b)))
}

/// Steuerzeichen (auch CR/LF, auch aus Q-Wörtern entschlüsselt) durch
/// Leerzeichen ersetzen: verhindert eingeschleuste Kopfzeilen aus Werten der
/// Gegenseite. Das Ergebnis ist von Leerraum am Rand befreit.
fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Dateiname eines Anhangs, sicher für Windows und Linux: Pfadtrenner,
/// `:` (Laufwerk, NTFS-Datenstrom), `* ? " < > |` und Steuerzeichen werden
/// `_`, `..` wird `_`, Punkte und Leerraum an den Rändern entfallen; leer
/// und reservierte Gerätenamen (CON, NUL, COM1 …, auch mit Endung) werden
/// „anhang“.
fn safe_file_name(s: &str) -> String {
    let n: String = s
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .collect();
    let n = n.replace("..", "_");
    let n = n.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let stem = n
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && matches!(stem.as_bytes()[3], b'1'..=b'9'));
    // Letzte Absicherung: genau ein normaler Pfadbestandteil.
    let one_component = {
        use std::path::{Component, Path};
        let mut it = Path::new(n).components();
        matches!(it.next(), Some(Component::Normal(_))) && it.next().is_none()
    };
    if n.is_empty() || reserved || !one_component {
        "anhang".to_string()
    } else {
        n.to_string()
    }
}

/// Zeichensatz-Angabe aus `Content-Type` (klein geschrieben).
fn declared_charset(ct: &str) -> Option<String> {
    let l = ct.to_ascii_lowercase();
    let rest = l.split("charset=").nth(1)?;
    Some(rest.split(';').next()?.trim().trim_matches('"').to_string())
}

/// Text nach der Angabe `charset`: ISO-8859-1 und Windows-1252 werden
/// beachtet (auch wenn die Bytes zufällig gültiges UTF-8 wären), alles
/// andere wie [`bytes_to_text`].
fn body_to_text(b: &[u8], charset: Option<&str>) -> String {
    const CP1252: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match charset {
        Some("iso-8859-1" | "latin1" | "iso8859-1") => b.iter().map(|&c| c as char).collect(),
        Some("windows-1252" | "cp1252") => b
            .iter()
            .map(|&c| {
                if (0x80..0xa0).contains(&c) {
                    CP1252[(c - 0x80) as usize]
                } else {
                    c as char
                }
            })
            .collect(),
        _ => bytes_to_text(b),
    }
}

// ------------------------------------------------------------------ Datum

fn format_date(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .format("%Y/%m/%d %H:%M")
        .to_string()
}

/// `2006/01/02 15:04` und die von wl2k-go zusätzlich gelesenen Schreibweisen
/// (`2006.01.02 15:04`, `2006-01-02 15:04`, `20060102150405`, RFC 5322).
fn parse_wl_date(s: &str) -> Option<i64> {
    let s = s.trim();
    for f in [
        "%Y/%m/%d %H:%M",
        "%Y.%m.%d %H:%M",
        "%Y-%m-%d %H:%M",
        "%Y%m%d%H%M%S",
    ] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(s, f) {
            return Some(d.and_utc().timestamp_millis());
        }
    }
    parse_date(s)
}

// ------------------------------------------------------- Leitungsformat

/// Abschnitt lesen: `n` Bytes ab `pos`, danach CRLF (am Ende der Daten darf
/// sie fehlen).
fn section<'a>(raw: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(n)
        .filter(|&e| e <= raw.len())
        .ok_or("Nachricht zu kurz")?;
    let data = &raw[*pos..end];
    *pos = end;
    if raw[*pos..].starts_with(b"\r\n") {
        *pos += 2;
    } else if *pos < raw.len() {
        return Err("Unerwartetes Ende eines Abschnitts".into());
    }
    Ok(data)
}

impl WlMessage {
    /// Nachricht im Leitungsformat (ohne Kompression).
    pub fn encode(&self) -> Vec<u8> {
        let text = String::from_utf8_lossy(&self.body);
        let (charset, body) = match to_latin1(&text) {
            Some(b) => ("ISO-8859-1", b),
            None => ("UTF-8", text.as_bytes().to_vec()),
        };
        let mut h = String::new();
        let mut line = |k: &str, v: &str| {
            h.push_str(k);
            h.push_str(": ");
            h.push_str(v);
            h.push_str("\r\n");
        };
        line("Mid", &self.mid);
        line("Date", &format_date(self.date_ms));
        line("Type", &self.msg_type);
        line("From", &self.from);
        for t in &self.to {
            line("To", t);
        }
        for c in &self.cc {
            line("Cc", c);
        }
        line("Subject", &q_encode(&self.subject));
        line("Mbo", &self.mbo);
        line("Content-Transfer-Encoding", "8bit");
        line("Content-Type", &format!("text/plain; charset={charset}"));
        line("Body", &body.len().to_string());
        for f in &self.files {
            line("File", &format!("{} {}", f.data.len(), q_encode(&f.name)));
        }
        let mut out = h.into_bytes();
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&body);
        if !self.files.is_empty() {
            out.extend_from_slice(b"\r\n");
        }
        for f in &self.files {
            out.extend_from_slice(&f.data);
            out.extend_from_slice(b"\r\n");
        }
        out
    }

    /// Nachricht aus dem Leitungsformat lesen. Tolerant: führender Leerraum,
    /// Kopfzeilen mit LF, Datumsvarianten, fehlender Schluss-CRLF; Fehler bei
    /// fehlender `Mid`, nicht lesbarem Datum oder zu kurzen Daten.
    pub fn parse(raw: &[u8]) -> Result<WlMessage, String> {
        let start = raw
            .iter()
            .position(|b| !b.is_ascii_whitespace())
            .ok_or("Leere Nachricht")?;
        let raw = &raw[start..];
        // Ende des Kopfes: erste Leerzeile.
        let mut pos = 0;
        let mut lines: Vec<&[u8]> = Vec::new();
        loop {
            let nl = raw[pos..]
                .iter()
                .position(|&b| b == b'\n')
                .ok_or("Kopf der Nachricht unvollständig")?;
            let line = raw[pos..pos + nl]
                .strip_suffix(b"\r")
                .unwrap_or(&raw[pos..pos + nl]);
            pos += nl + 1;
            if line.is_empty() {
                break;
            }
            lines.push(line);
        }
        let mut m = WlMessage {
            mid: String::new(),
            date_ms: 0,
            msg_type: String::new(),
            from: String::new(),
            to: Vec::new(),
            cc: Vec::new(),
            subject: String::new(),
            mbo: String::new(),
            body: Vec::new(),
            files: Vec::new(),
        };
        let mut body_len = 0usize;
        let mut file_heads: Vec<(usize, String)> = Vec::new();
        let mut date: Option<String> = None;
        let mut charset: Option<String> = None;
        for l in lines {
            let Some(c) = l.iter().position(|&b| b == b':') else {
                continue;
            };
            let key = String::from_utf8_lossy(&l[..c]).trim().to_ascii_lowercase();
            let val = header_text(&l[c + 1..]);
            match key.as_str() {
                "mid" => m.mid = val,
                "date" => date = Some(val),
                "type" => m.msg_type = val,
                "from" => m.from = val,
                "to" => m.to.push(val),
                "cc" => m.cc.push(val),
                "subject" => m.subject = val,
                "mbo" => m.mbo = val,
                "content-type" => charset = declared_charset(&val),
                "body" => body_len = val.parse().map_err(|_| "Ungültige Body-Länge")?,
                "file" => {
                    let (n, name) = val.split_once(' ').ok_or("Ungültige File-Zeile")?;
                    file_heads.push((
                        n.parse().map_err(|_| "Ungültige Dateigröße")?,
                        safe_file_name(name),
                    ));
                }
                _ => {}
            }
        }
        if m.mid.is_empty() {
            return Err("Nachricht ohne Mid".into());
        }
        if let Some(d) = date.filter(|d| !d.is_empty()) {
            m.date_ms = parse_wl_date(&d).ok_or_else(|| format!("Datum nicht lesbar: {d}"))?;
        }
        // Abschnitt lesen: n Bytes, danach CRLF (am Ende der Daten darf es fehlen).
        // Der Text endet nur dann mit zusätzlicher CRLF, wenn Anhänge folgen.
        let body = if file_heads.is_empty() {
            let end = pos
                .checked_add(body_len)
                .filter(|&e| e <= raw.len())
                .ok_or("Nachricht zu kurz")?;
            &raw[pos..end]
        } else {
            section(raw, &mut pos, body_len)?
        };
        m.body = body_to_text(body, charset.as_deref()).into_bytes();
        for (n, name) in file_heads {
            m.files.push(WlFile {
                name,
                data: section(raw, &mut pos, n)?.to_vec(),
            });
        }
        Ok(m)
    }
}

// ------------------------------------------------------------------ MIME

/// Adressen aus einem MIME-Kopf (`Name <a@b>`, durch Komma getrennt) in
/// Leitungsform.
fn addr_list(v: &str) -> Result<Vec<String>, String> {
    // Trennen an `,`/`;` außerhalb von Anführungszeichen und spitzen Klammern.
    let mut parts: Vec<String> = vec![String::new()];
    let (mut quoted, mut angle) = (false, false);
    for c in v.chars() {
        match c {
            '"' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' | ';' if !quoted && !angle => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("nicht leer").push(c);
    }
    let mut out = Vec::new();
    for part in &parts {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let a = match (p.rfind('<'), p.rfind('>')) {
            (Some(s), Some(e)) if s < e => &p[s + 1..e],
            _ => p,
        };
        out.push(address::to_wire(a)?);
    }
    Ok(out)
}

/// Winlink-Nachricht als MIME (UTF-8, 8 Bit) für den Mail-Speicher;
/// Anhänge als base64-Teile. Zeilenende `\n`.
pub fn to_mime(m: &WlMessage) -> Vec<u8> {
    let text = String::from_utf8_lossy(&m.body).replace("\r\n", "\n");
    let date = chrono::DateTime::from_timestamp_millis(m.date_ms)
        .unwrap_or_default()
        .format("%a, %d %b %Y %H:%M:%S +0000");
    let list = |v: &[String]| {
        v.iter()
            .map(|a| clean(&address::from_wire(a)))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut h = format!(
        "From: {}\nTo: {}\n",
        clean(&address::from_wire(&m.from)),
        list(&m.to)
    );
    if !m.cc.is_empty() {
        h.push_str(&format!("Cc: {}\n", list(&m.cc)));
    }
    h.push_str(&format!(
        "Subject: {}\nDate: {date}\nX-Winlink-Mid: {}\nX-Winlink-Type: {}\n",
        clean(&m.subject),
        clean(&m.mid),
        clean(&m.msg_type)
    ));
    let (extra, body) = if m.files.is_empty() {
        (
            "MIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: 8bit".to_string(),
            text,
        )
    } else {
        let names: Vec<String> = m.files.iter().map(|f| safe_file_name(&f.name)).collect();
        let files: Vec<OutFile> = m
            .files
            .iter()
            .zip(&names)
            .map(|(f, name)| OutFile {
                name,
                data: &f.data,
            })
            .collect();
        mime::build_mixed(&text, "utf-8", &files, &mime::new_boundary())
    };
    format!("{h}{extra}\n\n{body}").into_bytes()
}

/// MIME-Mail (aus dem Schreiben-Dialog) in eine Winlink-Nachricht wandeln.
/// `from` ist das Winlink-Rufzeichen des Absenders (auch `Mbo`), `mid` die
/// vergebene Kennung, `now_ms` der Ersatz, wenn die Mail kein Datum trägt.
/// Fehler bei fehlenden oder ungültigen Empfängern.
pub fn from_mime(raw: &[u8], from: &str, mid: &str, now_ms: i64) -> Result<WlMessage, String> {
    let text = bytes_to_text(raw);
    // Kopf und Inhalt an der ersten Leerzeile trennen.
    let (head, body) = match text
        .find("\r\n\r\n")
        .map(|i| (i, 4))
        .into_iter()
        .chain(text.find("\n\n").map(|i| (i, 2)))
        .min()
    {
        Some((i, n)) => (&text[..i], &text[i + n..]),
        None => (text.as_str(), ""),
    };
    let hs = mime::parse_headers(&head.replace("\r\n", "\n"));
    let get = |k: &str| mime::header(&hs, k).unwrap_or("");
    let mut to = Vec::new();
    let mut cc = Vec::new();
    for (k, v) in &hs {
        if k.eq_ignore_ascii_case("to") {
            to.extend(addr_list(&decode_encoded_words(v))?);
        } else if k.eq_ignore_ascii_case("cc") {
            cc.extend(addr_list(&decode_encoded_words(v))?);
        }
    }
    if to.is_empty() && cc.is_empty() {
        return Err("Kein Empfänger".into());
    }
    let sender = address::to_wire(from)?;
    let (content, files) =
        match mime::view(&head.replace("\r\n", "\n"), &body.replace("\r\n", "\n")) {
            Some(v) => {
                let mut files = Vec::new();
                for a in &v.attachments {
                    let (_, data) = mime::attachment(
                        &head.replace("\r\n", "\n"),
                        &body.replace("\r\n", "\n"),
                        a.index,
                    )
                    .ok_or("Anhang nicht lesbar")?;
                    files.push(WlFile {
                        name: a.name.clone(),
                        data,
                    });
                }
                (v.text, files)
            }
            None => (body.to_string(), Vec::new()),
        };
    Ok(WlMessage {
        mid: mid.to_string(),
        date_ms: parse_date(get("Date")).unwrap_or(now_ms),
        msg_type: "Private".into(),
        from: sender.clone(),
        to,
        cc,
        subject: decode_encoded_words(get("Subject")).trim().to_string(),
        mbo: sender,
        body: crlf(&content).into_bytes(),
        files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::mime;

    fn sample() -> WlMessage {
        WlMessage {
            mid: "ABCDEFGH1234".into(),
            date_ms: 1_481_846_400_000 + 20 * 60_000,
            msg_type: "Private".into(),
            from: "OE2WAO".into(),
            to: vec!["N0CALL".into(), "SMTP:x@y.at".into()],
            cc: vec!["LA5NTA".into()],
            subject: "Test".into(),
            mbo: "OE2WAO".into(),
            body: b"Hallo\r\nWelt\r\n".to_vec(),
            files: vec![
                WlFile {
                    name: "a.txt".into(),
                    data: b"abc".to_vec(),
                },
                WlFile {
                    name: "bin.dat".into(),
                    data: (0..=255u8).collect(),
                },
            ],
        }
    }

    #[test]
    fn encode_parse_roundtrip_with_two_files() {
        let m = sample();
        let wire = m.encode();
        let s = String::from_utf8_lossy(&wire);
        assert!(
            s.starts_with("Mid: ABCDEFGH1234\r\nDate: 2016/12/16 00:20\r\n"),
            "{s}"
        );
        assert!(s.contains("File: 3 a.txt\r\n") && s.contains("File: 256 bin.dat\r\n"));
        assert_eq!(WlMessage::parse(&wire).unwrap(), m);
    }

    /// Beispiel im Aufbau der Winlink-Doku / wl2k-go-Tests (MIT).
    #[test]
    fn parse_reference_message() {
        let raw = b"Mid: 12345ABCDEF0\r\nDate: 2016/12/30 01:00\r\nType: Private\r\n\
From: LA5NTA\r\nTo: N0CALL\r\nSubject: Test\r\nMbo: LA5NTA\r\nBody: 7\r\n\
File: 3 a.txt\r\n\r\nHello\r\n\r\nabc\r\n";
        let m = WlMessage::parse(raw).unwrap();
        assert_eq!(m.mid, "12345ABCDEF0");
        assert_eq!(m.date_ms, 1_483_059_600_000);
        assert_eq!(m.msg_type, "Private");
        assert_eq!((m.from.as_str(), m.mbo.as_str()), ("LA5NTA", "LA5NTA"));
        assert_eq!(m.to, vec!["N0CALL"]);
        assert!(m.cc.is_empty());
        assert_eq!(m.subject, "Test");
        assert_eq!(m.body, b"Hello\r\n");
        assert_eq!(
            m.files,
            vec![WlFile {
                name: "a.txt".into(),
                data: b"abc".to_vec()
            }]
        );
        // Ohne Anhang endet die Nachricht ohne zusätzliche Leerzeile; abgeschnitten ist ein Fehler.
        assert!(
            WlMessage::parse(b"Mid: A\r\nDate: 2016/12/30 01:00\r\nBody: 10\r\n\r\nshort").is_err()
        );
        assert!(WlMessage::parse(b"").is_err());
        // Latin-1-Kopf und -Text, wie Winlink Express sie schreibt.
        let l = WlMessage::parse(
            b"Mid: A\r\nDate: 2016/12/30 01:00\r\nSubject: Gr\xfc\xdfe\r\nBody: 3\r\n\r\n\xe4\r\n",
        )
        .unwrap();
        assert_eq!(l.subject, "Grüße");
        assert_eq!(String::from_utf8(l.body).unwrap(), "ä\r\n");
    }

    #[test]
    fn utf8_subject_and_body_survive() {
        let text = "Grüße aus Österreich – ÄÖÜß";
        let (h, b) = (format!("From: oe2wao@example.org\nTo: n0call\nSubject: {text}\nDate: Sat, 12 Dec 2026 10:30:00 +0000\n"), format!("{text}\n"));
        let raw = format!("{h}\n{b}");
        let m = from_mime(raw.as_bytes(), "OE2WAO", "ABCDEFGH1234", 0).unwrap();
        assert_eq!(m.subject, text);
        assert_eq!(m.to, vec!["N0CALL"]);
        let back = WlMessage::parse(&m.encode()).unwrap();
        assert_eq!(back, m);
        let mime_out = String::from_utf8(to_mime(&back)).unwrap();
        let (hh, bb) = mime_out.split_once("\n\n").unwrap();
        assert!(hh.contains(text), "{hh}");
        assert!(bb.contains(&format!("{text}\n")), "{bb}");
        // Nur Latin-1: ISO-8859-1 auf der Leitung, zurück unverändert.
        let l = from_mime(
            "To: N0CALL\nSubject: Grüße\n\nÄÖÜß\n".as_bytes(),
            "OE2WAO",
            "M",
            120_000,
        )
        .unwrap();
        let wire = l.encode();
        assert!(wire.windows(4).any(|w| w == b"\xc4\xd6\xdc\xdf"));
        assert_eq!(WlMessage::parse(&wire).unwrap().subject, "Grüße");
        assert_eq!(WlMessage::parse(&wire).unwrap(), l);
    }

    #[test]
    fn mime_with_attachment_maps_to_file() {
        let data: Vec<u8> = (0..=255u8).cycle().take(500).collect();
        let files = [mime::OutFile {
            name: "bild.jpg",
            data: &data,
        }];
        let (h, b) = mime::build_mixed("Text\n", "utf-8", &files, "B1");
        let raw = format!("To: N0CALL\nSubject: S\n{h}\n\n{b}");
        let m = from_mime(raw.as_bytes(), "OE2WAO", "M1", 0).unwrap();
        assert_eq!(m.body, b"Text\r\n");
        assert_eq!(
            m.files,
            vec![WlFile {
                name: "bild.jpg".into(),
                data: data.clone()
            }]
        );
        let out = String::from_utf8(to_mime(&WlMessage::parse(&m.encode()).unwrap())).unwrap();
        let (hh, bb) = out.split_once("\n\n").unwrap();
        let v = mime::view(hh, bb).unwrap();
        assert_eq!(v.text, "Text\n");
        assert_eq!(v.attachments[0].name, "bild.jpg");
        assert_eq!(mime::attachment(hh, bb, 0).unwrap().1, data);
        // Ohne Empfänger geht nichts raus.
        assert!(from_mime(b"Subject: S\n\nx\n", "OE2WAO", "M", 0).is_err());
        assert!(from_mime(b"To: a b\nSubject: S\n\nx\n", "OE2WAO", "M", 0).is_err());
    }

    #[test]
    fn mid_is_12_upper_alnum_and_unique_over_1000() {
        let mut set = std::collections::HashSet::new();
        for _ in 0..1000 {
            let m = new_mid();
            assert!(
                m.len() == 12
                    && m.bytes()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            );
            assert!(set.insert(m));
        }
    }

    #[test]
    fn remote_header_injection_is_neutralized() {
        let raw = b"Mid: AB\rCD1234\r\nDate: 2016/12/30 01:00\r\n\
From: =?UTF-8?Q?LA5NTA=0AX-Evil:_1?=\r\nTo: =?UTF-8?Q?N0CALL=0D=0ABcc:_x@y.at?=\r\n\
Subject: =?UTF-8?Q?x=0AX-Evil:_1?=\r\nType: Private\r\nBody: 2\r\n\
File: 1 =?UTF-8?Q?=0AX-Evil:_1?=\r\n\r\nhi\r\nz\r\n";
        let m = WlMessage::parse(raw).unwrap();
        for v in [&m.mid, &m.from, &m.to[0], &m.subject, &m.files[0].name] {
            assert!(!v.chars().any(|c| c.is_control()), "{v:?}");
        }
        // Auch to_mime säubert, falls Werte anders in die Struktur kamen.
        let mut m2 = m.clone();
        m2.from = "A\nX-Evil: 1".into();
        m2.to = vec!["B\r\nBcc: x".into()];
        m2.mid = "M\nY".into();
        m2.msg_type = "T\nZ".into();
        for mm in [m, m2] {
            let out = String::from_utf8(to_mime(&mm)).unwrap();
            let head = out.split("\n\n").next().unwrap();
            assert!(
                head.lines()
                    .all(|l| l.split_once(':').is_some_and(|(k, _)| matches!(
                        k,
                        "From"
                            | "To"
                            | "Cc"
                            | "Subject"
                            | "Date"
                            | "X-Winlink-Mid"
                            | "X-Winlink-Type"
                            | "MIME-Version"
                            | "Content-Type"
                            | "Content-Transfer-Encoding"
                    ))),
                "{head}"
            );
        }
    }

    #[test]
    fn file_name_path_is_stripped() {
        assert_eq!(safe_file_name("../../etc/passwd"), "____etc_passwd");
        // Laufwerk, NTFS-Datenstrom, Sonderzeichen
        assert_eq!(safe_file_name("C:\\x\\a.txt"), "C__x_a.txt");
        assert_eq!(safe_file_name("a.txt:stream"), "a.txt_stream");
        assert_eq!(safe_file_name("a*b?c\"d<e>f|g"), "a_b_c_d_e_f_g");
        assert_eq!(safe_file_name("a\nb"), "a_b");
        // Punkte und Leerraum am Rand, leer
        assert_eq!(safe_file_name(".hidden"), "hidden");
        assert_eq!(safe_file_name(" a.txt. "), "a.txt");
        for e in ["", "  ", "."] {
            assert_eq!(safe_file_name(e), "anhang", "{e:?}");
        }
        // Reservierte Gerätenamen, auch mit Endung
        for r in [
            "CON",
            "con.txt",
            "Nul",
            "aux.tar.gz",
            "COM1",
            "lpt9.dat",
            "PRN ",
        ] {
            assert_eq!(safe_file_name(r), "anhang", "{r}");
        }
        // Genau ein Pfadbestandteil bleibt übrig.
        for n in ["a b.txt", "x.tar.gz", "Grüße.txt", "_"] {
            let name = safe_file_name(n);
            let mut c = std::path::Path::new(&name).components();
            assert!(matches!(c.next(), Some(std::path::Component::Normal(_))));
            assert!(c.next().is_none(), "{name}");
        }
        assert_eq!(safe_file_name("COM0.txt"), "COM0.txt");
        assert_eq!(safe_file_name("console.txt"), "console.txt");
        let raw =
            b"Mid: A\r\nDate: 2016/12/30 01:00\r\nBody: 0\r\nFile: 1 ../x.txt\r\n\r\n\r\nz\r\n";
        assert_eq!(WlMessage::parse(raw).unwrap().files[0].name, "__x.txt");
    }

    #[test]
    fn quoted_address_with_comma() {
        let l = addr_list("\"Doe, John\" <a@b.at>, n0call; Max <oe2wao@winlink.org>").unwrap();
        assert_eq!(l, vec!["SMTP:a@b.at", "N0CALL", "OE2WAO"]);
    }

    #[test]
    fn declared_charset_is_honoured() {
        let h = |cs: &str| {
            format!(
                "Mid: A\r\nDate: 2016/12/30 01:00\r\nContent-Type: text/plain; charset={cs}\r\nBody: 3\r\n\r\n"
            )
        };
        let mut raw = h("windows-1252").into_bytes();
        raw.extend_from_slice(b"\x80\xe4\n");
        let b = WlMessage::parse(&raw).unwrap().body;
        assert_eq!(String::from_utf8(b).unwrap(), "€ä\n");
        // Gültiges UTF-8 (ä = 2 Byte), aber ISO-8859-1 angegeben: die Angabe gilt.
        let mut raw = h("ISO-8859-1").into_bytes();
        raw.extend_from_slice("ä\n".as_bytes());
        let b = WlMessage::parse(&raw).unwrap().body;
        assert_eq!(String::from_utf8(b).unwrap(), "Ã¤\n");
    }

    #[test]
    fn long_subject_and_unicode_file_name_roundtrip() {
        let mut m = sample();
        m.subject = "Überlänge – ".repeat(12) + "Ende ÄÖÜ €";
        assert!(m.subject.len() > 60);
        m.files = vec![WlFile {
            name: "Grüße – Ölf.txt".into(),
            data: b"x".to_vec(),
        }];
        let wire = m.encode();
        assert!(String::from_utf8_lossy(&wire).matches("=?UTF-8?Q?").count() > 2);
        assert_eq!(WlMessage::parse(&wire).unwrap(), m);
        // Nur Latin-1: mehrere ISO-8859-1-Wörter.
        m.subject = "Übergröße ".repeat(10).trim().to_string();
        let wire = m.encode();
        assert!(
            String::from_utf8_lossy(&wire)
                .matches("=?ISO-8859-1?Q?")
                .count()
                > 1
        );
        assert_eq!(WlMessage::parse(&wire).unwrap().subject, m.subject);
    }
}
