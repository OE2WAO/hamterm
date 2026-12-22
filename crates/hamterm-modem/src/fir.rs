//! FIR-Filter für den Empfang: Filtertabellen mit 16-facher Überabtastung
//! (Zwischenwerte zwischen zwei Abtastwerten) und ein Abwärtstaster.
//!
//! Nachbau des Verfahrens aus afskmodem (dxlAPRS, Christian Rabler OE5DXL), GPL-2.0-or-later

use std::f64::consts::PI;

/// Überabtastung der Filtertabellen (`AOVERSAMP`/`DOVERSAMP`).
pub(crate) const OVERSAMP: usize = 16;
/// Länge des Bandfilters in Abtastwerten (`AFIRLEN`).
pub(crate) const AFIR_LEN: usize = 32;
/// Länge des Tiefpasses auf dem Frequenzsignal (`DFIRLEN`).
pub(crate) const DFIR_LEN: usize = 64;

/// Halbes Hamming-Fenster über `t` (Mitte bei Index 0), wie `Hamming()`.
fn hamming_half(t: &mut [f64]) {
    let n = t.len() as f64;
    for (i, v) in t.iter_mut().enumerate() {
        *v *= 0.54 + 0.46 * (PI * i as f64 / n).cos();
    }
}

/// Spiegelt die halbe Kennlinie `t` zur symmetrischen Tabelle der Länge `2·t.len()`
/// (Mitte bei `t.len()-1`, letzter Eintrag 0 wie im Original).
fn mirror(t: &[f64]) -> Vec<f32> {
    let h = t.len();
    let mut tab = vec![0.0f32; 2 * h];
    for (i, &v) in t.iter().enumerate() {
        tab[h - 1 + i] = v as f32;
        tab[h - 1 - i] = v as f32;
    }
    tab
}

/// Bandpass `f0`…`f1` Hz für `AFIR_LEN` Abtastwerte bei `rate`, als Tabelle mit
/// `AFIR_LEN·OVERSAMP` Einträgen (wie `initafir`, Entzerrung 0).
pub(crate) fn band_table(rate: f64, f0: f64, f1: f64) -> Vec<f32> {
    let half = AFIR_LEN * OVERSAMP / 2;
    let f00 = f0 * AFIR_LEN as f64 / rate;
    let f10 = f1 * AFIR_LEN as f64 / rate;
    let lo = f00.trunc() as usize;
    let hi = f10.trunc() as usize + 1;
    let mut t = vec![0.0f64; half];
    for f in lo..=hi {
        let mut e = 1.0;
        if f == lo {
            e *= 1.0 - f00.fract();
        }
        if f == hi {
            e *= f10.fract();
        }
        for (i, v) in t.iter_mut().enumerate() {
            *v += if f == 0 {
                e * 0.5
            } else {
                e * (PI * (i * f) as f64 / half as f64).cos()
            };
        }
    }
    hamming_half(&mut t);
    let mut tab = mirror(&t);
    if f0 > 0.0 {
        // Gleichanteil null machen
        let mean = tab.iter().sum::<f32>() / tab.len() as f32;
        for v in &mut tab {
            *v -= mean;
        }
    }
    tab
}

/// Tiefpass bis `fg` Hz für `DFIR_LEN` Abtastwerte bei `rate`, als Tabelle mit
/// `DFIR_LEN·OVERSAMP` Einträgen (wie `initdfir`).
pub(crate) fn low_table(rate: f64, fg: f64) -> Vec<f32> {
    let half = DFIR_LEN * OVERSAMP / 2;
    let f1 = fg * DFIR_LEN as f64 / rate;
    let top = f1.trunc() as usize + 1;
    let mut t = vec![0.5f64; half];
    for f in 1..=top {
        let e = if f == top { f1.fract() } else { 1.0 };
        for (i, v) in t.iter_mut().enumerate() {
            *v += e * (PI * (i * f) as f64 / half as f64).cos();
        }
    }
    hamming_half(&mut t);
    mirror(&t)
}

/// Faltung wie `Fir()`: `hist` sind die letzten Werte, ältester zuerst; jeder
/// `OVERSAMP`-te Tabelleneintrag ab `sub` ist ein Koeffizient. `sub` > 0 verschiebt
/// den Zeitpunkt um `sub/OVERSAMP` Abtastwerte in die Vergangenheit.
#[inline]
pub(crate) fn poly(hist: &[f32], sub: usize, table: &[f32]) -> f32 {
    table[sub..]
        .iter()
        .step_by(OVERSAMP)
        .zip(hist)
        .map(|(c, x)| c * x)
        .sum()
}

/// Ringpuffer fester Länge, doppelt abgelegt, damit die letzten `len` Werte
/// immer zusammenhängend lesbar sind.
#[derive(Clone, Debug)]
pub(crate) struct History {
    buf: Vec<f32>,
    pos: usize,
}

impl History {
    pub(crate) fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; 2 * len],
            pos: 0,
        }
    }

    pub(crate) fn push(&mut self, v: f32) {
        let len = self.buf.len() / 2;
        self.buf[self.pos] = v;
        self.buf[self.pos + len] = v;
        self.pos = (self.pos + 1) % len;
    }

    /// Die letzten Werte, ältester zuerst.
    pub(crate) fn last(&self) -> &[f32] {
        let len = self.buf.len() / 2;
        &self.buf[self.pos..self.pos + len]
    }
}

/// Durchlass des Abwärtstasters als Anteil der internen Rate: die Grenze des
/// Tiefpasses liegt bei 0,3·interne Rate.
pub(crate) const PASS_RATIO: f64 = 0.3;

/// Tiefpass mit Abwärtstastung um einen ganzzahligen Faktor auf etwa
/// `target_hz` (bei 16 kHz: 48 000 → 16 000, 44 100 → 14 700 Hz), aber nicht
/// unter `min_hz`. Fensterfunktion Hamming.
#[derive(Clone, Debug)]
pub(crate) struct Decimator {
    factor: usize,
    taps: Vec<f32>,
    hist: History,
    count: usize,
}

impl Decimator {
    /// `target_hz`: gewünschte interne Rate (gerundet auf einen ganzzahligen
    /// Faktor); `min_hz`: Untergrenze der internen Rate. Wer das Band bis
    /// `pass_hz` braucht, verlangt mindestens `pass_hz / 0,3`, sonst läge die
    /// Grenze des Tiefpasses darunter. Höchstens die Gerätrate.
    pub(crate) fn new(rate: u32, target_hz: f64, min_hz: f64) -> Self {
        let rate = f64::from(rate);
        let wanted = (rate / target_hz).round() as usize;
        let limit = (rate / min_hz).floor() as usize;
        let factor = wanted.min(limit).max(1);
        let n = 16 * factor + 1;
        // Grenze bei 0,3·interne Rate: durchlässig bis über das Nutzband,
        // sperrt alles, was darauf zurückfalten würde.
        let fc = PASS_RATIO / factor as f64;
        let mid = (n - 1) as f64 / 2.0;
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let x = i as f64 - mid;
                let sinc = if x == 0.0 {
                    2.0 * fc
                } else {
                    (2.0 * PI * fc * x).sin() / (PI * x)
                };
                sinc * (0.54 - 0.46 * (2.0 * PI * i as f64 / (n - 1) as f64).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        for t in &mut taps {
            *t /= sum;
        }
        Self {
            factor,
            taps: taps.into_iter().map(|t| t as f32).collect(),
            hist: History::new(n),
            count: 0,
        }
    }

    pub(crate) fn factor(&self) -> usize {
        self.factor
    }

    /// Nimmt einen Eingangswert; liefert jeden `factor`-ten Ausgangswert.
    #[inline]
    pub(crate) fn push(&mut self, v: f32) -> Option<f32> {
        if self.factor == 1 {
            return Some(v);
        }
        self.hist.push(v);
        self.count += 1;
        if self.count < self.factor {
            return None;
        }
        self.count = 0;
        Some(
            self.hist
                .last()
                .iter()
                .zip(&self.taps)
                .map(|(x, c)| x * c)
                .sum(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(taps: &[f32], f: f64, rate: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &c) in taps.iter().enumerate() {
            let w = 2.0 * PI * f * i as f64 / rate;
            re += f64::from(c) * w.cos();
            im += f64::from(c) * w.sin();
        }
        (re * re + im * im).sqrt()
    }

    #[test]
    fn band_table_passes_tones_blocks_dc() {
        let rate = 16_000.0;
        let tab = band_table(rate, 900.0, 2500.0);
        assert_eq!(tab.len(), 512);
        let taps: Vec<f32> = tab.iter().step_by(OVERSAMP).copied().collect();
        let g1200 = gain(&taps, 1200.0, rate);
        let g2200 = gain(&taps, 2200.0, rate);
        assert!(gain(&taps, 0.0, rate) < 0.05 * g1200);
        assert!(
            (g1200 / g2200 - 1.0).abs() < 0.25,
            "Verkippung {g1200} {g2200}"
        );
        assert!(gain(&taps, 6000.0, rate) < 0.2 * g1200);
    }

    #[test]
    fn low_table_symmetric_lowpass() {
        let rate = 16_000.0;
        let tab = low_table(rate, 900.0);
        assert_eq!(tab.len(), 1024);
        for i in 0..511 {
            assert_eq!(tab[511 - i], tab[511 + i]);
        }
        let taps: Vec<f32> = tab.iter().step_by(OVERSAMP).copied().collect();
        assert!(gain(&taps, 2400.0, rate) < 0.1 * gain(&taps, 0.0, rate));
    }

    #[test]
    fn history_keeps_order() {
        let mut h = History::new(4);
        for v in 1..=6 {
            h.push(v as f32);
        }
        assert_eq!(h.last(), &[3.0, 4.0, 5.0, 6.0]);
    }

    #[test]
    fn decimator_rates() {
        // AFSK 1200: Ziel 16 kHz, mindestens 12 Werte je Bit (14,4 kHz)
        let afsk1200 = |rate| Decimator::new(rate, 16_000.0, 14_400.0);
        assert_eq!(afsk1200(48_000).factor(), 3);
        assert_eq!(afsk1200(44_100).factor(), 3);
        assert_eq!(afsk1200(16_000).factor(), 1);
        assert_eq!(afsk1200(8_000).factor(), 1);
        assert_eq!(afsk1200(96_000).factor(), 6);
        let d = afsk1200(48_000);
        assert!((gain(&d.taps, 2500.0, 48_000.0) - 1.0).abs() < 0.05);
        assert!(gain(&d.taps, 13_500.0, 48_000.0) < 0.01);
    }

    #[test]
    fn decimator_keeps_min_rate() {
        // Schmales Ziel, aber die Untergrenze verlangt mehr: sie gewinnt.
        assert_eq!(Decimator::new(48_000, 4000.0, 10_000.0).factor(), 4);
        // Untergrenze über der Gerätrate: kein Abwärtstasten.
        assert_eq!(Decimator::new(16_000, 16_000.0, 28_800.0).factor(), 1);
        assert_eq!(Decimator::new(44_100, 16_000.0, 28_800.0).factor(), 1);
        // 300 Bd: Ziel 7,2 kHz, Untergrenze 1875/0,3 = 6250 Hz
        assert_eq!(Decimator::new(48_000, 7200.0, 6250.0).factor(), 7);
        assert_eq!(Decimator::new(44_100, 7200.0, 6250.0).factor(), 6);
    }
}
