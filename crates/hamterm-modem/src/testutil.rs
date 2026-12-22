//! Hilfen für die Modem-Tests: Zufallsdaten, Signale, Rauschen, Auswertung.

use crate::modem::{new_modem, ModemParams, RxFrame};
use std::f64::consts::TAU;

pub(crate) const TXDELAY_MS: u16 = 100;
pub(crate) const TXTAIL_MS: u16 = 10;
pub(crate) const GAP_S: f64 = 0.1;
pub(crate) const N_FRAMES: usize = 100;

/// Kleiner deterministischer Zufallsgenerator (xorshift64*).
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Gleichverteilt in (0, 1].
    pub(crate) fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) + 1) as f64 / (1u64 << 53) as f64
    }
    /// Normalverteilt (Box-Muller).
    pub(crate) fn gauss(&mut self) -> f64 {
        let (u1, u2) = (self.unit(), self.unit());
        (-2.0 * u1.ln()).sqrt() * (TAU * u2).cos()
    }
}

pub(crate) fn test_frames(seed: u64) -> Vec<Vec<u8>> {
    let mut rng = Rng::new(seed);
    (0..N_FRAMES)
        .map(|_| {
            let len = 20 + (rng.next_u64() % 237) as usize;
            (0..len).map(|_| rng.next_u64() as u8).collect()
        })
        .collect()
}

pub(crate) fn clean_signal_p(
    p: ModemParams,
    rate: u32,
    level: f32,
    frames: &[Vec<u8>],
) -> Vec<f32> {
    let (mut tx, _) = new_modem(p, rate, level);
    let gap = (f64::from(rate) * GAP_S) as usize;
    let mut out = vec![0.0; gap];
    for f in frames {
        out.extend(tx.modulate(std::slice::from_ref(f), TXDELAY_MS, TXTAIL_MS));
        out.extend(std::iter::repeat_n(0.0, gap));
    }
    out
}

pub(crate) fn decode_p(p: ModemParams, rate: u32, samples: &[f32]) -> Vec<RxFrame> {
    let (_, mut rx) = new_modem(p, rate, 0.5);
    let mut out = Vec::new();
    let sizes = [1024usize, 37, 480, 4096, 1];
    let mut pos = 0;
    let mut k = 0;
    while pos < samples.len() {
        let n = sizes[k % sizes.len()].min(samples.len() - pos);
        rx.process(&samples[pos..pos + n], &mut out);
        pos += n;
        k += 1;
    }
    out
}

/// Anzahl der gesendeten Rahmen, die (in Reihenfolge) wieder ankamen.
pub(crate) fn count_ok(sent: &[Vec<u8>], got: &[RxFrame]) -> usize {
    let mut i = 0;
    let mut ok = 0;
    for f in got {
        if let Some(j) = sent[i..].iter().position(|s| *s == f.data) {
            ok += 1;
            i += j + 1;
        }
    }
    ok
}

pub(crate) fn roundtrip_p(p: ModemParams, rate: u32, samples: &[f32], frames: &[Vec<u8>]) -> usize {
    let got = decode_p(p, rate, samples);
    let ok = count_ok(frames, &got);
    assert_eq!(ok, got.len(), "unerwartete Rahmen dekodiert");
    ok
}

/// Mittlere Leistung des Signals ohne die Pausen.
pub(crate) fn signal_power(samples: &[f32]) -> f64 {
    let on: Vec<f64> = samples
        .iter()
        .filter(|v| **v != 0.0)
        .map(|&v| f64::from(v) * f64::from(v))
        .collect();
    on.iter().sum::<f64>() / on.len() as f64
}

pub(crate) fn add_noise(samples: &mut [f32], sigma: f64, seed: u64) {
    let mut rng = Rng::new(seed);
    for v in samples {
        *v += (rng.gauss() * sigma) as f32;
    }
}

/// Effektivwert weißen Rauschens bei `rate`, das in der Bandbreite `bw_hz`
/// die Leistung `p_signal / snr` hat.
pub(crate) fn noise_sigma_bw(rate: u32, p_signal: f64, snr_db: f64, bw_hz: f64) -> f64 {
    let p_band = p_signal / 10f64.powf(snr_db / 10.0);
    (p_band * (f64::from(rate) / 2.0) / bw_hz).sqrt()
}
