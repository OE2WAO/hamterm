//! FSK-Sender (Basisband für den 9k6-Eingang des Funkgeräts), wahlweise mit
//! G3RUH-Scrambler: HDLC-Bits → NRZI → Scrambler → Pulsformer → ±Pegel.
//!
//! Nachbau des Verfahrens aus afskmodem (dxlAPRS, Christian Rabler OE5DXL), GPL-2.0-or-later

use crate::afsk_tx::flags_for;
use crate::hdlc::encode_stream;
use crate::modem::Modulator;
use std::f64::consts::PI;

/// Grenze des Pulsformers in % der Baudrate (wie der Empfangstiefpass,
/// afskmodem `-n 65`). afskmodem selbst formt mit `TFIR` etwas schmaler
/// (2,88 Oberwellen über 6 Bit, also etwa 48 %).
const NYQUIST_PCT: f64 = 65.0;
/// Länge des Pulsformers in Bit (wie `TFIR`: 6 Bit, `SHIFTBITS`).
const SPAN_BITS: f64 = 6.0;
/// Schritte je Bit für die Bestimmung der Spitze.
const PEAK_STEPS: usize = 256;

/// Antwort des Pulsformers auf ein Bit im Abstand `x` (in Bit) von seiner
/// Mitte: Tiefpass (sinc) mit Hamming-Fenster über `SPAN_BITS`.
fn pulse(x: f64) -> f64 {
    let half = SPAN_BITS / 2.0;
    if x.abs() >= half {
        return 0.0;
    }
    let fc = NYQUIST_PCT / 100.0;
    let sinc = if x == 0.0 {
        2.0 * fc
    } else {
        (2.0 * PI * fc * x).sin() / (PI * x)
    };
    sinc * (0.54 + 0.46 * (PI * x / half).cos())
}

/// G3RUH-Scrambler (1 + x¹² + x¹⁷), multiplikativ: `y = x ⊕ y[n−12] ⊕ y[n−17]`.
/// `state` hält die gesendeten Bits, jüngstes in Bit 0 (wie `tscramb`).
fn scramble(state: &mut u32, x: bool) -> bool {
    let y = x ^ (*state >> 11 & 1 != 0) ^ (*state >> 16 & 1 != 0);
    *state = (*state << 1) | u32::from(y);
    y
}

pub struct FskModulator {
    rate: u32,
    baud: u32,
    scrambler: Option<u32>,
    fx25: u8,
    /// Größte Spitze des ungewichteten geformten Signals.
    peak: f64,
    /// Faktor, damit die Spitze des geformten Signals genau den Sendepegel erreicht.
    gain: f64,
}

impl FskModulator {
    /// `baud` Bit/s, Spitzenpegel `level` (0.0–1.0), wahlweise mit Scrambler.
    pub fn new(rate: u32, level: f32, baud: u32, scrambler: bool) -> Self {
        let level = f64::from(level.clamp(0.0, 1.0));
        // Größte Summe der Beträge aller Bits, die zu einem Zeitpunkt beitragen:
        // so überschwingt keine Bitfolge den Sendepegel.
        let reach = SPAN_BITS as i32 / 2 + 1;
        let peak = (0..PEAK_STEPS)
            .map(|i| {
                let frac = i as f64 / PEAK_STEPS as f64;
                (-reach..=reach)
                    .map(|k| pulse(frac - f64::from(k)).abs())
                    .sum::<f64>()
            })
            .fold(0.0f64, f64::max);
        Self {
            rate,
            baud: baud.max(1),
            fx25: 0,
            scrambler: scrambler.then_some(0),
            peak,
            gain: level / peak,
        }
    }

    /// Geformte Tonwerte zu den gesendeten Bits (`true` = positiver Pegel).
    fn render(&self, bits: &[bool]) -> Vec<f32> {
        let rate = u64::from(self.rate);
        let baud = u64::from(self.baud);
        let n = (bits.len() as u64 * rate + baud / 2) / baud;
        let reach = SPAN_BITS as i64 / 2 + 1;
        (0..n)
            .map(|i| {
                // Zeitpunkt in Bit; Bit k hat seine Mitte bei k + 0,5
                let t = i as f64 * baud as f64 / rate as f64;
                let k0 = t.floor() as i64;
                let sum: f64 = (k0 - reach..=k0 + reach)
                    .filter(|&k| k >= 0 && (k as usize) < bits.len())
                    .map(|k| {
                        let v = if bits[k as usize] { 1.0 } else { -1.0 };
                        v * pulse(t - (k as f64 + 0.5))
                    })
                    .sum();
                (sum * self.gain) as f32
            })
            .collect()
    }
}

impl Modulator for FskModulator {
    fn modulate(&mut self, frames: &[Vec<u8>], txdelay_ms: u16, txtail_ms: u16) -> Vec<f32> {
        // Mit Scrambler zwei Flags mehr am Ende wie afskmodem (`txtail`):
        // der Descrambler der Gegenstelle braucht 17 Bit Nachlauf.
        let extra = if self.scrambler.is_some() { 2 } else { 0 };
        let levels = encode_stream(
            frames,
            flags_for(txdelay_ms, 2, self.baud),
            flags_for(txtail_ms, 1, self.baud) + extra,
            self.fx25,
        );
        let bits: Vec<bool> = match self.scrambler.as_mut() {
            Some(state) => levels.iter().map(|&x| scramble(state, x)).collect(),
            None => levels,
        };
        self.render(&bits)
    }

    fn set_fx25(&mut self, check: u8) {
        self.fx25 = check;
    }

    fn set_level(&mut self, level: f32) {
        self.gain = f64::from(level.clamp(0.0, 1.0)) / self.peak;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Vec<u8> {
        (0..40u8)
            .map(|i| i.wrapping_mul(37).wrapping_add(5))
            .collect()
    }

    #[test]
    fn scrambler_inverts_with_descrambler() {
        // Descrambler wie im Empfänger: x = y ⊕ y[n−12] ⊕ y[n−17]
        let input: Vec<bool> = (0..500u32).map(|i| (i * 7 + i / 3) % 5 < 2).collect();
        let mut tx = 0u32;
        let mut rx = 0u32;
        for &x in &input {
            let y = scramble(&mut tx, x);
            rx = (rx << 1) | u32::from(y);
            let back = (rx & 1 != 0) ^ (rx >> 12 & 1 != 0) ^ (rx >> 17 & 1 != 0);
            assert_eq!(back, x);
        }
    }

    #[test]
    fn scrambler_whitens_flags() {
        // Lauter Flags: ohne Scrambler 7 Pegelwechsel-freie Bits je Byte,
        // mit Scrambler etwa gleich viele Einsen und Nullen.
        let levels = encode_stream::<Vec<u8>>(&[], 200, 0, 0);
        let mut s = 0u32;
        let ones = levels.iter().filter(|&&x| scramble(&mut s, x)).count();
        let share = ones as f64 / levels.len() as f64;
        assert!((0.4..0.6).contains(&share), "Anteil Einsen {share}");
    }

    #[test]
    fn level_and_length() {
        for (rate, baud) in [(48_000u32, 9600u32), (44_100, 9600), (48_000, 2400)] {
            let mut m = FskModulator::new(rate, 0.5, baud, true);
            let s = m.modulate(&[frame()], 100, 10);
            let max = s.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!((0.3..=0.5 + 1e-4).contains(&max), "{baud} Bd: Spitze {max}");
            let bits = encode_stream(
                &[frame()],
                flags_for(100, 2, baud),
                flags_for(10, 1, baud) + 2,
                0,
            )
            .len();
            let want = bits as f64 * f64::from(rate) / f64::from(baud);
            assert!(
                (s.len() as f64 - want).abs() <= 1.0,
                "{} vs {want}",
                s.len()
            );
        }
    }

    /// Das Spektrum endet bei etwa 65 % der Baudrate: oberhalb der Baudrate
    /// bleibt kaum Leistung.
    #[test]
    fn bandwidth_limited() {
        let (rate, baud) = (48_000u32, 9600u32);
        let mut m = FskModulator::new(rate, 0.5, baud, true);
        let frames: Vec<Vec<u8>> = (0..10).map(|_| frame()).collect();
        let s = m.modulate(&frames, 50, 10);
        let power = |f: f64| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &v) in s.iter().enumerate() {
                let w = 2.0 * PI * f * i as f64 / f64::from(rate);
                re += f64::from(v) * w.cos();
                im += f64::from(v) * w.sin();
            }
            re * re + im * im
        };
        let band: f64 = (1..10).map(|i| power(f64::from(i) * 500.0)).sum();
        let above: f64 = (0..9)
            .map(|i| power(11_000.0 + f64::from(i) * 1000.0))
            .sum();
        assert!(
            above < band * 0.01,
            "über der Baudrate {above}, im Band {band}"
        );
    }
}
