//! Protokoll für hamterm-Gegenstellen: Kennzeile (`[hamterm-<Version>-<Fähigkeiten>]`),
//! Anfrage (`[hamterm:info?]`) und Antwort mit Stationsdaten
//! (`[hamterm:info T <json>]` bzw. `[hamterm:info Z <base64 deflate>]`).
//! Rein (ohne I/O); der Zeilenfilter entfernt Steuerzeilen aus dem Textstrom.

use std::collections::BTreeMap;
use std::io::{Read, Write};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;

/// Längste akzeptierte Steuerzeile in Byte (ohne Zeilenende).
pub const MAX_CONTROL_LINE: usize = 4096;
/// Längster akzeptierter Feldwert in Zeichen.
pub const MAX_FIELD_CHARS: usize = 1000;
/// So lange (ms) wird eine angefangene, möglicherweise zur Steuerzeile gehörende Zeile zurückgehalten.
pub const HOLD_MS: u64 = 10_000;
/// Längste akzeptierte Version in der Kennzeile (Zeichen).
pub const MAX_VERSION_CHARS: usize = 32;
/// Zulässige Schlüssel der Stationsdaten.
pub const FIELDS: [&str; 6] = ["name", "qth", "locator", "email", "website", "note"];

/// Obergrenze für entpackte Daten (Schutz vor Dekompressionsbomben).
const MAX_INFLATED: u64 = 64 * 1024;
const REQUEST: &str = "[hamterm:info?]";
const REPLY_PREFIX: &str = "[hamterm:info ";
const SID_PREFIX: &str = "[hamterm";
const MODE_OFFER_PREFIX: &str = "[hamterm:mode? ";
pub(crate) const MODE_ACCEPT_PREFIX: &str = "[hamterm:mode ";
const MODE_REJECT: &str = "[hamterm:mode -]";
/// Höchste vom Programm unterstützte Version des hamterm-Modus
/// (1: Blöcke, Chat roh, Datei; 2: dazu Chat-Kompression und Datei-Kanal v2:
/// OFFER mit 45-Byte-Kopf, ACCEPT mit Offset, Deflate-Strom, Fortsetzen;
/// 3: dazu Handshake mit Stationsschlüsseln und Prüfzeichen, Protokoll 9).
/// Version 3 nur mit verfügbarem Stationsschlüssel, sonst höchstens 2.
pub const MODE_VERSION: u8 = 3;

/// Empfangene Stationsdaten: nur Schlüssel aus `FIELDS`, Werte unverändert, ohne leere.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct PeerInfo {
    pub fields: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlLine {
    Sid {
        version: String,
        caps: String,
    },
    InfoRequest,
    InfoReply(Result<PeerInfo, String>),
    /// Angebot des hamterm-Modus (nur von der rufenden Seite) mit Version.
    ModeOffer {
        version: u8,
    },
    /// Annahme mit der vereinbarten Version (kleinere von eigener und angebotener).
    ModeAccept {
        version: u8,
    },
    /// Ablehnung: Modus bleibt aus.
    ModeReject,
}

/// Erkennt eine Steuerzeile; `line` ohne Zeilenende. `None` = normaler Text.
pub fn parse_control(line: &str) -> Option<ControlLine> {
    if line.len() > MAX_CONTROL_LINE {
        return None;
    }
    if line == REQUEST {
        return Some(ControlLine::InfoRequest);
    }
    if let Some(rest) = line.strip_prefix(REPLY_PREFIX) {
        let body = rest.strip_suffix(']')?;
        return Some(ControlLine::InfoReply(decode_reply(body)));
    }
    if line == MODE_REJECT {
        return Some(ControlLine::ModeReject);
    }
    if let Some(rest) = line.strip_prefix(MODE_OFFER_PREFIX) {
        return parse_mode_version(rest).map(|version| ControlLine::ModeOffer { version });
    }
    if let Some(rest) = line.strip_prefix(MODE_ACCEPT_PREFIX) {
        return parse_mode_version(rest).map(|version| ControlLine::ModeAccept { version });
    }
    parse_sid(line)
}

/// `<Version>]` mit Version 1..=255 (nur Ziffern).
fn parse_mode_version(rest: &str) -> Option<u8> {
    let digits = rest.strip_suffix(']')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u8>().ok().filter(|v| *v >= 1)
}

/// Angebot mit der eigenen Höchstversion `version` (sonst `MODE_VERSION`).
pub fn mode_offer_line(version: u8) -> String {
    format!("{MODE_OFFER_PREFIX}{version}]")
}

pub fn mode_accept_line(version: u8) -> String {
    format!("{MODE_ACCEPT_PREFIX}{version}]")
}

pub fn mode_reject_line() -> String {
    MODE_REJECT.to_string()
}

fn parse_sid(line: &str) -> Option<ControlLine> {
    let rest = line.strip_prefix("[hamterm-")?.strip_suffix(']')?;
    let first = rest.chars().next()?;
    if !first.is_ascii_digit()
        || !rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return None;
    }
    // Letzter Abschnitt zählt nur dann als Fähigkeiten, wenn er ausschließlich A-Z enthält.
    let (version, caps) = match rest.rsplit_once('-') {
        Some((v, c))
            if !v.is_empty() && !c.is_empty() && c.chars().all(|c| c.is_ascii_uppercase()) =>
        {
            (v, c)
        }
        _ => (rest, ""),
    };
    // Überlange Versionen sind keine Kennzeile (nur ASCII, daher Byte = Zeichen).
    if version.len() > MAX_VERSION_CHARS {
        return None;
    }
    Some(ControlLine::Sid {
        version: version.to_string(),
        caps: caps.to_string(),
    })
}

/// `body` = `<T|Z> <Nutzdaten>`.
fn decode_reply(body: &str) -> Result<PeerInfo, String> {
    let (kind, data) = body
        .split_once(' ')
        .ok_or_else(|| "Antwort ohne Nutzdaten".to_string())?;
    let json = match kind {
        "T" => data.to_string(),
        "Z" => {
            let raw = STANDARD
                .decode(data)
                .map_err(|e| format!("Base64 ungültig: {e}"))?;
            let mut out = Vec::new();
            DeflateDecoder::new(raw.as_slice())
                .take(MAX_INFLATED + 1)
                .read_to_end(&mut out)
                .map_err(|e| format!("Entpacken fehlgeschlagen: {e}"))?;
            if out.len() as u64 > MAX_INFLATED {
                return Err("Entpackte Daten zu groß".into());
            }
            String::from_utf8(out).map_err(|_| "Entpackte Daten kein UTF-8".to_string())?
        }
        other => return Err(format!("Unbekannte Kodierung: {other}")),
    };
    let value: serde_json::Value =
        serde_json::from_str(&json).map_err(|e| format!("JSON ungültig: {e}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "JSON ist kein Objekt".to_string())?;
    let mut fields = BTreeMap::new();
    for key in FIELDS {
        let value = obj.get(key).and_then(|v| v.as_str());
        if let Some(s) = value.filter(|s| !s.is_empty() && s.chars().count() <= MAX_FIELD_CHARS) {
            fields.insert(key.to_string(), s.to_string());
        }
    }
    Ok(PeerInfo { fields })
}

pub fn info_request_line() -> String {
    REQUEST.to_string()
}

/// Reihenfolge, in der Felder entfallen, wenn die Antwortzeile zu lang wird
/// (der Locator bleibt immer, er ist kurz).
const DROP_ORDER: [&str; 5] = ["note", "website", "email", "qth", "name"];

/// Antwortzeile mit den eigenen Stationsdaten, reines ASCII; die kürzere von T und Z.
/// Passt sie nicht in `MAX_CONTROL_LINE`, entfallen Felder nach `DROP_ORDER`,
/// damit die Gegenstelle sie noch als Steuerzeile liest.
pub fn info_reply_line(st: &crate::settings::CallSettings) -> String {
    let mut map = reply_map(st);
    let mut line = reply_line_for(&map);
    for key in DROP_ORDER {
        if line.len() <= MAX_CONTROL_LINE {
            break;
        }
        if map.remove(key).is_some() {
            line = reply_line_for(&map);
        }
    }
    line
}

/// Nicht-leere eigene Stationsdaten, je Feld auf `MAX_FIELD_CHARS` gekürzt.
fn reply_map(st: &crate::settings::CallSettings) -> serde_json::Map<String, serde_json::Value> {
    let values = [
        ("name", &st.name),
        ("qth", &st.qth),
        ("locator", &st.locator),
        ("email", &st.email),
        ("website", &st.website),
        ("note", &st.note),
    ];
    let mut map = serde_json::Map::new();
    for (key, value) in values {
        if value.trim().is_empty() {
            continue;
        }
        let cut: String = value.chars().take(MAX_FIELD_CHARS).collect();
        map.insert(key.to_string(), serde_json::Value::String(cut));
    }
    map
}

fn reply_line_for(map: &serde_json::Map<String, serde_json::Value>) -> String {
    let json = ascii_escape(&serde_json::to_string(map).unwrap_or_else(|_| "{}".into()));
    let plain = format!("{REPLY_PREFIX}T {json}]");

    let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
    let packed = enc
        .write_all(json.as_bytes())
        .and_then(|_| enc.finish())
        .map(|b| format!("{REPLY_PREFIX}Z {}]", STANDARD.encode(b)));
    match packed {
        Ok(z) if z.len() < plain.len() => z,
        _ => plain,
    }
}

/// Nicht-ASCII-Zeichen als `\uXXXX` (UTF-16); steht nur innerhalb von JSON-Strings.
fn ascii_escape(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for c in json.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut buf = [0u16; 2];
            for unit in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// Entfernt Steuerzeilen aus dem Textstrom. Eine angefangene Zeile, die ein
/// Präfix von `[hamterm` ist oder damit beginnt, wird bis zum Zeilenende
/// (höchstens `HOLD_MS`, `MAX_CONTROL_LINE` Byte) zurückgehalten.
#[derive(Debug, Default)]
pub struct ControlFilter {
    pending: String,
    since: u64,
}

impl ControlFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Liefert den Text ohne Steuerzeilen und die erkannten Zeilen in Reihenfolge.
    pub fn push(&mut self, text: &str, now: u64) -> (String, Vec<ControlLine>) {
        let had_pending = !self.pending.is_empty();
        let mut buf = std::mem::take(&mut self.pending);
        buf.push_str(text);
        let mut out = String::new();
        let mut found = Vec::new();
        let mut rest = buf.as_str();
        let mut fresh = !had_pending;
        while let Some(pos) = rest.find('\n') {
            let (line, tail) = rest.split_at(pos + 1);
            let content = line[..pos].strip_suffix('\r').unwrap_or(&line[..pos]);
            match parse_control(content) {
                Some(c) => found.push(c),
                None => out.push_str(line),
            }
            rest = tail;
            fresh = true;
        }
        if holdable(rest) {
            self.pending = rest.to_string();
            if fresh {
                self.since = now;
            }
        } else {
            out.push_str(rest);
        }
        (out, found)
    }

    /// Zeitpunkt (ms), zu dem Zurückgehaltenes freizugeben ist.
    pub fn next_deadline(&self) -> Option<u64> {
        (!self.pending.is_empty()).then(|| self.since + HOLD_MS)
    }

    /// Gibt Zurückgehaltenes als Text aus.
    pub fn flush(&mut self) -> String {
        std::mem::take(&mut self.pending)
    }

    pub fn reset(&mut self) {
        self.pending.clear();
    }
}

fn holdable(partial: &str) -> bool {
    !partial.is_empty()
        && partial.len() <= MAX_CONTROL_LINE
        && (partial.starts_with(SID_PREFIX) || SID_PREFIX.starts_with(partial))
}

#[cfg(test)]
mod tests {
    #[test]
    fn mode_lines_parse() {
        assert_eq!(
            parse_control("[hamterm:mode? 1]"),
            Some(ControlLine::ModeOffer { version: 1 })
        );
        assert_eq!(
            parse_control("[hamterm:mode 3]"),
            Some(ControlLine::ModeAccept { version: 3 })
        );
        assert_eq!(
            parse_control("[hamterm:mode 255]"),
            Some(ControlLine::ModeAccept { version: 255 })
        );
        assert_eq!(
            parse_control("[hamterm:mode -]"),
            Some(ControlLine::ModeReject)
        );
        for bad in [
            "[hamterm:mode? x]",
            "[hamterm:mode? 0]",
            "[hamterm:mode? 256]",
            "[hamterm:mode? -]",
            "[hamterm:mode 0]",
            "[hamterm:mode ]",
            "[hamterm:mode? 1 ]",
        ] {
            assert_eq!(parse_control(bad), None, "{bad}");
        }
        assert_eq!(mode_offer_line(MODE_VERSION), "[hamterm:mode? 3]");
        assert_eq!(mode_offer_line(1), "[hamterm:mode? 1]");
        assert_eq!(mode_accept_line(1), "[hamterm:mode 1]");
        assert_eq!(mode_reject_line(), "[hamterm:mode -]");
        assert_eq!(MODE_VERSION, 3);
    }

    #[test]
    fn mode_lines_fit_budget() {
        // Zeile + Zeilenende innerhalb des Budgets von 200 Byte.
        assert!(mode_offer_line(255).len() < 200 && mode_accept_line(1).len() < 200);
    }

    #[test]
    fn mode_lines_are_filtered_from_text() {
        let mut f = ControlFilter::new();
        let (t, c) = f.push(
            "a
[hamterm:mode? 1]
b
",
            0,
        );
        assert_eq!(
            t,
            "a
b
"
        );
        assert_eq!(c, vec![ControlLine::ModeOffer { version: 1 }]);
        let (t, c) = f.push(
            "[hamterm:mode -]
[hamterm:mode 1]
",
            0,
        );
        assert_eq!(t, "");
        assert_eq!(
            c,
            vec![
                ControlLine::ModeReject,
                ControlLine::ModeAccept { version: 1 }
            ]
        );
    }

    use super::*;
    use crate::settings::CallSettings;

    fn sid(v: &str, c: &str) -> Option<ControlLine> {
        Some(ControlLine::Sid {
            version: v.into(),
            caps: c.into(),
        })
    }

    #[test]
    fn parse_sid() {
        assert_eq!(parse_control("[hamterm-0.1.1]"), sid("0.1.1", ""));
        assert_eq!(parse_control("[hamterm-0.2.0-CZ]"), sid("0.2.0", "CZ"));
        assert_eq!(parse_control("[hamterm-0.3.0-CZQ]"), sid("0.3.0", "CZQ"));
        assert_eq!(parse_control("[hamterm-1.0.0-rc1]"), sid("1.0.0-rc1", ""));
        for s in [
            "[hamterm ist toll]",
            "x [hamterm-0.1.1]",
            "[hamterm-]",
            "[FBB-7.0-ABFHM$]",
        ] {
            assert_eq!(parse_control(s), None, "{s}");
        }
    }

    #[test]
    fn parse_sid_version_limit() {
        let v32 = format!("1.{}", "0".repeat(30));
        assert_eq!(parse_control(&format!("[hamterm-{v32}]")), sid(&v32, ""));
        assert_eq!(
            parse_control(&format!("[hamterm-{v32}-CZ]")),
            sid(&v32, "CZ")
        );
        let v33 = format!("{v32}0");
        assert_eq!(parse_control(&format!("[hamterm-{v33}]")), None);
        assert_eq!(parse_control(&format!("[hamterm-{v33}-CZ]")), None);
    }

    #[test]
    fn reply_too_long_drops_fields() {
        // Wechselnde Umlaute/Akzentbuchstaben, damit die Kompression nicht alles rettet.
        let mut seed = 12345u32;
        let mut umlauts = || -> String {
            (0..MAX_FIELD_CHARS)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    char::from_u32(0xC0 + (seed >> 16) % 0xC0).unwrap()
                })
                .collect()
        };
        let u = umlauts();
        let st = CallSettings {
            name: umlauts(),
            qth: umlauts(),
            locator: "JN67NT".into(),
            email: umlauts(),
            website: umlauts(),
            note: umlauts(),
            ..CallSettings::default()
        };
        assert!(
            reply_line_for(&reply_map(&st)).len() > MAX_CONTROL_LINE,
            "Test braucht Überlänge"
        );
        let line = info_reply_line(&st);
        assert!(line.len() <= MAX_CONTROL_LINE, "{}", line.len());
        let Some(ControlLine::InfoReply(Ok(p))) = parse_control(&line) else {
            panic!("keine Antwort: {line}");
        };
        assert_eq!(p.fields["locator"], "JN67NT");
        assert!(!p.fields.contains_key("note"), "Bemerkung entfällt zuerst");
        // Kurze Felder bleiben vollständig erhalten.
        let small = CallSettings {
            note: u.clone(),
            ..full_station()
        };
        let Some(ControlLine::InfoReply(Ok(p))) = parse_control(&info_reply_line(&small)) else {
            panic!("keine Antwort");
        };
        assert_eq!(p.fields.len(), 6);
    }

    #[test]
    fn parse_request() {
        assert_eq!(
            parse_control("[hamterm:info?]"),
            Some(ControlLine::InfoRequest)
        );
        assert_eq!(parse_control("[hamterm:info? ]"), None);
    }

    fn full_station() -> CallSettings {
        CallSettings {
            name: "Mike".into(),
            qth: "Salzburg".into(),
            locator: "JN67NT".into(),
            email: "a@b.at".into(),
            website: "https://x.at".into(),
            note: "Grüße".into(),
            ..CallSettings::default()
        }
    }

    fn expect_full(line: &str) {
        let Some(ControlLine::InfoReply(Ok(p))) = parse_control(line) else {
            panic!("keine Antwort: {line}");
        };
        assert_eq!(p.fields.len(), 6);
        assert_eq!(p.fields["name"], "Mike");
        assert_eq!(p.fields["note"], "Grüße");
    }

    #[test]
    fn reply_roundtrip_plain_and_compressed() {
        let line = info_reply_line(&full_station());
        assert!(line.is_ascii());
        assert!(line.starts_with("[hamterm:info "));
        expect_full(&line);

        let json = r#"{"name":"Mike","qth":"Salzburg","locator":"JN67NT","email":"a@b.at","website":"https://x.at","note":"Grüße"}"#;
        expect_full(&format!("[hamterm:info T {json}]"));
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
        enc.write_all(json.as_bytes()).unwrap();
        let z = STANDARD.encode(enc.finish().unwrap());
        expect_full(&format!("[hamterm:info Z {z}]"));
    }

    #[test]
    fn reply_picks_shorter() {
        let small = CallSettings {
            name: "A".into(),
            ..CallSettings::default()
        };
        assert!(info_reply_line(&small).starts_with("[hamterm:info T "));
        let big = CallSettings {
            note: "abc ".repeat(900),
            ..CallSettings::default()
        };
        let line = info_reply_line(&big);
        assert!(line.starts_with("[hamterm:info Z "), "{line}");
        let plain = format!(
            "[hamterm:info T {{\"note\":\"{}\"}}]",
            "abc "
                .repeat(900)
                .chars()
                .take(MAX_FIELD_CHARS)
                .collect::<String>()
        );
        assert!(line.len() <= plain.len());
    }

    #[test]
    fn reply_ignores_unknown_and_bad_values() {
        let long = "x".repeat(1001);
        let line = format!(
            r#"[hamterm:info T {{"name":"A","shoe":"42","qth":7,"email":null,"note":"{long}"}}]"#
        );
        let Some(ControlLine::InfoReply(Ok(p))) = parse_control(&line) else {
            panic!("keine Antwort");
        };
        assert_eq!(p.fields.len(), 1);
        assert_eq!(p.fields["name"], "A");
    }

    #[test]
    fn reply_unreadable() {
        for s in [
            "[hamterm:info T {kaputt]",
            "[hamterm:info Z !!!]",
            "[hamterm:info X abc]",
        ] {
            assert!(
                matches!(parse_control(s), Some(ControlLine::InfoReply(Err(_)))),
                "{s}"
            );
        }
    }

    #[test]
    fn empty_fields_omitted() {
        assert_eq!(
            info_reply_line(&CallSettings::default()),
            "[hamterm:info T {}]"
        );
    }

    #[test]
    fn over_long_line_is_text() {
        let mut s = String::from("[hamterm:info T ");
        s.push_str(&"x".repeat(MAX_CONTROL_LINE + 1 - s.len()));
        assert_eq!(s.len(), 4097);
        assert_eq!(parse_control(&s), None);
    }

    #[test]
    fn filter_removes_control_lines_and_keeps_text() {
        let mut f = ControlFilter::new();
        let (t, c) = f.push("Hallo\n[hamterm-0.1.1]\nWelt\n", 0);
        assert_eq!(t, "Hallo\nWelt\n");
        assert_eq!(c, vec![sid("0.1.1", "").unwrap()]);
    }

    #[test]
    fn filter_holds_partial_control_line() {
        let mut f = ControlFilter::new();
        assert_eq!(f.push("ab\n[hamt", 0), ("ab\n".to_string(), vec![]));
        assert_eq!(
            f.push("erm:info?]\n", 50),
            (String::new(), vec![ControlLine::InfoRequest])
        );
        assert_eq!(f.push("[hamterm ist", 0), (String::new(), vec![]));
        assert_eq!(
            f.push(" toll]\n", 10),
            ("[hamterm ist toll]\n".to_string(), vec![])
        );
    }

    #[test]
    fn filter_passes_normal_partial_lines_immediately() {
        let mut f = ControlFilter::new();
        assert_eq!(f.push("Prompt> ", 0), ("Prompt> ".to_string(), vec![]));
        assert_eq!(f.next_deadline(), None);
    }

    #[test]
    fn filter_releases_after_hold_or_limit() {
        let mut f = ControlFilter::new();
        assert_eq!(f.push("[hamterm:info T {", 0).0, "");
        assert_eq!(f.next_deadline(), Some(10_000));
        assert_eq!(f.flush(), "[hamterm:info T {");
        assert_eq!(f.next_deadline(), None);
        let big = format!("[hamterm:info T {}", "x".repeat(MAX_CONTROL_LINE - 15));
        assert_eq!(big.len(), 4097);
        assert_eq!(f.push(&big, 0).0, big);
        assert_eq!(f.next_deadline(), None);
    }
}
