//! MIME-Mails mit Anhang zerlegen (OpenBCM liefert Binärmails über POP3 als
//! `multipart/mixed` mit base64-Anhang). Tolerant: Parameter dürfen ohne
//! Strichpunkt in einer eingerückten Folgezeile stehen (so schreibt es die
//! Box), Groß-/Kleinschreibung egal. Die gespeicherte Mail bleibt unverändert;
//! zerlegt wird beim Anzeigen bzw. Speichern eines Anhangs.

use base64::engine::general_purpose::GeneralPurpose;
use base64::engine::{DecodePaddingMode, GeneralPurposeConfig};
use base64::Engine as _;
use serde::Serialize;

use super::parse::decode_encoded_words;

/// Ein Anhang (ohne Inhalt) für die Anzeige.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Attachment {
    /// Laufende Nummer in der Mail (ab 0), Schlüssel für Speichern/Vorschau.
    pub index: u32,
    /// Dateiname, für das Dateisystem bereinigt.
    pub name: String,
    /// Inhaltstyp klein geschrieben, z. B. `image/jpeg`.
    pub mime: String,
    /// Größe nach dem Dekodieren in Byte.
    pub size: u64,
    /// Bild, das die Oberfläche zeigen kann (am Inhalt erkannt: JPEG, PNG,
    /// GIF, BMP, WebP; die Box schreibt oft nur `application/x-binary`).
    pub image: Option<&'static str>,
}

/// Zerlegte Mail: lesbarer Text und Anhänge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MimeView {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

/// base64 mit und ohne Auffüllung.
const B64: GeneralPurpose = GeneralPurpose::new(
    &base64::alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Kopfzeilen samt Folgezeilen (zusammengefügt mit Leerzeichen).
pub(crate) fn parse_headers(block: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in block.lines() {
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            let last = out.last_mut().expect("nicht leer");
            last.1.push(' ');
            last.1.push_str(line.trim());
        } else if let Some((n, v)) = line.split_once(':') {
            out.push((n.trim().to_string(), v.trim().to_string()));
        }
    }
    out
}

pub(crate) fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Hauptwert eines Kopfes (vor `;` bzw. Leerraum), klein geschrieben.
fn main_value(v: &str) -> String {
    v.split([';', ' ', '\t'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

/// `%XX` auflösen (RFC 2231).
fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if let Some(x) = s
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(x);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Parameter `key` eines Kopfwerts, auch ohne Strichpunkt davor; `key*=`
/// (RFC 2231, `utf-8''…`) und RFC 2047 werden aufgelöst.
fn param(v: &str, key: &str) -> Option<String> {
    let lower = v.to_ascii_lowercase();
    let mut from = 0;
    while let Some(pos) = lower[from..].find(key) {
        let at = from + pos;
        from = at + key.len();
        let before_ok =
            at == 0 || matches!(lower.as_bytes()[at - 1], b' ' | b'\t' | b';' | b'"' | b'\n');
        if !before_ok {
            continue;
        }
        let rest = &v[at + key.len()..];
        let (ext, rest) = match rest.strip_prefix('*') {
            Some(r) => (true, r),
            None => (false, rest),
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let raw = if let Some(q) = rest.strip_prefix('"') {
            q.split('"').next().unwrap_or("").to_string()
        } else {
            rest.split([';', ' ', '\t'])
                .next()
                .unwrap_or("")
                .to_string()
        };
        if ext {
            // charset'sprache'wert
            let mut it = raw.splitn(3, '\'');
            let (cs, _, val) = (it.next(), it.next(), it.next());
            let Some(val) = val else {
                return Some(raw);
            };
            let bytes = percent_decode(val);
            let utf8 = cs.is_some_and(|c| c.eq_ignore_ascii_case("utf-8"));
            return Some(if utf8 {
                String::from_utf8_lossy(&bytes).into_owned()
            } else {
                bytes.iter().map(|&b| b as char).collect()
            });
        }
        return Some(decode_encoded_words(&raw));
    }
    None
}

/// Quoted-Printable dekodieren.
fn decode_qp(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let lines: Vec<&str> = s.split('\n').collect();
    for (k, line) in lines.iter().enumerate() {
        let line = line.trim_end_matches(['\r', ' ', '\t']);
        let b = line.as_bytes();
        let mut i = 0;
        let mut soft = false;
        while i < b.len() {
            if b[i] == b'=' {
                if i + 1 == b.len() {
                    soft = true;
                    break;
                }
                if let Some(x) = line
                    .get(i + 1..i + 3)
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
                    out.push(x);
                    i += 3;
                    continue;
                }
            }
            out.push(b[i]);
            i += 1;
        }
        if !soft && k + 1 < lines.len() {
            out.push(b'\n');
        }
    }
    out
}

/// Inhalt eines Teils nach `Content-Transfer-Encoding`.
fn decode_body(h: &[(String, String)], body: &str) -> Vec<u8> {
    let cte = header(h, "Content-Transfer-Encoding")
        .map(main_value)
        .unwrap_or_default();
    match cte.as_str() {
        "base64" => {
            let clean: Vec<u8> = body
                .bytes()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'='))
                .collect();
            // Auffüllung mitten im Text (zusammengehängte Blöcke) abschneiden.
            let end = clean.iter().position(|&c| c == b'=').unwrap_or(clean.len());
            let mut data = &clean[..end];
            // Unvollständiges Schlussquartett (1 Zeichen) ist nicht dekodierbar.
            if data.len() % 4 == 1 {
                data = &data[..data.len() - 1];
            }
            B64.decode(data).unwrap_or_default()
        }
        "quoted-printable" => decode_qp(body),
        _ => body.as_bytes().to_vec(),
    }
}

/// Bytes eines Textteils als Text (UTF-8 bevorzugt, sonst Latin-1).
fn bytes_to_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Teile zwischen den Trennzeilen `--boundary` (Präambel und Epilog fallen weg).
fn split_multipart<'a>(body: &'a str, boundary: &str) -> Vec<&'a str> {
    let delim = format!("--{boundary}");
    let mut parts = Vec::new();
    let mut start: Option<usize> = None;
    let mut pos = 0;
    for line in body.split_inclusive('\n') {
        let t = line.trim_end();
        if t == delim || t == format!("{delim}--") {
            if let Some(s) = start {
                // Zeilenende vor der Trennzeile gehört zur Trennzeile.
                let mut end = pos;
                if body[..end].ends_with('\n') {
                    end -= 1;
                }
                if body[..end].ends_with('\r') {
                    end -= 1;
                }
                parts.push(&body[s..end.max(s)]);
            }
            if t.ends_with("--") && t != delim {
                return parts;
            }
            start = Some(pos + line.len());
        }
        pos += line.len();
    }
    // Ohne Schlusszeile: letzter Teil bis zum Ende.
    if let Some(s) = start {
        if s < body.len() {
            parts.push(&body[s..]);
        }
    }
    parts
}

/// Teil in Kopf und Inhalt trennen (erste Leerzeile).
fn split_part(raw: &str) -> (Vec<(String, String)>, &str) {
    let mut pos = 0;
    for line in raw.split_inclusive('\n') {
        if line.trim_end_matches(['\r', '\n']).is_empty() {
            return (parse_headers(&raw[..pos]), &raw[pos + line.len()..]);
        }
        pos += line.len();
    }
    (parse_headers(raw), "")
}

/// Bildtyp am Dateianfang.
pub fn image_type(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"BM") && data.len() > 26 {
        Some("image/bmp")
    } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Endung für Anhänge ohne Namen.
fn ext_for(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "text/html" => "html",
        "text/plain" => "txt",
        "application/zip" | "application/x-zip-compressed" => "zip",
        "application/pdf" => "pdf",
        _ => "bin",
    }
}

struct Walk {
    texts: Vec<String>,
    files: Vec<(Attachment, Vec<u8>)>,
    depth: u8,
}

impl Walk {
    fn part(&mut self, h: &[(String, String)], body: &str) {
        let ct_raw = header(h, "Content-Type").unwrap_or("text/plain");
        let ct = main_value(ct_raw);
        if ct.starts_with("multipart/") && self.depth < 8 {
            if let Some(b) = param(ct_raw, "boundary") {
                let parts = split_multipart(body, &b);
                self.depth += 1;
                if ct == "multipart/alternative" {
                    // Eine Fassung: bevorzugt Text.
                    let pick = parts
                        .iter()
                        .map(|p| split_part(p))
                        .find(|(ph, _)| {
                            main_value(header(ph, "Content-Type").unwrap_or("text/plain"))
                                == "text/plain"
                        })
                        .or_else(|| parts.first().map(|p| split_part(p)));
                    if let Some((ph, pb)) = pick {
                        self.part(&ph, pb);
                    }
                } else {
                    for p in parts {
                        let (ph, pb) = split_part(p);
                        self.part(&ph, pb);
                    }
                }
                self.depth -= 1;
                return;
            }
        }
        let disp = header(h, "Content-Disposition").unwrap_or("");
        let name = param(disp, "filename").or_else(|| param(ct_raw, "name"));
        let attachment = main_value(disp) == "attachment" || name.is_some();
        let data = decode_body(h, body);
        if ct == "text/plain" && !attachment {
            self.texts.push(bytes_to_text(&data));
            return;
        }
        let index = self.files.len() as u32;
        let name = match name.filter(|n| !n.trim().is_empty()) {
            Some(n) => crate::transfer::files::safe_name(&n),
            None => format!("anhang-{}.{}", index + 1, ext_for(&ct)),
        };
        self.files.push((
            Attachment {
                index,
                name,
                mime: ct,
                size: data.len() as u64,
                image: image_type(&data),
            },
            data,
        ));
    }
}

/// Die Mail ist MIME mit mehr als nur einfachem Text.
fn is_mime(h: &[(String, String)]) -> bool {
    let ct = main_value(header(h, "Content-Type").unwrap_or("text/plain"));
    let cte = header(h, "Content-Transfer-Encoding")
        .map(main_value)
        .unwrap_or_default();
    ct.starts_with("multipart/")
        || ct != "text/plain"
        || cte == "base64"
        || cte == "quoted-printable"
}

fn walk(raw_headers: &str, body: &str) -> Option<Walk> {
    let h = parse_headers(raw_headers);
    if !is_mime(&h) {
        return None;
    }
    let mut w = Walk {
        texts: Vec::new(),
        files: Vec::new(),
        depth: 0,
    };
    w.part(&h, body);
    Some(w)
}

/// Mail zerlegen; `None`, wenn sie kein MIME (bzw. nur einfacher Text) ist –
/// dann bleibt der Text, wie er ist.
pub fn view(raw_headers: &str, body: &str) -> Option<MimeView> {
    let w = walk(raw_headers, body)?;
    let text = w
        .texts
        .iter()
        .map(|t| t.trim_end_matches('\n'))
        .collect::<Vec<_>>()
        .join("\n\n");
    Some(MimeView {
        text: if text.is_empty() { text } else { text + "\n" },
        attachments: w.files.into_iter().map(|(a, _)| a).collect(),
    })
}

// ---------------------------------------------------------------- Senden

/// Datei für [`build_mixed`].
pub struct OutFile<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
}

/// MIME-Name des Zeichensatzes der Box.
pub fn charset_label(c: crate::settings::MailCharset) -> &'static str {
    use crate::settings::MailCharset;
    match c {
        MailCharset::Latin1 => "iso-8859-1",
        MailCharset::Utf8 => "utf-8",
        MailCharset::Cp437 => "ibm437",
    }
}

/// Inhaltstyp nach der Dateiendung (sonst `application/octet-stream`).
pub fn mime_for_name(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Parameter `name`/`filename`: ASCII in Anführungszeichen, sonst nach
/// RFC 2231 (`name*=utf-8''…`).
fn name_params(name: &str) -> (String, String) {
    let clean: String = name
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '"' | '\\'))
        .collect();
    if clean.is_ascii() {
        (format!("name=\"{clean}\""), format!("filename=\"{clean}\""))
    } else {
        let mut pct = String::new();
        for b in clean.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_') {
                pct.push(b as char);
            } else {
                pct.push_str(&format!("%{b:02X}"));
            }
        }
        (
            format!("name*=utf-8''{pct}"),
            format!("filename*=utf-8''{pct}"),
        )
    }
}

/// Baut eine MIME-Mail aus Text (Zeichensatz `charset`, 8 Bit; beim Senden
/// wie gewohnt in den Zeichensatz der Box umgesetzt) und Anhängen (base64,
/// Zeilen zu 76 Zeichen). Liefert (Kopfzeilen, Text); Zeilenende `\n`.
pub fn build_mixed(
    text: &str,
    charset: &str,
    files: &[OutFile],
    boundary: &str,
) -> (String, String) {
    use base64::Engine;
    let headers =
        format!("MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=\"{boundary}\"");
    let mut body = String::from("This is a multi-part message in MIME format.\n\n");
    body.push_str(&format!(
        "--{boundary}\nContent-Type: text/plain; charset={charset}\n\
         Content-Transfer-Encoding: 8bit\n\n"
    ));
    body.push_str(text.trim_end_matches('\n'));
    body.push('\n');
    for f in files {
        let (name, filename) = name_params(f.name);
        body.push_str(&format!(
            "--{boundary}\nContent-Type: {}; {name}\nContent-Disposition: attachment; {filename}\n\
             Content-Transfer-Encoding: base64\n\n",
            mime_for_name(f.name)
        ));
        let b64 = base64::engine::general_purpose::STANDARD.encode(f.data);
        for chunk in b64.as_bytes().chunks(76) {
            body.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            body.push('\n');
        }
    }
    body.push_str(&format!("--{boundary}--\n"));
    (headers, body)
}

/// Zufällige Grenze für [`build_mixed`].
pub fn new_boundary() -> String {
    use rand::RngCore;
    let mut b = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut b);
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("hamterm-{hex}")
}

/// Anhang `index` samt Inhalt.
pub fn attachment(raw_headers: &str, body: &str, index: u32) -> Option<(Attachment, Vec<u8>)> {
    walk(raw_headers, body)?
        .files
        .into_iter()
        .find(|(a, _)| a.index == index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eigene MIME-Mail: Text und Anhänge kommen über die eigene Zerlegung
    /// unverändert zurück (auch Umlaute im Namen, alle Bytewerte).
    #[test]
    fn built_mail_roundtrips() {
        let data: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        let files = [
            OutFile {
                name: "bild.JPG",
                data: &data,
            },
            OutFile {
                name: "Grüße \"x\".txt",
                data: b"abc",
            },
        ];
        let (h, b) = build_mixed("Hallo Ölf\n\n", "iso-8859-1", &files, "B1");
        assert!(h.contains("multipart/mixed") && h.contains("boundary=\"B1\""));
        assert!(b
            .lines()
            .all(|l| l.len() <= 76 || !l.is_ascii() || l.starts_with("Content-")));
        let v = view(&h, &b).unwrap();
        assert_eq!(v.text, "Hallo Ölf\n");
        assert_eq!(v.attachments.len(), 2);
        assert_eq!(v.attachments[0].name, "bild.JPG");
        assert_eq!(v.attachments[0].mime, "image/jpeg");
        assert_eq!(v.attachments[1].name, "Grüße x.txt");
        assert_eq!(attachment(&h, &b, 0).unwrap().1, data);
        assert_eq!(attachment(&h, &b, 1).unwrap().1, b"abc");
        assert_ne!(new_boundary(), new_boundary());
        assert_eq!(mime_for_name("x.tar.gz"), "application/octet-stream");
    }

    /// So liefert die OpenBCM-Box eine Binärmail über POP3.
    const HEAD: &str = "From: OE2XZR@OE2XZR.#SBG.AUT.EU\nTo: OE2WAO\nSubject: testbild\n\
MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=\"----00000386\"";
    const BODY: &str = "This is a multi-part message in MIME format.\n\n------00000386\n\
Content-Type: text/plain; charset=us-ascii\nContent-Transfer-Encoding: 7bit\n\n\
Hallo Mike,\nanbei ein Bild.\n\n------00000386\nContent-Type: image/jpeg\n  name=\"snow.jpg\"\n\
Content-Transfer-Encoding: base64\nContent-Disposition: attachment;\n  filename=\"snow.jpg\"\n\n\
/9j/4AAQ\nSkZJRg==\n------00000386--\n\n\n";

    #[test]
    fn openbcm_binary_mail_split() {
        let v = view(HEAD, BODY).unwrap();
        assert_eq!(v.text, "Hallo Mike,\nanbei ein Bild.\n");
        assert_eq!(
            v.attachments,
            vec![Attachment {
                index: 0,
                name: "snow.jpg".into(),
                mime: "image/jpeg".into(),
                size: 10,
                image: Some("image/jpeg"),
            }]
        );
        let (a, data) = attachment(HEAD, BODY, 0).unwrap();
        assert_eq!(a.name, "snow.jpg");
        assert_eq!(data, b"\xff\xd8\xff\xe0\x00\x10JFIF");
        assert!(attachment(HEAD, BODY, 1).is_none());
    }

    #[test]
    fn plain_mail_untouched() {
        let h = "From: A\nSubject: x";
        assert!(view(h, "Hallo\nname=wert\n").is_none());
        let h = "MIME-Version: 1.0\nContent-Type: text/plain; charset=utf-8";
        assert!(view(h, "Hallo\n").is_none());
    }

    #[test]
    fn crlf_and_several_attachments_and_qp_text() {
        let head = "Content-Type: multipart/mixed;\r\n boundary=XX";
        let body = "--XX\r\nContent-Type: text/plain; charset=iso-8859-1\r\n\
Content-Transfer-Encoding: quoted-printable\r\n\r\nGr=FC=DFe, sch=\r\nade\r\n--XX\r\n\
Content-Type: application/octet-stream; name*=utf-8''Gr%C3%BC%C3%9Fe.bin\r\n\
Content-Transfer-Encoding: base64\r\n\r\nAAEC\r\n--XX\r\nContent-Type: application/pdf\r\n\
Content-Transfer-Encoding: base64\r\n\r\nJVBERg\r\n--XX--\r\n";
        let v = view(head, body).unwrap();
        assert_eq!(v.text, "Grüße, schade\n");
        assert_eq!(v.attachments.len(), 2);
        assert_eq!(v.attachments[0].name, "Grüße.bin");
        assert_eq!(v.attachments[0].size, 3);
        assert_eq!(v.attachments[1].name, "anhang-2.pdf");
        assert_eq!(attachment(head, body, 1).unwrap().1, b"%PDF");
    }

    #[test]
    fn alternative_prefers_plain_text() {
        let head = "Content-Type: multipart/alternative; boundary=\"b\"";
        let body = "--b\nContent-Type: text/html\n\n<p>Hi</p>\n--b\nContent-Type: text/plain\n\nHi\n--b--\n";
        let v = view(head, body).unwrap();
        assert_eq!(v.text, "Hi\n");
        assert!(v.attachments.is_empty());
    }

    #[test]
    fn missing_end_boundary_and_bad_base64_tolerated() {
        let head = "Content-Type: multipart/mixed; boundary=q";
        let body = "--q\nContent-Type: text/plain\n\nText\n--q\nContent-Type: image/png\n\
Content-Transfer-Encoding: base64\nContent-Disposition: attachment; filename=\"../../x.png\"\n\n\
iVBO\nR*w0K\n";
        let v = view(head, body).unwrap();
        assert_eq!(v.text, "Text\n");
        assert_eq!(v.attachments[0].name, "x.png");
        assert_eq!(attachment(head, body, 0).unwrap().1, b"\x89PNG\r\n");
    }

    /// Prüfung gegen exportierte echte Mails (`<id>.h` Kopf, `<id>.b` Text)
    /// in `HAMTERM_MIME_DIR`; nur von Hand.
    #[test]
    #[ignore]
    fn real_mails_from_dir() {
        let dir = std::env::var("HAMTERM_MIME_DIR").expect("HAMTERM_MIME_DIR");
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "h") {
                let h = std::fs::read_to_string(&p).unwrap();
                let b = std::fs::read_to_string(p.with_extension("b")).unwrap();
                if let Some(v) = view(&h, &b) {
                    n += 1;
                    let list: Vec<String> = v
                        .attachments
                        .iter()
                        .map(|a| {
                            let data = attachment(&h, &b, a.index).unwrap().1;
                            let head: Vec<String> =
                                data.iter().take(4).map(|x| format!("{x:02X}")).collect();
                            format!(
                                "{} {} {} {:?} [{}]",
                                a.name,
                                a.mime,
                                a.size,
                                a.image,
                                head.join(" ")
                            )
                        })
                        .collect();
                    println!(
                        "{}: Text {} Zeichen, Anhänge: {}",
                        p.file_stem().unwrap().to_string_lossy(),
                        v.text.len(),
                        list.join("; ")
                    );
                }
            }
        }
        println!("{n} MIME-Mails");
    }

    #[test]
    fn param_variants() {
        assert_eq!(
            param("attachment; filename=a.txt", "filename").as_deref(),
            Some("a.txt")
        );
        assert_eq!(
            param("image/jpeg\n  name=\"b c.jpg\"", "name").as_deref(),
            Some("b c.jpg")
        );
        assert_eq!(
            param("x; FILENAME=\"Z.BIN\"", "filename").as_deref(),
            Some("Z.BIN")
        );
        // `filename` enthält `name`: nicht verwechseln.
        assert_eq!(param("attachment; filename=\"f.txt\"", "name"), None);
        assert_eq!(
            param("x; filename=\"=?utf-8?Q?=C3=A4.txt?=\"", "filename").as_deref(),
            Some("ä.txt")
        );
    }
}
