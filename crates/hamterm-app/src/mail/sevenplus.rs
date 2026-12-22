//! 7plus in Mails: Erkennung in den Rohbytes, Teile einer gespeicherten Mail
//! und Übergabe an den Sammler. Die Bytes 0x80–0xFC der 7plus-Zeilen gehen
//! nie durch `decode_text`/`encode_text`, solange Rohbytes gespeichert sind;
//! nur ältere Mails ohne Rohbytes fallen auf den gespeicherten Text zurück.

use std::path::Path;

use super::parse::encode_text;
use crate::engine::MAX_SEND_BYTES;
use crate::settings::MailCharset;
use crate::store::Store;
use crate::transfer::sevenplus::{
    dos_name, encode, find_parts, plan, subject, EncodeOpts, DEFAULT_BLOCK_LINES, LINE_BYTES,
    MAX_SIZE,
};
use crate::transfer::sevenplus_set::{Collector, SevenPlusInfo};

/// Anfang einer 7plus-Startzeile.
const GO: &[u8] = b" go_7+. ";

/// Hinweis, wenn die Teile aus dem gespeicherten Text stammen (ältere Mail).
pub const MSG_FROM_TEXT: &str =
    "Aus dem gespeicherten Text zurückgewonnen (ältere Mail) – Zeichen können verfälscht sein";

/// Enthält `raw` eine 7plus-Startzeile (` go_7+. `)?
pub fn contains_sevenplus(raw: &[u8]) -> bool {
    raw.windows(GO.len()).any(|w| w == GO)
}

/// Rohbytes zum Speichern aus einer ganzen Nachricht (Kopf + Text): `None`
/// ohne 7plus. Gespeichert wird der Text ab der Leerzeile nach dem Kopf;
/// fehlt sie (oder liegt sie erst hinter der Startzeile), die ganze Nachricht.
pub fn raw_body_of(message: &[u8]) -> Option<Vec<u8>> {
    if !contains_sevenplus(message) {
        return None;
    }
    let go = message
        .windows(GO.len())
        .position(|w| w == GO)
        .unwrap_or(message.len());
    let start = [&b"\r\n\r\n"[..], b"\n\n"]
        .iter()
        .filter_map(|sep| {
            message
                .windows(sep.len())
                .position(|w| w == *sep)
                .map(|p| p + sep.len())
        })
        .min()
        .filter(|&s| s <= go)
        .unwrap_or(0);
    Some(message[start..].to_vec())
}

/// 7plus-Teile einer gespeicherten Mail; das zweite Feld sagt, ob sie aus
/// den Rohbytes stammen (`false`: Rückfall auf den Text, best effort).
pub fn mail_parts(
    store: &Store,
    charset: MailCharset,
    id: i64,
) -> Result<(Vec<Vec<u8>>, bool), String> {
    let m = store
        .mail_get_visible(id)?
        .ok_or_else(|| "Mail nicht gefunden".to_string())?;
    if let Some(raw) = store.mail_raw(id)? {
        return Ok((
            find_parts(&raw).into_iter().map(<[u8]>::to_vec).collect(),
            true,
        ));
    }
    let Some(body) = m.body else {
        return Ok((Vec::new(), false));
    };
    if !body.contains(" go_7+. ") {
        return Ok((Vec::new(), false));
    }
    let bytes = encode_text(&body, charset);
    Ok((
        find_parts(&bytes).into_iter().map(<[u8]>::to_vec).collect(),
        false,
    ))
}

/// Hinweis bei Teilen aus dem Text an die Meldung hängen.
fn note_fallback(mut info: SevenPlusInfo, from_raw: bool) -> SevenPlusInfo {
    if !from_raw {
        info.message = Some(match info.message {
            Some(m) => format!("{m}; {MSG_FROM_TEXT}"),
            None => MSG_FROM_TEXT.to_string(),
        });
    }
    info
}

/// Stand zur ersten 7plus-Stelle der Mail (ohne etwas abzulegen); `None`
/// ohne 7plus.
pub fn check_parts(
    parts: &[Vec<u8>],
    from_raw: bool,
    download_dir: &Path,
) -> Option<SevenPlusInfo> {
    let first = parts.first()?;
    let info = Collector::new(download_dir)
        .peek(first)
        .unwrap_or_else(|e| SevenPlusInfo::error(first, e));
    Some(note_fallback(info, from_raw))
}

/// Alle Teile der Mail ablegen und, wenn vollständig, zusammensetzen; je
/// Teil ein Stand (Fehler als `message` mit `have` 0).
pub fn collect_parts(parts: &[Vec<u8>], from_raw: bool, download_dir: &Path) -> Vec<SevenPlusInfo> {
    let c = Collector::new(download_dir);
    parts
        .iter()
        .map(|p| {
            let info = c.add(p).unwrap_or_else(|e| SevenPlusInfo::error(p, e));
            note_fallback(info, from_raw)
        })
        .collect()
}

// ------------------------------------------------------------ Senden

/// Datei ist leer.
pub const MSG_EMPTY: &str = "Datei ist leer";
/// Datei über der allgemeinen Grenze (10 MB).
pub const MSG_FILE_TOO_BIG: &str = "Datei zu groß (höchstens 10 MB)";
/// Datei über der 7plus-Grenze (255 Teile × 512 Zeilen × 62 Bytes).
pub const MSG_TOO_BIG: &str = "Datei für 7plus zu groß (höchstens 8 094 720 Bytes)";

/// Ein ausgehender 7plus-Teil als Mail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingPart {
    /// `NAME.EXT 01/05 7+` (ASCII).
    pub subject: String,
    /// Vorschau für die Liste/Anzeige (wird nicht gesendet).
    pub preview: String,
    /// 7plus-Text, Zeilenende `\n`; geht unverändert in `raw_body`.
    pub bytes: Vec<u8>,
}

/// Alle Teile einer Datei.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutgoingSet {
    /// 8.3-Name groß (wie im Betreff).
    pub name: String,
    /// Zeilen je Teil.
    pub lines: u16,
    pub parts: Vec<OutgoingPart>,
}

/// Größe prüfen: 1 Byte bis 10 MB, für 7plus höchstens 8 094 720 Bytes.
pub fn check_size(size: u64) -> Result<(), String> {
    if size == 0 {
        Err(MSG_EMPTY.into())
    } else if size > MAX_SEND_BYTES {
        Err(MSG_FILE_TOO_BIG.into())
    } else if size > MAX_SIZE {
        Err(MSG_TOO_BIG.into())
    } else {
        Ok(())
    }
}

/// 8.3-Name in Großbuchstaben (`HALLO.TXT`).
pub fn name83_upper(name: &str) -> String {
    let (stem, ext) = dos_name(name);
    if ext.is_empty() {
        stem.to_ascii_uppercase()
    } else {
        format!("{}.{}", stem.to_ascii_uppercase(), ext.to_ascii_uppercase())
    }
}

/// 8.3-Name, Zeilen je Teil und Teilezahl; `lines` `None` = Standard (138).
pub fn plan_for(name: &str, size: u64, lines: Option<u16>) -> Result<(String, u16, u16), String> {
    check_size(size)?;
    let (l, n) = plan(size, lines.unwrap_or(DEFAULT_BLOCK_LINES))?;
    Ok((name83_upper(name), l, n))
}

/// Zahl mit Leerzeichen als Tausendertrenner (`8 556`).
pub fn group_digits(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Kodiert `data` (Originalname `name`, DOS-Zeit `dos_time`) zu Mails:
/// je Teil Betreff, deutsche Vorschau und die 7plus-Bytes.
pub fn outgoing(
    data: &[u8],
    name: &str,
    dos_time: u32,
    lines: Option<u16>,
) -> Result<OutgoingSet, String> {
    let (name83, lines, count) = plan_for(name, data.len() as u64, lines)?;
    let enc = encode(
        data,
        name,
        dos_time,
        &EncodeOpts {
            block_lines: lines,
            ..EncodeOpts::default()
        },
    )?;
    if enc.len() != usize::from(count) {
        return Err(format!("7plus: {} Teile statt {count} geplant", enc.len()));
    }
    let chunk = usize::from(lines) * LINE_BYTES;
    let parts = enc
        .into_iter()
        .zip(data.chunks(chunk))
        .map(|(p, d)| OutgoingPart {
            subject: subject(&name83, p.number, p.parts),
            preview: format!(
                "7plus-Teil {}/{} von {name83} ({} Bytes Daten, Binärtext)",
                p.number,
                p.parts,
                group_digits(d.len() as u64)
            ),
            bytes: p.bytes,
        })
        .collect();
    Ok(OutgoingSet {
        name: name83,
        lines,
        parts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::mail::{MailFolder, NewMail};

    const HALLO: &[u8] = include_bytes!("../../tests/fixtures/7plus/hallo.7pl");
    const MULTI1: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p01");
    const MULTI2: &[u8] = include_bytes!("../../tests/fixtures/7plus/multi.p02");

    fn latin1(b: &[u8]) -> String {
        b.iter().map(|&c| char::from(c)).collect()
    }

    fn insert(s: &Store, rid: &str, body: Option<String>, raw: Option<Vec<u8>>) -> i64 {
        s.mail_of("OE2WAO")
            .insert(&NewMail {
                folder: MailFolder::Inbox,
                board: String::new(),
                remote_id: rid.into(),
                article_no: None,
                radio_no: None,
                from_addr: "oe1abc@oe1xab".into(),
                to_addr: "oe2wao@oe2xzr".into(),
                subject: "HALLO.TXT 01/01 7+".into(),
                date_ms: None,
                size: 0,
                lines: 0,
                body,
                raw_headers: String::new(),
                unread: true,
                raw,
            })
            .unwrap()
            .unwrap()
    }

    /// Alle Dateien unter `dir` (relativ, sortiert).
    fn tree(dir: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    todo.push(p);
                } else {
                    out.push(p.strip_prefix(dir).unwrap().to_string_lossy().into_owned());
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn erkennung_und_rohtext() {
        assert!(contains_sevenplus(HALLO));
        assert!(!contains_sevenplus(b"go_7+. ohne Leerzeichen davor"));
        assert!(!contains_sevenplus(b"Hallo\n"));
        assert_eq!(raw_body_of(b"Subject: x\n\nHallo\n"), None);
        let mut msg = b"From: a\r\nSubject: HALLO.TXT 01/01 7+\r\n\r\nVorwort\r\n".to_vec();
        msg.extend_from_slice(HALLO);
        let body = raw_body_of(&msg).unwrap();
        assert!(body.starts_with(b"Vorwort\r\n"));
        assert!(body.ends_with(HALLO));
        // ohne Leerzeile: alles
        let mut msg = b"Subject: x\n".to_vec();
        msg.extend_from_slice(HALLO);
        assert_eq!(raw_body_of(&msg).unwrap(), msg);
        // Leerzeile erst hinter der Startzeile: nichts abschneiden
        let mut msg = HALLO.to_vec();
        msg.extend_from_slice(b"\n\nGruss\n");
        assert_eq!(raw_body_of(&msg).unwrap(), msg);
    }

    #[test]
    fn mail_parts_aus_rohbytes_und_rueckfall() {
        let s = Store::open_memory().unwrap();
        // Rohbytes: unabhängig vom Zeichensatz byte-genau
        let id = insert(&s, "r", Some("verfälscht".into()), Some(HALLO.to_vec()));
        let (parts, from_raw) = mail_parts(&s, MailCharset::Utf8, id).unwrap();
        assert!(from_raw);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0], HALLO.strip_suffix(b"\n").unwrap());
        // Rückfall: Text aus Latin-1 dekodiert
        let id = insert(&s, "t", Some(format!("Vorwort\n{}", latin1(HALLO))), None);
        let (parts, from_raw) = mail_parts(&s, MailCharset::Latin1, id).unwrap();
        assert!(!from_raw);
        assert_eq!(parts, vec![HALLO.strip_suffix(b"\n").unwrap().to_vec()]);
        // zwei Teile in einer Mail
        let mut both = MULTI1.to_vec();
        both.extend_from_slice(MULTI2);
        let id = insert(&s, "m", None, Some(both));
        assert_eq!(mail_parts(&s, MailCharset::Latin1, id).unwrap().0.len(), 2);
        // ohne 7plus bzw. ohne Text
        let id = insert(&s, "n", Some("Hallo\n".into()), None);
        assert_eq!(
            mail_parts(&s, MailCharset::Latin1, id).unwrap(),
            (Vec::new(), false)
        );
        let id = insert(&s, "o", None, None);
        assert!(mail_parts(&s, MailCharset::Latin1, id)
            .unwrap()
            .0
            .is_empty());
        assert_eq!(
            mail_parts(&s, MailCharset::Latin1, 9999).unwrap_err(),
            "Mail nicht gefunden"
        );
    }

    #[test]
    fn check_peek_aendert_nichts() {
        let t = tempfile::tempdir().unwrap();
        Collector::new(t.path()).add(MULTI2).unwrap();
        let before = tree(t.path());
        let i = check_parts(&[MULTI1.to_vec()], true, t.path()).unwrap();
        assert_eq!(
            (i.name.as_str(), i.part, i.parts, i.have, i.complete),
            ("MULTI.BIN", 1, 2, 1, false)
        );
        assert_eq!(i.message, None);
        assert_eq!(tree(t.path()), before, "peek legt nichts ab");
        assert_eq!(check_parts(&[], true, t.path()), None);
        // Rückfall: Hinweis
        let i = check_parts(&[MULTI1.to_vec()], false, t.path()).unwrap();
        assert_eq!(i.message.as_deref(), Some(MSG_FROM_TEXT));
        // kaputter Kopf: Fehlerstand statt Abbruch
        let i = check_parts(&[b" go_7+. kaputt".to_vec()], true, t.path()).unwrap();
        assert_eq!(i.have, 0);
        assert!(i.message.is_some());
    }

    /// DOS-Zeit der Fixtures (2024-05-17 13:45:30, Stopzeile `[58B16DAF]`).
    const TS: u32 = 0x58B1_6DAF;

    #[test]
    fn ausgehend_hallo_wie_fixture() {
        let set = outgoing(b"Hallo\n", "hallo.txt", TS, None).unwrap();
        assert_eq!((set.name.as_str(), set.lines), ("HALLO.TXT", 1));
        assert_eq!(set.parts.len(), 1);
        let p = &set.parts[0];
        assert_eq!(p.subject, "HALLO.TXT 01/01 7+");
        assert_eq!(p.bytes, HALLO, "Bytes wie ref7plus");
        assert_eq!(
            p.preview,
            "7plus-Teil 1/1 von HALLO.TXT (6 Bytes Daten, Binärtext)"
        );
        assert!(p.subject.is_ascii());
    }

    #[test]
    fn ausgehend_mehrteilig_vorschau_und_betreff() {
        let data: Vec<u8> = (0..100_000u32).map(|i| (i * 7) as u8).collect();
        let set = outgoing(&data, "Bild große Datei.jpeg", TS, None).unwrap();
        assert_eq!((set.name.as_str(), set.lines), ("BILD_GRO.JPE", 138));
        assert_eq!(set.parts.len(), 12);
        assert_eq!(set.parts[0].subject, "BILD_GRO.JPE 01/0C 7+");
        assert_eq!(set.parts[9].subject, "BILD_GRO.JPE 0A/0C 7+");
        assert_eq!(
            set.parts[0].preview,
            "7plus-Teil 1/12 von BILD_GRO.JPE (8 556 Bytes Daten, Binärtext)"
        );
        // letzter Teil: Rest 100 000 − 11 × 8 556 = 5 884
        assert_eq!(
            set.parts[11].preview,
            "7plus-Teil 12/12 von BILD_GRO.JPE (5 884 Bytes Daten, Binärtext)"
        );
        let enc = crate::transfer::sevenplus::encode(
            &data,
            "Bild große Datei.jpeg",
            TS,
            &crate::transfer::sevenplus::EncodeOpts::default(),
        )
        .unwrap();
        for (p, e) in set.parts.iter().zip(&enc) {
            assert_eq!(p.bytes, e.bytes);
        }
        assert!(set.parts.iter().all(|p| p.subject.is_ascii()));
    }

    #[test]
    fn ausgehend_groessen() {
        assert_eq!(check_size(0).unwrap_err(), MSG_EMPTY);
        assert!(check_size(1).is_ok());
        assert!(check_size(8_094_720).is_ok());
        assert_eq!(check_size(8_094_721).unwrap_err(), MSG_TOO_BIG);
        assert_eq!(check_size(9_000_000).unwrap_err(), MSG_TOO_BIG);
        assert_eq!(
            check_size(10 * 1024 * 1024 + 1).unwrap_err(),
            MSG_FILE_TOO_BIG
        );
        assert_eq!(outgoing(b"", "x", 0, None).unwrap_err(), MSG_EMPTY);
        // Zeilenwunsch: begrenzt, bei kleinen Dateien die nötigen
        assert_eq!(
            plan_for("a.b", 100_000, Some(138)).unwrap(),
            ("A.B".into(), 138, 12)
        );
        assert_eq!(
            plan_for("a.b", 100_000, None).unwrap(),
            ("A.B".into(), 138, 12)
        );
        assert_eq!(plan_for("a.b", 100_000, Some(512)).unwrap().2, 4);
        assert_eq!(plan_for("a.b", 10, Some(0)).unwrap(), ("A.B".into(), 1, 1));
        assert_eq!(group_digits(8_094_720), "8 094 720");
        assert_eq!(group_digits(556), "556");
        assert_eq!(group_digits(1_000), "1 000");
    }

    #[test]
    fn collect_zwei_mails_setzt_zusammen() {
        let t = tempfile::tempdir().unwrap();
        let a = collect_parts(&[MULTI1.to_vec()], true, t.path());
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].have, a[0].complete), (1, false));
        let b = collect_parts(&[MULTI2.to_vec()], true, t.path());
        assert!(b[0].complete, "{b:?}");
        let p = t.path().join("multi.bin");
        assert_eq!(b[0].path.as_deref(), Some(p.to_string_lossy().as_ref()));
        assert_eq!(std::fs::read(p).unwrap(), (0..200).collect::<Vec<u8>>());
        assert!(collect_parts(&[], true, t.path()).is_empty());
    }
}
