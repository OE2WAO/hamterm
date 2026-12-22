//! Gruppenschlüssel: Austauschformat (Protokoll `docs/protokolle/hamterm.md`
//! 9.8), Text für Datei und QR-Code. Die Speicherung liegt in
//! `store::groupkeys`.
//!
//! Austauschtext: `hamterm-group:v1:<N>:<K>:<P>` mit `N` = base32(Name),
//! `K` = base32(Schlüssel, 32 Byte), `P` = base32 der ersten 4 Byte von
//! `SHA-256("hamterm-group-v1" ‖ Name ‖ 00 ‖ Schlüssel)`; base32 nach
//! RFC 4648, Großbuchstaben, ohne `=`.

use data_encoding::BASE32_NOPAD;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::hmode::sec::group_id;

/// Dateiendung der Austauschdatei.
pub const FILE_EXT: &str = "hamterm-group";
/// Größte zulässige Austauschdatei (Byte); echte Dateien haben unter 250.
pub const MAX_FILE: usize = 1024;
const PREFIX: &str = "hamterm-group:v1:";
const MAX_NAME: usize = 64;

pub const MSG_BAD_TEXT: &str = "Kein gültiger Gruppenschlüssel-Text";
pub const MSG_TYPO: &str = "Gruppenschlüssel fehlerhaft (Tippfehler?)";
pub const MSG_NAME: &str = "Name des Gruppenschlüssels: 1 bis 64 Byte, keine Steuerzeichen";

/// Gruppenschlüssel mit Name; der Schlüssel wird beim Verwerfen genullt.
pub struct GroupKey {
    pub name: String,
    pub key: Zeroizing<[u8; 32]>,
}

impl GroupKey {
    /// Neuer Schlüssel aus dem Zufallsgenerator des Betriebssystems.
    pub fn generate(name: &str) -> Result<GroupKey, String> {
        let name = check_name(name)?;
        let mut key = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(key.as_mut());
        Ok(GroupKey { name, key })
    }

    pub fn id(&self) -> [u8; 4] {
        group_id(&self.key)
    }

    /// Austauschtext (für Datei, QR-Code und Zwischenablage).
    pub fn to_text(&self) -> Zeroizing<String> {
        let sum = checksum(&self.name, &self.key);
        Zeroizing::new(format!(
            "{PREFIX}{}:{}:{}",
            BASE32_NOPAD.encode(self.name.as_bytes()),
            BASE32_NOPAD.encode(self.key.as_ref()),
            BASE32_NOPAD.encode(&sum)
        ))
    }

    /// Liest den Austauschtext. Leerzeichen und Zeilenumbrüche werden
    /// entfernt, Groß-/Kleinschreibung ist egal.
    pub fn parse(text: &str) -> Result<GroupKey, String> {
        let flat: Zeroizing<String> = Zeroizing::new(
            text.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_ascii_uppercase(),
        );
        let rest = flat
            .strip_prefix(&PREFIX.to_ascii_uppercase())
            .ok_or_else(|| MSG_BAD_TEXT.to_string())?;
        let parts: Vec<&str> = rest.split(':').collect();
        let [n, k, p] = parts[..] else {
            return Err(MSG_BAD_TEXT.into());
        };
        if n.is_empty() || k.is_empty() || p.is_empty() {
            return Err(MSG_BAD_TEXT.into());
        }
        let name_raw = BASE32_NOPAD
            .decode(n.as_bytes())
            .map_err(|_| MSG_TYPO.to_string())?;
        let key_raw = Zeroizing::new(
            BASE32_NOPAD
                .decode(k.as_bytes())
                .map_err(|_| MSG_TYPO.to_string())?,
        );
        let sum_raw = BASE32_NOPAD
            .decode(p.as_bytes())
            .map_err(|_| MSG_TYPO.to_string())?;
        let mut key = Zeroizing::new([0u8; 32]);
        if key_raw.len() != key.len() || sum_raw.len() != 4 {
            return Err(MSG_TYPO.into());
        }
        key.copy_from_slice(&key_raw);
        let name = String::from_utf8(name_raw).map_err(|_| MSG_TYPO.to_string())?;
        if checksum(&name, &key)[..] != sum_raw[..] {
            return Err(MSG_TYPO.into());
        }
        // Erst nach der Prüfsumme: ein gültiger Text mit unzulässigem Namen
        // wird mit dem Namensfehler abgelehnt.
        let name = check_name(&name)?;
        Ok(GroupKey { name, key })
    }

    /// Inhalt der Austauschdatei: der Text mit Zeilenende.
    pub fn to_file(&self) -> Zeroizing<String> {
        let mut s = self.to_text();
        s.push('\n');
        s
    }

    /// Dateiname `<Name>.hamterm-group`.
    pub fn file_name(&self) -> String {
        file_name_for(&self.name)
    }

    /// QR-Code mit dem Austauschtext als SVG. Erzeugt von `qrcode` (nur
    /// Rechtecke), nie aus Nutzereingaben zusammengesetzt.
    pub fn qr_svg(&self) -> Result<String, String> {
        let text = self.to_text();
        let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M)
            .map_err(|_| "QR-Code nicht erzeugbar".to_string())?;
        Ok(code
            .render::<qrcode::render::svg::Color>()
            .min_dimensions(240, 240)
            .quiet_zone(true)
            .build())
    }
}

/// Dateiname `<Name>.hamterm-group`; Zeichen, die Dateinamen stören, werden
/// durch `_` ersetzt.
pub fn file_name_for(name: &str) -> String {
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let base = base.trim().trim_matches('.');
    let base = if base.is_empty() { "group" } else { base };
    format!("{base}.{FILE_EXT}")
}

/// Name prüfen: getrimmt, 1..=64 Byte UTF-8, keine Steuerzeichen.
pub fn check_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n.len() > MAX_NAME || n.chars().any(|c| c.is_control() || invisible(c)) {
        return Err(MSG_NAME.into());
    }
    Ok(n.to_string())
}

/// Unsichtbare Formatzeichen (Unicode-Kategorie Cf, Zeilen-/Absatztrenner und
/// Füllzeichen), mit denen sich Namen täuschend gleich schreiben ließen
/// (z. B. Umkehr der Schreibrichtung U+202E, Zeichen ohne Breite U+200B).
fn invisible(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x0600..=0x0605 | 0x061C | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2
        | 0x115F | 0x1160 | 0x17B4 | 0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x206F
        | 0x3164 | 0xFE00..=0xFE0F | 0xFEFF | 0xFFA0 | 0xFFF9..=0xFFFB
        | 0x110BD | 0x110CD | 0x13430..=0x1343F | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0001 | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}

fn checksum(name: &str, key: &[u8; 32]) -> [u8; 4] {
    let mut h = Sha256::new();
    h.update(b"hamterm-group-v1");
    h.update(name.as_bytes());
    h.update([0u8]);
    h.update(key);
    let d = h.finalize();
    [d[0], d[1], d[2], d[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed() -> GroupKey {
        GroupKey {
            name: "Notfunk Salzburg".into(),
            key: Zeroizing::new([7u8; 32]),
        }
    }

    fn join(p: &[&str]) -> String {
        format!("{}:{}:{}:{}:{}", p[0], p[1], p[2], p[3], p[4])
    }

    #[test]
    fn group_text_roundtrip() {
        let g = GroupKey::generate("Ortsverband Süd").unwrap();
        let t = g.to_text();
        assert!(t.starts_with("hamterm-group:v1:"));
        let back = GroupKey::parse(&t).unwrap();
        assert_eq!(back.name, g.name);
        assert_eq!(back.key.as_ref(), g.key.as_ref());
        assert_eq!(back.id(), g.id());
        // Datei mit Zeilenende; Zeilenumbrüche, Leerzeichen und Kleinschreibung toleriert.
        assert_eq!(GroupKey::parse(&g.to_file()).unwrap().id(), g.id());
        let messy = format!("  {}\r\n", t.to_lowercase().replace(':', " :\n"));
        assert_eq!(GroupKey::parse(&messy).unwrap().id(), g.id());
        // K = 52 Zeichen, P = 7 Zeichen.
        let parts: Vec<&str> = t.split(':').collect();
        assert_eq!((parts[3].len(), parts[4].len()), (52, 7));
    }

    #[test]
    fn group_text_checksum_matches_protocol() {
        let t = fixed().to_text();
        let k = BASE32_NOPAD.encode(&[7u8; 32]);
        assert!(t.contains(&format!(":{k}:")));
        let mut h = Sha256::new();
        h.update(b"hamterm-group-v1Notfunk Salzburg\0");
        h.update([7u8; 32]);
        let d = h.finalize();
        assert!(t.ends_with(&BASE32_NOPAD.encode(&d[..4])));
    }

    #[test]
    fn group_text_checksum_detects_typo() {
        let t = fixed().to_text().to_string();
        let parts: Vec<&str> = t.split(':').collect();
        // Ein Zeichen im Schlüssel ändern.
        let mut k: Vec<char> = parts[3].chars().collect();
        k[10] = if k[10] == 'A' { 'B' } else { 'A' };
        let kk: String = k.iter().collect();
        let bad = join(&[parts[0], parts[1], parts[2], &kk, parts[4]]);
        assert_eq!(GroupKey::parse(&bad).err().as_deref(), Some(MSG_TYPO));
        // Ein Zeichen im Namen ändern.
        let mut n: Vec<char> = parts[2].chars().collect();
        n[2] = if n[2] == 'A' { 'B' } else { 'A' };
        let nn: String = n.iter().collect();
        let bad = join(&[parts[0], parts[1], &nn, parts[3], parts[4]]);
        assert!(GroupKey::parse(&bad).is_err());
        // Prüfsumme geändert, falsche Länge, ungültiges Zeichen.
        let bad = join(&[parts[0], parts[1], parts[2], parts[3], "AAAAAAA"]);
        assert_eq!(GroupKey::parse(&bad).err().as_deref(), Some(MSG_TYPO));
        let bad = join(&[parts[0], parts[1], parts[2], &parts[3][..48], parts[4]]);
        assert!(GroupKey::parse(&bad).is_err());
        let bad = t.replacen(&parts[3][..4], "1111", 1);
        assert!(GroupKey::parse(&bad).is_err());
    }

    #[test]
    fn group_text_rejects_malformed() {
        for bad in [
            "",
            "hello",
            "hamterm-group:v2:AA:BB:CC",
            "hamterm-group:v1:AA:BB",
            "hamterm-group:v1::BB:CC",
            "hamterm-group:v1:AA:BB:CC:DD",
        ] {
            assert!(GroupKey::parse(bad).is_err(), "{bad}");
        }
        // Gültige Prüfsumme, aber unzulässiger Name (leer nach Trimmen).
        let key = [1u8; 32];
        let t = format!(
            "{PREFIX}{}:{}:{}",
            BASE32_NOPAD.encode(b" "),
            BASE32_NOPAD.encode(&key),
            BASE32_NOPAD.encode(&checksum(" ", &key))
        );
        assert_eq!(GroupKey::parse(&t).err().as_deref(), Some(MSG_NAME));
    }

    #[test]
    fn names_are_checked() {
        assert!(GroupKey::generate("").is_err());
        assert!(GroupKey::generate("   ").is_err());
        assert!(GroupKey::generate("a\nb").is_err());
        for bad in [
            "a\u{202E}b",
            "a\u{200B}b",
            "\u{FEFF}x",
            "a\u{2028}b",
            "a\u{2066}b",
        ] {
            assert!(GroupKey::generate(bad).is_err(), "{bad:?}");
        }
        assert!(GroupKey::generate("Süd–Ost ÄÖ").is_ok());
        assert!(GroupKey::generate(&"x".repeat(65)).is_err());
        assert!(GroupKey::generate(&"x".repeat(64)).is_ok());
        assert_eq!(GroupKey::generate(" Team ").unwrap().name, "Team");
    }

    #[test]
    fn file_name_is_safe() {
        let mut g = fixed();
        g.name = "a/b\\c:d*".into();
        assert_eq!(g.file_name(), "a_b_c_d_.hamterm-group");
        g.name = "..".into();
        assert_eq!(g.file_name(), "group.hamterm-group");
    }

    #[test]
    fn qr_svg_generated() {
        let svg = fixed().qr_svg().unwrap();
        assert!(svg.contains("<svg"));
        assert!(svg.trim_end().ends_with("</svg>"));
        assert!(!svg.to_lowercase().contains("<script"));
    }
}
