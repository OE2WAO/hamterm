//! Doppelte Pakete erkennen: gleicher Absender und gleiches Infofeld innerhalb von 30 s.

/// Länge des Zeitfensters in Millisekunden.
const WINDOW_MS: i64 = 30_000;

/// Merkt sich zuletzt gesehene Pakete (Absender, Infofeld, Zeitpunkt).
#[derive(Debug, Default)]
pub struct DupeFilter {
    seen: Vec<(String, Vec<u8>, i64)>,
}

impl DupeFilter {
    pub fn new() -> Self {
        Self::default()
    }

    /// `true`, wenn dasselbe Paket innerhalb des Fensters schon gesehen wurde.
    pub fn seen(&mut self, src: &str, info: &[u8], now_ms: i64) -> bool {
        self.seen.retain(|(_, _, t)| now_ms - *t < WINDOW_MS);
        if self.seen.iter().any(|(s, i, _)| s == src && i == info) {
            return true;
        }
        self.seen.push((src.to_string(), info.to_vec(), now_ms));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dupe_within_30s() {
        let mut f = DupeFilter::new();
        assert!(!f.seen("OE2ABC", b"!4748.10N/01302.69E-", 0));
        assert!(f.seen("OE2ABC", b"!4748.10N/01302.69E-", 29_000));
        assert!(!f.seen("OE2ABC", b"!4748.10N/01302.69E-", 61_000));
        assert!(!f.seen("OE2XYZ", b"!4748.10N/01302.69E-", 61_000));
        assert!(!f.seen("OE2ABC", b"anderer Text", 61_000));
    }

    #[test]
    fn dupe_after_31s_is_new() {
        let mut f = DupeFilter::new();
        assert!(!f.seen("A", b"x", 0));
        assert!(!f.seen("A", b"x", 31_000));
    }
}
