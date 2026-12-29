//! AFSK-Sender: Mark = Mitte − Shift/2, Space = Mitte + Shift/2, phasenstetig
//! (Standard Bell 202: 1200 Bd, Mark 1200 Hz, Space 2200 Hz).
//!
//! Nachbau des Verfahrens aus afskmodem (dxlAPRS, Christian Rabler OE5DXL), GPL-2.0-or-later

use crate::hdlc::encode_stream;
use crate::modem::Modulator;
use std::f64::consts::TAU;

/// Anzahl Flags für eine Zeit in ms bei `baud` (ein Flag = 8 Bit), mindestens
/// `min`. Aufgerundet, damit die eingestellte TXDelay nie unterschritten wird;
/// afskmodem rundet dagegen ab (`txdel = configbaud·configtxdel/8000`).
pub(crate) fn flags_for(ms: u16, min: usize, baud: u32) -> usize {
    ((usize::from(ms) * baud as usize).div_ceil(8000)).max(min)
}

pub struct AfskModulator {
    rate: u32,
    level: f32,
    baud: u32,
    fx25: u8,
    mark_hz: f64,
    space_hz: f64,
}

impl AfskModulator {
    /// `baud` Bit/s, Töne Mitte `mid_hz` ∓ `shift_hz`/2.
    pub fn new(rate: u32, level: f32, baud: u32, mid_hz: u32, shift_hz: u32) -> Self {
        let mid = f64::from(mid_hz);
        let half = f64::from(shift_hz) / 2.0;
        Self {
            rate,
            level: level.clamp(0.0, 1.0),
            baud: baud.max(1),
            fx25: 0,
            mark_hz: mid - half,
            space_hz: mid + half,
        }
    }

    /// Erzeugt die Tonwerte zum NRZI-Pegelstrom: Pegel `true` = Mark,
    /// `false` = Space. Die Phase läuft über Bitgrenzen stetig weiter.
    fn render(&self, levels: &[bool]) -> Vec<f32> {
        let rate = u64::from(self.rate);
        let baud = u64::from(self.baud);
        let mut out = Vec::with_capacity(levels.len() * rate as usize / baud as usize + 1);
        let mut phase = 0.0f64;
        let mut done = 0u64;
        for (i, &mark) in levels.iter().enumerate() {
            let end = ((i as u64 + 1) * rate + baud / 2) / baud;
            let step = TAU * if mark { self.mark_hz } else { self.space_hz } / rate as f64;
            while done < end {
                out.push((phase.sin() * f64::from(self.level)) as f32);
                phase += step;
                if phase >= TAU {
                    phase -= TAU;
                }
                done += 1;
            }
        }
        out
    }
}

impl Modulator for AfskModulator {
    fn modulate(&mut self, frames: &[Vec<u8>], txdelay_ms: u16, txtail_ms: u16) -> Vec<f32> {
        let bits = encode_stream(
            frames,
            flags_for(txdelay_ms, 2, self.baud),
            flags_for(txtail_ms, 1, self.baud),
            self.fx25,
        );
        self.render(&bits)
    }

    fn set_fx25(&mut self, check: u8) {
        self.fx25 = check;
    }

    fn set_level(&mut self, level: f32) {
        self.level = level.clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hdlc::encode_bits;
    use crate::wav;

    fn afsk1200(rate: u32, level: f32) -> AfskModulator {
        AfskModulator::new(rate, level, 1200, 1700, 1000)
    }

    fn frame() -> Vec<u8> {
        (0..20u8)
            .map(|i| i.wrapping_mul(37).wrapping_add(5))
            .collect()
    }

    #[test]
    fn length_matches_bits() {
        let f = frame();
        let mut m = afsk1200(48_000, 0.8);
        let s = m.modulate(std::slice::from_ref(&f), 300, 10);
        let bits = encode_bits(&f, flags_for(300, 2, 1200), flags_for(10, 1, 1200)).len();
        assert!(
            s.len().abs_diff(bits * 40) <= 1,
            "{} vs {}",
            s.len(),
            bits * 40
        );
    }

    #[test]
    fn flag_counts() {
        assert_eq!(flags_for(300, 2, 1200), 45);
        assert_eq!(flags_for(0, 2, 1200), 2);
        assert_eq!(flags_for(1, 1, 1200), 1);
    }

    #[test]
    fn level_respected() {
        let mut m = afsk1200(48_000, 0.5);
        let s = m.modulate(&[frame()], 100, 10);
        let max = s.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!((0.49..=0.5 + 1e-3).contains(&max), "max {max}");
    }

    #[test]
    fn phase_continuous() {
        for rate in [44_100u32, 48_000] {
            let mut m = afsk1200(rate, 0.7);
            let s = m.modulate(&[frame(), frame()], 100, 10);
            let lim = (TAU * 2200.0 / f64::from(rate)) as f32 * 0.7 + 1e-3;
            for w in s.windows(2) {
                assert!((w[1] - w[0]).abs() <= lim, "Sprung bei {rate} Hz");
            }
        }
    }

    #[test]
    fn tones_have_expected_frequency() {
        for rate in [44_100u32, 48_000] {
            let s = afsk1200(rate, 1.0).render(&vec![true; 1200]);
            let crossings = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((crossings as i32 - 1200).abs() <= 5, "{rate}: {crossings}");
            let s = afsk1200(rate, 1.0).render(&vec![false; 1200]);
            let crossings = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((crossings as i32 - 2200).abs() <= 5, "{rate}: {crossings}");
        }
    }

    /// Mark = Mitte − Shift/2, Space = Mitte + Shift/2 bei beliebigen Kennwerten.
    #[test]
    fn tones_follow_mid_and_shift() {
        for (baud, mid, shift) in [(300u32, 1700u32, 200u32), (2400, 2400, 2400)] {
            for rate in [44_100u32, 48_000] {
                let m = AfskModulator::new(rate, 1.0, baud, mid, shift);
                // Eine Sekunde je Ton
                for (mark, hz) in [(true, mid - shift / 2), (false, mid + shift / 2)] {
                    let s = m.render(&vec![mark; baud as usize]);
                    let crossings = s.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
                    assert!(
                        (crossings as i32 - hz as i32).abs() <= 5,
                        "{baud} Bd {rate} Hz: {crossings} statt {hz}"
                    );
                }
            }
        }
    }

    #[test]
    fn wav_roundtrip() {
        let mut m = afsk1200(44_100, 0.9);
        let s = m.modulate(&[frame()], 50, 10);
        let path = std::env::temp_dir().join("hamterm_modem_roundtrip.wav");
        wav::write_mono_i16(&path, 44_100, &s).unwrap();
        let (rate, back) = wav::read_mono(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 44_100);
        assert_eq!(back.len(), s.len());
        for (a, b) in s.iter().zip(&back) {
            assert!((a - b).abs() <= 1.0 / 32768.0 + 1e-6);
        }
    }
}
