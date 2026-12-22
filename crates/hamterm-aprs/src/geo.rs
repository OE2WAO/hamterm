//! Geometrie auf der Kugel: Entfernung und Peilung.

use crate::types::Position;

const ERDRADIUS_KM: f64 = 6371.0;

/// Großkreisentfernung in km (Haversine).
pub fn distance_km(a: Position, b: Position) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * ERDRADIUS_KM * h.sqrt().min(1.0).asin()
}

/// Anfangspeilung von `a` nach `b` in Grad, 0..360.
pub fn bearing_deg(a: Position, b: Position) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dl = (b.lon - a.lon).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_salzburg_linz() {
        let sbg = Position {
            lat: 47.80,
            lon: 13.04,
        };
        let linz = Position {
            lat: 48.31,
            lon: 14.29,
        };
        assert!((distance_km(sbg, linz) - 109.0).abs() < 3.0);
        assert!((bearing_deg(sbg, linz) - 59.0).abs() < 2.0);
    }

    #[test]
    fn bearing_is_normalized() {
        let a = Position { lat: 0.0, lon: 0.0 };
        let west = Position {
            lat: 0.0,
            lon: -10.0,
        };
        assert!((bearing_deg(a, west) - 270.0).abs() < 1e-6);
        assert_eq!(distance_km(a, a), 0.0);
    }
}
