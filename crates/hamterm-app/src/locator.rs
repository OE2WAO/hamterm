//! Maidenhead-Locator: Prüfung, Feldmitte, Entfernung und Richtung.

const EARTH_RADIUS_KM: f64 = 6371.0;

/// Prüft einen Locator (4, 6 oder 8 Zeichen, Groß/klein egal).
pub fn valid(loc: &str) -> bool {
    center(loc).is_some()
}

/// Mitte des Feldes in der angegebenen Genauigkeit als (Breite, Länge).
pub fn center(loc: &str) -> Option<(f64, f64)> {
    let b = loc.to_ascii_uppercase().into_bytes();
    if !matches!(b.len(), 4 | 6 | 8) {
        return None;
    }
    let letter = |c: u8, max: u8| (c >= b'A' && c < b'A' + max).then(|| f64::from(c - b'A'));
    let digit = |c: u8| c.is_ascii_digit().then(|| f64::from(c - b'0'));
    let mut lon = letter(b[0], 18)? * 20.0 + digit(b[2])? * 2.0 - 180.0;
    let mut lat = letter(b[1], 18)? * 10.0 + digit(b[3])? - 90.0;
    // Breite/Länge der aktuellen Zelle
    let (mut w, mut h) = (2.0, 1.0);
    if b.len() >= 6 {
        w /= 24.0;
        h /= 24.0;
        lon += letter(b[4], 24)? * w;
        lat += letter(b[5], 24)? * h;
    }
    if b.len() == 8 {
        w /= 10.0;
        h /= 10.0;
        lon += digit(b[6])? * w;
        lat += digit(b[7])? * h;
    }
    Some((lat + h / 2.0, lon + w / 2.0))
}

/// Großkreis-Entfernung (km) und Anfangsrichtung (Grad 0..360) von `from` nach `to`.
pub fn distance_bearing(from: &str, to: &str) -> Option<(f64, f64)> {
    let (la1, lo1) = center(from)?;
    let (la2, lo2) = center(to)?;
    let (p1, p2) = (la1.to_radians(), la2.to_radians());
    let dl = (lo2 - lo1).to_radians();
    let a = ((p2 - p1) / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let dist = 2.0 * EARTH_RADIUS_KM * a.sqrt().min(1.0).asin();
    if dist < 1e-9 {
        return Some((0.0, 0.0));
    }
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    let bearing = y.atan2(x).to_degrees().rem_euclid(360.0);
    Some((dist, bearing))
}

/// Himmelsrichtung (8 Sektoren zu je 45 Grad um die Hauptrichtung).
pub fn compass(deg: f64) -> &'static str {
    const NAMES: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    let idx = ((deg.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8;
    NAMES[idx]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn valid_accepts_and_rejects() {
        for ok in ["JN67", "jn67mw", "JN67MW12"] {
            assert!(valid(ok), "{ok}");
        }
        for bad in ["JN6", "JN67M", "ZZ67MW", "JN67MZ", "JN67MW1A", ""] {
            assert!(!valid(bad), "{bad}");
        }
    }

    #[test]
    fn center_values() {
        let (la, lo) = center("JN67MW").unwrap();
        assert!(near(la, 47.9375, 1e-6) && near(lo, 13.041667, 1e-6));
        let (la, lo) = center("JN67").unwrap();
        assert!(near(la, 47.5, 1e-6) && near(lo, 13.0, 1e-6));
        assert!(center("xx").is_none());
    }

    #[test]
    fn distance_and_bearing() {
        let (d, b) = distance_bearing("JN67MW", "JN67NT").unwrap();
        assert!(near(d, 15.2, 0.1) && near(b, 155.9, 0.1), "{d} {b}");
        let (d, b) = distance_bearing("JN67MW", "JN78").unwrap();
        assert!(near(d, 158.0, 0.1) && near(b, 66.0, 0.1), "{d} {b}");
        let (d, b) = distance_bearing("JN67MW", "JO62QM").unwrap();
        assert!(near(d, 510.2, 0.1) && near(b, 2.5, 0.1), "{d} {b}");
        assert_eq!(distance_bearing("JN67MW", "JN67MW"), Some((0.0, 0.0)));
        assert!(distance_bearing("JN67MW", "ZZ").is_none());
    }

    #[test]
    fn center_of_8_char_locator() {
        // JN67MW12: Teilfeld 1/2 im Feld MW, je 1/10 der Feldgröße.
        let (la, lo) = center("JN67MW12").unwrap();
        assert!(near(lo, 13.0125, 1e-9), "{lo}");
        assert!(near(la, 47.927_083_3, 1e-6), "{la}");
        // Liegt innerhalb des 6-stelligen Feldes.
        let (la6, lo6) = center("JN67MW").unwrap();
        assert!((la - la6).abs() < 1.0 / 48.0 && (lo - lo6).abs() < 2.0 / 48.0);
    }

    #[test]
    fn compass_sector_boundaries() {
        assert_eq!(compass(0.0), "N");
        assert_eq!(compass(22.49), "N");
        assert_eq!(compass(22.5), "NE");
        assert_eq!(compass(337.49), "NW");
        assert_eq!(compass(337.5), "N");
        assert_eq!(compass(359.99), "N");
        assert_eq!(compass(360.0), "N");
        assert_eq!(compass(-10.0), "N");
        assert_eq!(compass(-45.0), "NW");
        assert_eq!(compass(720.0 + 90.0), "E");
    }

    #[test]
    fn compass_sectors() {
        assert_eq!(compass(155.9), "SE");
        assert_eq!(compass(2.5), "N");
        assert_eq!(compass(350.0), "N");
        assert_eq!(compass(312.0), "NW");
    }
}
