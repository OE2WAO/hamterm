//! FSK-Empfänger (Basisband vom 9k6-Ausgang des Funkgeräts), wahlweise mit
//! G3RUH-Descrambler: Tiefpass, Gleichanteil-Regeneration, Entscheidung mit
//! Bittakt-PLL, Descrambler, NRZI-Pegel an den HDLC-Empfänger.
//!
//! Nachbau des Verfahrens aus afskmodem (dxlAPRS, Christian Rabler OE5DXL), GPL-2.0-or-later

use crate::bitsync::{BitSync, BAUDSAMP};
use crate::fir::{band_table, poly, Decimator, History, AFIR_LEN, OVERSAMP};
use crate::modem::{Demodulator, Fx25Stats, RxFrame};

// Kennwerte wie bei afskmodem für FSK (`-a`, Hilfetext von `Parms`).
/// Grenze des Tiefpasses (−6 dB) in % der Baudrate (`confignyquist`, `-n 65`).
const NYQUIST_PCT: f64 = 65.0;
/// Abklingen der Spitzenwerte je Bit für die Gleichanteil-Regeneration
/// (`clamp`, `-z 996`).
const CLAMP: f32 = 0.996;
/// Nachführschritt der PLL je Pegelwechsel in 1/65536 Halbbit (`pllshift`, `-p 16`).
const PLLSHIFT: i32 = 4096;
/// Interne Rate: Ziel und Untergrenze in Abtastwerten je Bit. Der Tiefpass
/// (`AFIRLEN` 32 Werte) überdeckt so etwa 6 Bit wie bei afskmodem mit 9600 Bd
/// an 48 kHz; der Bittakt liegt über die 16-fache Überabtastung der Tabelle
/// zwischen den Abtastwerten. Langsame Modems tasten dafür abwärts (2400 Bd an
/// 48 kHz: 12 kHz).
const TARGET_SAMPLES_PER_BIT: f64 = 5.0;
const MIN_SAMPLES_PER_BIT: f64 = 4.0;

pub struct FskRx {
    rate: u32,
    baud: u32,
    scrambler: bool,
    decim: Decimator,
    /// Tiefpass-Tabelle und Eingangsverlauf (`afirtab`, `afir`).
    lp_tab: Vec<f32>,
    lp: History,
    /// Phasenschritt je Abtastwert (doppelte Baudrate) und Phase des Bittakts.
    demod_baud: i32,
    baudfine: i32,
    /// Abklingende Spitzenwerte oben und unten (`left`, `freq` in `Fsk()`);
    /// die Entscheidungsschwelle liegt in der Mitte.
    top: f32,
    bottom: f32,
    /// Entscheidung, PLL, Descrambler, HDLC, DCD.
    sync: BitSync,
}

impl FskRx {
    /// Empfänger für `baud` Bit/s bei der Geräterate `rate`, wahlweise mit
    /// G3RUH-Descrambler.
    pub fn new(rate: u32, baud: u32, scrambler: bool) -> Self {
        let baud = baud.max(1);
        let b = f64::from(baud);
        let decim = Decimator::new(rate, TARGET_SAMPLES_PER_BIT * b, MIN_SAMPLES_PER_BIT * b);
        let irate = f64::from(rate) / decim.factor() as f64;
        Self {
            rate,
            baud,
            scrambler,
            // Wie `Config()` für FSK: `initafir(0, baud·nyquist/100)`
            lp_tab: band_table(irate, 0.0, b * NYQUIST_PCT / 100.0),
            lp: History::new(AFIR_LEN),
            demod_baud: (b * f64::from(BAUDSAMP) / irate) as i32 * 2,
            baudfine: 0,
            top: 0.0,
            bottom: 0.0,
            sync: BitSync::new(irate, baud, PLLSHIFT, scrambler),
            decim,
        }
    }

    /// Ein Wert mit interner Abtastrate (Skala ±32768 wie 16-Bit-Eingang).
    fn sample(&mut self, v: f32, out: &mut Vec<RxFrame>) {
        if self.sync.gate(v) {
            self.fsk(v, out);
        }
        self.sync.end_sample();
    }

    /// Wie `Fsk()`: Tiefpass zum Zeitpunkt des Bittakts (zwischen den
    /// Abtastwerten), Schwelle aus der Mitte der Spitzenwerte, Entscheidung.
    fn fsk(&mut self, v: f32, out: &mut Vec<RxFrame>) {
        self.lp.push(v);
        // Abweichung: afskmodem nimmt die Spitzenwerte nur in der Bitmitte.
        // Ohne Scrambler besteht der Vorlauf aus Flags, also einem Pegel mit
        // kurzen Einbrüchen von 1 Bit; liegt der Takt anfangs neben der
        // Bitmitte, erfasst die Bitmitte die Einbrüche nur flach, die Schwelle
        // liegt schief und die PLL findet nicht zur Mitte (2400 Bd an 44,1 kHz:
        // 30 von 40 ersten Durchgängen verloren; das afskmodem-Modell dekodiert
        // sein eigenes 2400-Bd-Signal ohne Scrambler nur zu 17/20). Daher gehen
        // alle Werte des Tiefpasses in die Spitzen ein; das Abklingen bleibt
        // je Bit.
        let now = poly(self.lp.last(), 0, &self.lp_tab);
        self.top = self.top.max(now);
        self.bottom = self.bottom.min(now);
        self.baudfine += self.demod_baud;
        while self.baudfine >= BAUDSAMP {
            self.baudfine -= BAUDSAMP;
            // Der Takt lag `baudfine/demod_baud` Abtastwerte zurück; in
            // 1/16-Schritten in die Vergangenheit verschieben.
            let back = i64::from(self.baudfine.max(0)) * OVERSAMP as i64;
            let sub = ((back + i64::from(self.demod_baud) / 2) / i64::from(self.demod_baud))
                .min(OVERSAMP as i64) as usize;
            let ff = poly(self.lp.last(), sub, &self.lp_tab);
            let threshold = (self.top + self.bottom) * 0.5;
            if let Some(adjust) = self.sync.demod(ff - threshold, out) {
                self.baudfine += adjust;
                // Gleichanteil-Regeneration in der Bitmitte (`clamp`)
                self.top = self.top.max(ff) * CLAMP;
                self.bottom = self.bottom.min(ff) * CLAMP;
            }
        }
    }
}

impl Demodulator for FskRx {
    fn process(&mut self, samples: &[f32], out: &mut Vec<RxFrame>) {
        for &s in samples {
            // Ungültige Werte (NaN/∞) würden alle Filter dauerhaft vergiften
            let s = if s.is_finite() { s } else { 0.0 };
            if let Some(v) = self.decim.push(s) {
                self.sample(v * 32768.0, out);
            }
        }
    }

    fn dcd(&self) -> bool {
        self.sync.dcd()
    }

    fn bad_frames(&self) -> u64 {
        self.sync.bad_frames()
    }

    fn fx25_stats(&self) -> Fx25Stats {
        self.sync.fx25_stats()
    }

    fn reset(&mut self) {
        *self = Self::new(self.rate, self.baud, self.scrambler);
    }
}

#[cfg(test)]
mod tests {
    use crate::modem::{new_modem, ModemMode, ModemParams, RxFrame};
    use crate::testutil::*;

    const LEVEL: f32 = 0.5;

    fn fsk(baud: u32, scrambler: bool) -> ModemParams {
        ModemParams {
            mode: ModemMode::Fsk { scrambler },
            baud,
        }
    }

    /// Effektivwert des Rauschens für den Störabstand `snr_db` in der
    /// Bandbreite der Baudrate.
    fn sigma(p: ModemParams, rate: u32, samples: &[f32], snr_db: f64) -> f64 {
        noise_sigma_bw(rate, signal_power(samples), snr_db, f64::from(p.baud))
    }

    /// 100 Durchgänge mit je einem Rahmen; liefert die Anzahl richtiger Rahmen.
    /// Jeder Durchgang beginnt nach 100 ms Stille; der erste trifft auf einen
    /// frischen Empfänger und muss ebenfalls ankommen.
    fn run(p: ModemParams, rate: u32, snr_db: Option<f64>, seed: u64) -> usize {
        let frames = test_frames(seed);
        let mut s = clean_signal_p(p, rate, LEVEL, &frames);
        if let Some(snr) = snr_db {
            let sg = sigma(p, rate, &s, snr);
            add_noise(&mut s, sg, 40 + seed);
        }
        let got = decode_p(p, rate, &s);
        if snr_db.is_none() {
            assert_eq!(
                got.first().map(|f| &f.data),
                Some(&frames[0]),
                "{} Bd {rate} Hz: erster Durchgang nach Stille fehlt",
                p.baud
            );
        }
        let ok = count_ok(&frames, &got);
        assert_eq!(ok, got.len(), "unerwartete Rahmen dekodiert");
        ok
    }

    #[test]
    fn fsk_roundtrip_rates() {
        for (i, baud) in [2400u32, 4800, 9600].into_iter().enumerate() {
            let p = fsk(baud, true);
            let seed = 50 + 2 * i as u64;
            let ok = run(p, 48_000, None, seed);
            assert_eq!(ok, N_FRAMES, "{baud} Bd ohne Rauschen: {ok}/{N_FRAMES}");
            let ok = run(p, 48_000, Some(15.0), seed + 1);
            assert!(ok >= 95, "{baud} Bd bei 15 dB: nur {ok}/{N_FRAMES}");
        }
    }

    /// Erster Durchgang nach Stille auf einen frischen Empfänger mit kurzer
    /// TXDelay (50 ms), bei 48 kHz (ganzzahlig viele Abtastwerte je Bit) und
    /// verschiedenen Anfangslagen des Bittakts.
    #[test]
    fn fsk_first_burst_after_silence() {
        let rate = 48_000u32;
        for baud in [2400u32, 4800, 9600] {
            let p = fsk(baud, true);
            let frames = test_frames(60 + u64::from(baud));
            let per_bit = (rate / baud) as usize;
            for shift in 0..per_bit {
                let (mut tx, _) = new_modem(p, rate, LEVEL);
                let mut s = vec![0.0f32; rate as usize / 2 + shift];
                s.extend(tx.modulate(&frames[..1], 50, TXTAIL_MS));
                s.extend(vec![0.0f32; rate as usize / 10]);
                let got = decode_p(p, rate, &s);
                assert_eq!(
                    count_ok(&frames[..1], &got),
                    1,
                    "{baud} Bd, Versatz {shift} Abtastwerte: Rahmen fehlt"
                );
            }
        }
    }

    #[test]
    fn fsk9600_44k1() {
        let ok = run(fsk(9600, true), 44_100, None, 70);
        assert_eq!(ok, N_FRAMES, "nur {ok}/{N_FRAMES}");
    }

    #[test]
    fn fsk_inverted_polarity() {
        let p = fsk(9600, true);
        let frames = test_frames(71);
        let s: Vec<f32> = clean_signal_p(p, 48_000, LEVEL, &frames)
            .into_iter()
            .map(|v| -v)
            .collect();
        let got = decode_p(p, 48_000, &s);
        assert_eq!(count_ok(&frames, &got), N_FRAMES);
    }

    #[test]
    fn fsk_dc_offset() {
        let p = fsk(9600, true);
        let frames = test_frames(72);
        let s: Vec<f32> = clean_signal_p(p, 48_000, LEVEL, &frames)
            .into_iter()
            .map(|v| v + 0.3)
            .collect();
        let ok = count_ok(&frames, &decode_p(p, 48_000, &s));
        assert!(ok >= 98, "nur {ok}/{N_FRAMES}");
    }

    #[test]
    fn fsk_without_scrambler() {
        let ok = run(fsk(2400, false), 48_000, None, 73);
        assert_eq!(ok, N_FRAMES, "nur {ok}/{N_FRAMES}");
    }

    #[test]
    fn fsk_scrambler_mismatch_decodes_nothing() {
        let frames = test_frames(74);
        let s = clean_signal_p(fsk(9600, true), 48_000, LEVEL, &frames);
        assert_eq!(decode_p(fsk(9600, false), 48_000, &s).len(), 0);
        // Gegenprobe: mit Scrambler kommen die Rahmen an
        assert_eq!(
            count_ok(&frames, &decode_p(fsk(9600, true), 48_000, &s)),
            N_FRAMES
        );
    }

    /// Zwei Durchgänge mit je `frames` und `txdelay_ms`, dazwischen Stille bzw.
    /// Rauschen 20 dB unter dem Signal (in der Bandbreite der Baudrate).
    fn burst(p: ModemParams, txdelay_ms: u16, frames: &[Vec<u8>], noise: bool) -> Vec<RxFrame> {
        let rate = 48_000;
        let (mut tx, _) = new_modem(p, rate, LEVEL);
        let gap = vec![0.0f32; rate as usize / 2];
        let mut s = gap.clone();
        for _ in 0..2 {
            s.extend(tx.modulate(frames, txdelay_ms, TXTAIL_MS));
            s.extend(&gap);
        }
        if noise {
            let sg = sigma(p, rate, &s, 20.0);
            add_noise(&mut s, sg, 11);
        }
        decode_p(p, rate, &s)
    }

    #[test]
    fn fsk_measures_txdelay() {
        let p = fsk(9600, true);
        let frames = test_frames(75);
        for noise in [false, true] {
            for txd in [100u16, 300] {
                let got = burst(p, txd, &frames[..3], noise);
                assert_eq!(got.len(), 6, "txd {txd} noise {noise}");
                for (i, f) in got.iter().enumerate() {
                    if i % 3 == 0 {
                        let ms = f.txdelay_ms.expect("keine TXDelay gemessen");
                        assert!(
                            ms + 25 >= txd && ms <= txd + 25,
                            "txd {txd} noise {noise}: gemessen {ms}"
                        );
                    } else {
                        assert_eq!(f.txdelay_ms, None, "txd {txd} noise {noise} Rahmen {i}");
                    }
                }
                assert!(got.iter().all(|f| f.quality >= 50), "{got:?}");
            }
        }
    }

    /// DCD-Verlauf in Schritten von `step` Abtastwerten.
    fn dcd_trace(p: ModemParams, rate: u32, samples: &[f32], step: usize) -> (Vec<bool>, usize) {
        let (_, mut rx) = new_modem(p, rate, LEVEL);
        let mut out = Vec::new();
        let trace = samples
            .chunks(step)
            .map(|c| {
                rx.process(c, &mut out);
                rx.dcd()
            })
            .collect();
        (trace, out.len())
    }

    /// Rauschen allein: kein DCD, keine Rahmen. Ein Durchgang darin: DCD
    /// höchstens 50 ms nach Beginn an, höchstens 50 ms nach Ende aus.
    #[test]
    fn fsk_dcd() {
        let rate = 48_000u32;
        let step = 240; // 5 ms
        let p = fsk(9600, true);

        let mut s = vec![0.0f32; rate as usize * 5];
        add_noise(&mut s, 0.1, 98);
        let (trace, frames) = dcd_trace(p, rate, &s, step);
        let on = trace.iter().filter(|d| **d).count();
        assert_eq!(frames, 0);
        assert!(on * 50 <= trace.len(), "DCD {on} von {} an", trace.len());

        for noise in [false, true] {
            let lead = rate as usize;
            let (mut tx, _) = new_modem(p, rate, LEVEL);
            let frame: Vec<u8> = (0..150u8).map(|i| i.wrapping_mul(29)).collect();
            let burst = tx.modulate(&[frame], 50, 10);
            let mut s = vec![0.0f32; lead];
            s.extend(&burst);
            s.extend(vec![0.0f32; rate as usize]);
            if noise {
                let sg = sigma(p, rate, &burst, 20.0);
                add_noise(&mut s, sg, 7);
            }
            let (trace, frames) = dcd_trace(p, rate, &s, step);
            assert_eq!(frames, 1, "noise {noise}: Rahmen nicht empfangen");
            let start = lead / step;
            let end = (lead + burst.len()) / step;
            let within = 50 * rate as usize / 1000 / step;
            assert!(!trace[start - 1], "noise {noise}: DCD vor Signalbeginn an");
            let on_at = trace[start..].iter().position(|d| *d).expect("DCD nie an");
            assert!(
                on_at <= within,
                "noise {noise}: DCD erst nach {} ms an",
                on_at * 5
            );
            assert!(
                trace[start + within..end].iter().all(|d| *d),
                "noise {noise}: DCD während des Signals aus"
            );
            let off_at = trace[end..].iter().position(|d| !*d).expect("DCD nie aus");
            assert!(
                off_at <= within,
                "noise {noise}: DCD erst nach {} ms aus",
                off_at * 5
            );
            assert!(
                trace[end + within..].iter().all(|d| !*d),
                "noise {noise}: DCD nach dem Signal wieder an"
            );
        }
    }

    /// Ohne Scrambler ist der Vorlauf ein Pegel mit 1-Bit-Einbrüchen (Flags).
    /// Erster Durchgang auf einen frischen Empfänger, verschiedene Anfangslagen
    /// (siehe Gleichanteil-Regeneration in `fsk()`; vorher gingen bei 44,1 kHz
    /// 30/40 bzw. 20/40 erste Rahmen verloren).
    #[test]
    fn fsk_first_burst_unscrambled() {
        for rate in [44_100u32, 48_000] {
            for baud in [2400u32, 4800] {
                let p = fsk(baud, false);
                let lost = (0..40usize)
                    .filter(|&k| {
                        let frames = test_frames(300 + k as u64);
                        let (mut tx, _) = new_modem(p, rate, LEVEL);
                        let mut s = vec![0.0f32; rate as usize / 2 + k * 3];
                        s.extend(tx.modulate(&frames[..1], 100, TXTAIL_MS));
                        s.extend(vec![0.0f32; rate as usize / 10]);
                        count_ok(&frames[..1], &decode_p(p, rate, &s)) != 1
                    })
                    .count();
                assert_eq!(lost, 0, "{baud} Bd {rate} Hz: {lost}/40 verloren");
            }
        }
    }
}
