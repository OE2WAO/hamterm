//! Zeichensätze und Zeilenenden für Terminaltext.
//!
//! Empfang: gültiges UTF-8 wird als UTF-8 gelesen, sonst als Windows-1252
//! (deckt Latin-1 ab, z. B. Umlaute alter BBS-Software). CR, LF und CRLF
//! werden zu `\n`; andere Steuerzeichen außer Tab werden als
//! Steuerzeichenbilder (U+2400 ff., z. B. ␇ ␛) angezeigt, damit
//! Escape-Sequenzen der Gegenstelle die Oberfläche nicht steuern.
//! Senden: `\n` wird zu `\r` (Packet-Radio-Zeilenende), Zeichensatz je Port.

use encoding_rs::WINDOWS_1252;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Charset {
    #[default]
    Windows1252,
    Utf8,
    Cp437,
}

/// Dekodiert empfangene Bytes (siehe Moduldoku), zustandslos. Für den
/// Datenstrom einer Sitzung `RxDecoder` verwenden.
pub fn decode_rx(bytes: &[u8]) -> String {
    let mut cr = false;
    clean(&decode_bytes(bytes), &mut cr)
}

fn decode_bytes(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(s) => std::borrow::Cow::Borrowed(s),
        Err(_) => WINDOWS_1252.decode_without_bom_handling(bytes).0,
    }
}

/// Zeilenenden → `\n`; Steuerzeichen außer `\n`/`\t` werden als
/// Unicode-Steuerzeichenbilder (U+2400 ff.) sichtbar statt ausgeführt.
/// `cr`: Der vorige Text endete mit CR (ein folgendes LF gehört dazu).
pub(crate) fn clean(s: &str, cr: &mut bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let after_cr = std::mem::replace(cr, c == '\r');
        match c {
            '\r' => out.push('\n'),
            '\n' if after_cr => {}
            '\n' | '\t' => out.push(c),
            '\u{0}'..='\u{1f}' => out.push(char::from_u32(0x2400 + c as u32).unwrap_or('?')),
            '\u{7f}' => out.push('\u{2421}'),
            // C1-Steuerzeichen (z. B. U+009B CSI) haben keine eigenen
            // Steuerzeichenbilder: als U+FFFD sichtbar machen.
            '\u{80}'..='\u{9f}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

/// Dekodierer für den Empfangsstrom einer Sitzung.
///
/// Ein UTF-8-Zeichen kann an einer Frame-Grenze (paclen) geteilt sein. Endet
/// ein sonst gültiger UTF-8-Block mit einem unvollständigen Zeichen, wird
/// dieser Rest (höchstens 3 Bytes) zurückgehalten und vor den nächsten
/// Block gesetzt. Passt der nächste Block nicht dazu, wird beides als
/// Windows-1252 gelesen. Weil ein 1252-„ä“ (0xE4) am Blockende genauso
/// aussieht, muss der Aufrufer nach kurzer Zeit `flush` aufrufen
/// (die Engine nach `RX_FLUSH_MS`), damit nichts liegen bleibt.
#[derive(Debug, Default)]
pub struct RxDecoder {
    pending: Vec<u8>,
    cr: bool,
}

/// Wartezeit, nach der ein zurückgehaltener Rest ausgegeben wird.
pub const RX_FLUSH_MS: u64 = 300;

impl RxDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> String {
        let mut data = std::mem::take(&mut self.pending);
        data.extend_from_slice(bytes);
        let text = match std::str::from_utf8(&data) {
            Ok(s) => s.to_string(),
            Err(e) if e.error_len().is_none() => {
                let valid = e.valid_up_to();
                self.pending = data[valid..].to_vec();
                // gültiger Teil, daher kein Fehler möglich
                String::from_utf8_lossy(&data[..valid]).into_owned()
            }
            Err(_) => WINDOWS_1252
                .decode_without_bom_handling(&data)
                .0
                .into_owned(),
        };
        clean(&text, &mut self.cr)
    }

    /// Ein zurückgehaltener Rest wartet auf den nächsten Block.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Gibt einen zurückgehaltenen Rest als Windows-1252 aus.
    pub fn flush(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        let data = std::mem::take(&mut self.pending);
        let text = WINDOWS_1252
            .decode_without_bom_handling(&data)
            .0
            .into_owned();
        clean(&text, &mut self.cr)
    }
}

/// Kodiert Text zum Senden. Nicht darstellbare Zeichen werden zu `?`.
pub fn encode_tx(s: &str, cs: Charset) -> Vec<u8> {
    let s = s.replace("\r\n", "\n").replace('\n', "\r");
    match cs {
        Charset::Utf8 => return s.into_bytes(),
        // Ohne UTF-8: Emojis als Textform (🙂 → `:-)`), sonst kämen nur `?` an.
        Charset::Windows1252 | Charset::Cp437 => {}
    }
    let s = crate::emoji::to_text(&s);
    match cs {
        Charset::Utf8 => s.as_bytes().to_vec(),
        Charset::Windows1252 => s.chars().map(encode_1252).collect(),
        Charset::Cp437 => s.chars().map(encode_437).collect(),
    }
}

fn encode_1252(c: char) -> u8 {
    if c.is_ascii() {
        return c as u8;
    }
    let mut buf = [0u8; 4];
    let (bytes, _, had_errors) = WINDOWS_1252.encode(c.encode_utf8(&mut buf));
    match (had_errors, bytes.as_ref()) {
        (false, [b]) => *b,
        _ => b'?',
    }
}

/// Codepage 437, Bytes 0x80–0xFF.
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

fn encode_437(c: char) -> u8 {
    if c.is_ascii() {
        return c as u8;
    }
    CP437_HIGH
        .iter()
        .position(|&x| x == c)
        .map(|i| 0x80 + i as u8)
        .unwrap_or(b'?')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emojis_as_text_without_utf8() {
        assert_eq!(
            encode_tx("Hallo 🙂👍\n", Charset::Windows1252),
            b"Hallo :-)(y)\r"
        );
        assert_eq!(
            encode_tx("ä 🙂", Charset::Cp437),
            vec![0x84, b' ', b':', b'-', b')']
        );
        assert_eq!(encode_tx("ä 🙂", Charset::Utf8), "ä 🙂".as_bytes());
    }

    #[test]
    fn text_rx_tx() {
        assert_eq!(
            decode_rx(b"Gr\xfc\xdf Gott\r\nZeile2\rZeile3\n"),
            "Grüß Gott\nZeile2\nZeile3\n"
        );
        assert_eq!(decode_rx("Grüß".as_bytes()), "Grüß");
        assert_eq!(encode_tx("L\nH", Charset::Windows1252), b"L\rH");
    }

    #[test]
    fn control_chars_become_pictures() {
        assert_eq!(
            decode_rx(b"a\x07b\x1b[0m\tc\x7f\x00\n"),
            "a\u{2407}b\u{241b}[0m\tc\u{2421}\u{2400}\n"
        );
        assert_eq!(decode_rx(b"x\r\n"), "x\n");
    }

    #[test]
    fn c1_controls_become_replacement_char() {
        // U+009B (CSI) als UTF-8 (C2 9B)
        assert_eq!(decode_rx("a\u{9b}31m".as_bytes()), "a\u{fffd}31m");
        // undefiniertes 1252-Byte 0x81 wird zu U+0081 dekodiert
        assert_eq!(decode_rx(b"\xfc\x81"), "ü\u{fffd}");
        let mut d = RxDecoder::default();
        assert_eq!(d.push("\u{85}x".as_bytes()), "\u{fffd}x");
    }

    #[test]
    fn utf8_split_across_chunks() {
        let mut d = RxDecoder::default();
        let b = "Grüße\r".as_bytes();
        // Trennung mitten im ü (0xC3 | 0xBC)
        let (a, rest) = b.split_at(3);
        assert_eq!(d.push(a), "Gr");
        assert!(d.has_pending());
        assert_eq!(d.push(rest), "üße\n");
        assert!(!d.has_pending());
        assert_eq!(d.flush(), "");
    }

    #[test]
    fn cp1252_tail_is_not_lost() {
        let mut d = RxDecoder::default();
        // 1252-ä am Blockende sieht aus wie ein angefangenes UTF-8-Zeichen
        assert_eq!(d.push(b"Bl\xe4"), "Bl");
        assert!(d.has_pending());
        // kommt nichts nach: flush liefert es als 1252
        assert_eq!(d.flush(), "ä");
        assert!(!d.has_pending());
        // kommt ein unpassender Block nach: beides als 1252
        assert_eq!(d.push(b"\xe4"), "");
        assert_eq!(d.push(b"\r"), "ä\n");
        // reiner 1252-Block mit ungültigem UTF-8
        assert_eq!(d.push(b"Gr\xfc\xdf\r"), "Grüß\n");
    }

    #[test]
    fn crlf_split_across_chunks() {
        let mut d = RxDecoder::default();
        assert_eq!(d.push(b"a\r"), "a\n");
        assert_eq!(d.push(b"\nb\r"), "b\n");
        assert_eq!(d.push(b"\n"), "");
        assert_eq!(d.push(b"\n"), "\n");
    }

    #[test]
    fn tx_charsets() {
        assert_eq!(encode_tx("Grüß\n", Charset::Windows1252), b"Gr\xfc\xdf\r");
        assert_eq!(encode_tx("Grüß\n", Charset::Utf8), "Grüß\r".as_bytes());
        assert_eq!(encode_tx("Grüß\n", Charset::Cp437), b"Gr\x81\xe1\r");
        assert_eq!(encode_tx("€", Charset::Windows1252), b"\x80");
        assert_eq!(encode_tx("€", Charset::Cp437), b"?");
        assert_eq!(encode_tx("漢", Charset::Windows1252), b"?");
        assert_eq!(encode_tx("a\r\nb", Charset::Utf8), b"a\rb");
    }

    #[test]
    fn cp437_table_has_128_distinct_chars() {
        let mut v = CP437_HIGH.to_vec();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), 128);
    }
}
