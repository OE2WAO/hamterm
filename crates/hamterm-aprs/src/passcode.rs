//! APRS-IS-Passcode (öffentliches Verfahren, Hash über das Grundrufzeichen).

/// Berechnet den Passcode für ein Rufzeichen (SSID und Groß-/Kleinschreibung ohne Einfluss).
pub fn compute(call: &str) -> u16 {
    let base = call.split('-').next().unwrap_or("").to_ascii_uppercase();
    let bytes = base.as_bytes();
    let mut hash: u16 = 0x73e2;
    for pair in bytes.chunks(2) {
        hash ^= u16::from(pair[0]) << 8;
        if let Some(&b) = pair.get(1) {
            hash ^= u16::from(b);
        }
    }
    hash & 0x7fff
}

/// Prüft, ob `code` (Dezimalzahl, Leerraum am Rand erlaubt) zum Rufzeichen passt.
pub fn matches(call: &str, code: &str) -> bool {
    code.trim().parse::<u16>().is_ok_and(|c| c == compute(call))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passcode_known() {
        assert_eq!(compute("N0CALL"), 13023);
        assert_eq!(compute("n0call-9"), 13023);
        assert!(matches("OE2WAO", &compute("OE2WAO").to_string()));
        assert!(!matches("OE2WAO", "abc"));
        assert!(!matches("OE2WAO", ""));
    }
}
