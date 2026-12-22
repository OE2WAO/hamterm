//! Pfad zur Mailbox aus dem Einstellungsfeld „Pfad“ (früher „Weg“) plus
//! Box-Rufzeichen. Schreibweise und Zerlegung: [`crate::route`].

pub use crate::route::{parse_path, Hop, Route, MAX_DIGIS};

/// Zerlegter Pfad zur Box (Name aus Phase 7a).
pub type RadioRoute = Route;

/// Liest `via` (Pfad) und das Box-Rufzeichen.
pub fn parse_route(via: &str, target: &str) -> Result<RadioRoute, String> {
    if target.trim().is_empty() {
        return Err("Box-Rufzeichen fehlt".into());
    }
    parse_path(via, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_via() {
        let r = parse_route("", "oe2xzr-8").unwrap();
        assert!(r.is_direct() && r.first().digis.is_empty());
        assert_eq!(r.target(), "OE2XZR-8");
    }

    /// Bisherige Einstellungen („V nur am Anfang“) behalten ihre Bedeutung.
    #[test]
    fn legacy_strings_keep_their_meaning() {
        let r = parse_route("OE2XZR", "OE2XZR-8").unwrap();
        assert_eq!(r.nodes().collect::<Vec<_>>(), vec!["OE2XZR"]);
        assert!(r.first().digis.is_empty());
        let r = parse_route("v oe2xgr, OE2XZR", "OE2XZR-8").unwrap();
        assert_eq!(r.first().digis, v(&["OE2XGR"]));
        assert_eq!(r.nodes().collect::<Vec<_>>(), vec!["OE2XZR"]);
        let r = parse_route("V DB0ABC V DB0XYZ OE2XZR DB0NOD", "OE2XZR-8").unwrap();
        assert_eq!(r.first().digis, v(&["DB0ABC", "DB0XYZ"]));
        assert_eq!(r.nodes().collect::<Vec<_>>(), vec!["OE2XZR", "DB0NOD"]);
        assert!(r.hops[1..].iter().all(|h| h.digis.is_empty()));
        // Nur Digis: direkt zur Box über die Digis.
        let r = parse_route("V DB0ABC", "OE2XZR-8").unwrap();
        assert!(r.is_direct());
        assert_eq!(r.first().call, "OE2XZR-8");
        assert_eq!(r.first().digis, v(&["DB0ABC"]));
    }

    #[test]
    fn errors() {
        // Früher „V nur am Anfang“, jetzt gültig: Digi für den Schritt zur Box.
        let r = parse_route("OE2XZR, V OE2XGR", "OE2XZR-8").unwrap();
        assert_eq!(r.hops[1].digis, v(&["OE2XGR"]));
        let e = parse_route(&"V DB0AA ".repeat(9), "OE2XZR-8").unwrap_err();
        assert!(e.contains("Höchstens 8"), "{e}");
        let e = parse_route("V", "OE2XZR-8").unwrap_err();
        assert!(e.contains("Rufzeichen nach V fehlt"), "{e}");
        let e = parse_route("OE2XZR, OE2XZR-16", "OE2XZR-8").unwrap_err();
        assert!(e.contains("OE2XZR-16"), "{e}");
        // Alias als Knoten und als Box.
        assert!(parse_route("SALZBG", "BOX").is_ok());
        let e = parse_route("", " ").unwrap_err();
        assert!(e.contains("Box-Rufzeichen fehlt"), "{e}");
    }
}
