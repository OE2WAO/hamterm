//! Laufzeit-Modell für T1: Umlaufzeit als Gerade über die Byte auf der
//! Strecke, `y = Grundzeit + Steigung × x`, dazu die mittlere Abweichung.

/// Länge eines Frames ohne Info-Feld und ohne Digipeater (Adressen,
/// Steuerung, FCS).
pub(super) const FRAME_OVERHEAD: u64 = 16;
/// Zusätzliche Länge je Digipeater im Adressfeld.
pub(super) const DIGI_BYTES: u64 = 7;

/// Gewicht neuer Messungen in den Mittelwerten.
const ALPHA: f64 = 1.0 / 8.0;
/// Gewicht neuer Messungen in der Abweichung.
const BETA: f64 = 1.0 / 4.0;
/// Mindest-Varianz der Byte-Zahl (25²), ab der die Steigung neu berechnet
/// wird; bei kaum verschiedenen Frame-Längen bleibt die letzte (anfangs
/// die Vorgabe, siehe `prior_slope`).
const MIN_VAR: f64 = 25.0 * 25.0;
/// Höchste Steigung in ms je Byte (40 000 µs/Byte).
const MAX_SLOPE: f64 = 40.0;
/// Vorgabe-Steigung in ms je Byte bei `radio_baud` (10 Bit je Byte
/// gerechnet: 8333 µs/Byte bei 1200 Baud, 1042 bei 9600), bis die Messungen
/// genug verschiedene Frame-Längen enthalten. Unsinnige Datenraten (0)
/// ergeben die Vorgabe für 1200 Baud. Auf ganze µs gerundet, damit 1200
/// Baud genau den früheren festen Wert 8,333 ms behält.
fn default_slope(radio_baud: u32) -> f64 {
    let baud = if radio_baud == 0 { 1200 } else { radio_baud };
    (10_000_000.0 / f64::from(baud)).round() / 1000.0
}

/// Steigung vor der ersten Regression: die Vorgabe, höchstens aber die
/// mittlere Zeit je Byte (`my / mx`). Schnelle Strecken (AXUDP) bekommen
/// so gleich einen T1 nahe der Messung, 1200 Baud behält die Vorgabe.
fn prior_slope(prior: f64, mx: f64, my: f64) -> f64 {
    if mx > 0.0 {
        prior.min(my / mx)
    } else {
        prior
    }
}

/// Gewichtete Mittel der Messpunkte `(x, y)` mit `x` = Byte auf der
/// Strecke, `y` = Umlaufzeit in ms.
#[derive(Clone, Copy, Debug)]
struct Fit {
    mx: f64,
    my: f64,
    mxx: f64,
    mxy: f64,
    /// Steigung in ms je Byte (Vorgabe, bis die Varianz von `x` reicht).
    slope: f64,
    /// Steigung schon aus der Regression (sonst Vorgabe).
    learned: bool,
    /// Mittlere Abweichung in ms.
    dev: f64,
}

#[derive(Clone, Debug)]
pub(super) struct RttModel {
    fit: Option<Fit>,
    /// Vorgabe-Steigung in ms je Byte (aus der Funk-Datenrate).
    prior: f64,
}

impl Fit {
    fn base(&self) -> f64 {
        (self.my - self.slope * self.mx).max(0.0)
    }

    fn predict(&self, x: f64) -> f64 {
        self.base() + self.slope * x
    }
}

/// Gleitender Mittelwert: `alt + w × (neu − alt)`.
fn ewma(old: f64, new: f64, w: f64) -> f64 {
    old + w * (new - old)
}

impl RttModel {
    /// Modell mit der Vorgabe-Steigung für 1200 Baud.
    #[cfg(test)]
    pub(super) fn new() -> RttModel {
        RttModel::for_radio_baud(1200)
    }

    /// Modell mit der Vorgabe-Steigung für die Funk-Datenrate `radio_baud`.
    pub(super) fn for_radio_baud(radio_baud: u32) -> RttModel {
        RttModel {
            fit: None,
            prior: default_slope(radio_baud),
        }
    }

    /// Nimmt eine Messung auf: `bytes` auf der Strecke, Umlaufzeit `rtt_ms`.
    pub(super) fn sample(&mut self, bytes: u64, rtt_ms: u64) {
        let (x, y) = (bytes as f64, rtt_ms as f64);
        let Some(f) = self.fit.as_mut() else {
            self.fit = Some(Fit {
                mx: x,
                my: y,
                mxx: x * x,
                mxy: x * y,
                slope: prior_slope(self.prior, x, y),
                learned: false,
                dev: y / 2.0,
            });
            return;
        };
        // Abweichung gegen die Vorhersage vor dem Einrechnen.
        let err = (y - f.predict(x)).abs();
        f.dev = ewma(f.dev, err, BETA);
        f.mx = ewma(f.mx, x, ALPHA);
        f.my = ewma(f.my, y, ALPHA);
        f.mxx = ewma(f.mxx, x * x, ALPHA);
        f.mxy = ewma(f.mxy, x * y, ALPHA);
        let var = f.mxx - f.mx * f.mx;
        if var >= MIN_VAR {
            let cov = f.mxy - f.mx * f.my;
            f.slope = (cov / var).clamp(0.0, MAX_SLOPE);
            f.learned = true;
        } else if !f.learned {
            f.slope = prior_slope(self.prior, f.mx, f.my);
        }
    }

    /// Vorhergesagte Umlaufzeit in ms für `bytes` auf der Strecke.
    pub(super) fn predict(&self, bytes: u64) -> Option<u64> {
        self.fit.map(|f| f.predict(bytes as f64).round() as u64)
    }

    /// Grundzeit in ms (Umlaufzeit ohne Byte).
    pub(super) fn base_ms(&self) -> Option<u64> {
        self.fit.map(|f| f.base().round() as u64)
    }

    /// Zeit je Byte in µs.
    pub(super) fn per_byte_us(&self) -> Option<u32> {
        self.fit.map(|f| (f.slope * 1000.0).round() as u32)
    }

    /// Mittlere Abweichung in ms.
    pub(super) fn dev_ms(&self) -> Option<u64> {
        self.fit.map(|f| f.dev.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_line() {
        let mut m = RttModel::new();
        let xs = [40u64, 120, 280, 1100];
        for i in 0..40 {
            let x = xs[i % 4];
            m.sample(x, (200.0 + 8.33 * x as f64).round() as u64);
        }
        let base = m.base_ms().unwrap();
        assert!((190..=210).contains(&base), "Grundzeit {base}");
        let slope = m.per_byte_us().unwrap();
        assert!((8000..=8700).contains(&slope), "Steigung {slope}");
        let p = m.predict(1100).unwrap();
        assert!((9300..=9500).contains(&p), "Vorhersage {p}");
    }

    #[test]
    fn constant_x_uses_prior_slope() {
        let mut m = RttModel::new();
        for _ in 0..20 {
            m.sample(30, 500);
        }
        // Vorgabe-Steigung 1200 Baud: Grundzeit 500 − 8,333 × 30 = 250
        assert_eq!(m.per_byte_us(), Some(8333));
        assert_eq!(m.base_ms(), Some(250));
        assert_eq!(m.predict(30), Some(500));
    }

    #[test]
    fn radio_baud_sets_default_slope() {
        for (baud, us) in [(1200, 8333), (9600, 1042), (0, 8333)] {
            let mut m = RttModel::for_radio_baud(baud);
            for _ in 0..20 {
                m.sample(30, 500);
            }
            assert_eq!(m.per_byte_us(), Some(us), "{baud} Baud");
        }
    }

    #[test]
    fn prior_slope_until_size_spread() {
        let mut m = RttModel::new();
        for _ in 0..10 {
            m.sample(30, 500);
        }
        assert_eq!(m.per_byte_us(), Some(8333));
        // Strecke mit 2 ms/Byte und verschieden langen Frames: die
        // Regression ersetzt die Vorgabe.
        for i in 0..40 {
            let x = [30u64, 300][i % 2];
            m.sample(x, 440 + 2 * x);
        }
        let slope = m.per_byte_us().unwrap();
        assert!((1800..=2300).contains(&slope), "Steigung {slope}");
    }

    #[test]
    fn fast_link_t1_near_measurement() {
        // AXUDP: kurze, wenig verschiedene Frames, Umlauf um 40 ms.
        let mut m = RttModel::new();
        for i in 0..30u64 {
            m.sample(30 + (i * 7) % 31, 38 + i % 5);
        }
        // T1 wie in `t1_ms`: Vorhersage + 4 × Abweichung, 256-Byte-Frame.
        let t1 = m.predict(256 + FRAME_OVERHEAD).unwrap() + 4 * m.dev_ms().unwrap();
        assert!(t1 <= 1500, "T1 {t1} ms");
        assert!(m.per_byte_us().unwrap() < 8333);
    }

    #[test]
    fn dev_tracks_jitter() {
        let mut m = RttModel::new();
        for i in 0..40 {
            m.sample(30, if i % 2 == 0 { 400 } else { 600 });
        }
        let dev = m.dev_ms().unwrap();
        assert!((60..=140).contains(&dev), "Abweichung {dev}");
    }

    #[test]
    fn no_sample_no_prediction() {
        let m = RttModel::new();
        assert_eq!(m.predict(100), None);
        assert_eq!(
            (m.base_ms(), m.per_byte_us(), m.dev_ms()),
            (None, None, None)
        );
    }
}
