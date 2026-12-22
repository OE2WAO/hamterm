//! Gemeinsamer Teil der Empfänger nach dem Filter: Pegelmessung und DCD,
//! Entscheidung mit Bittakt-PLL (`demod()`), wahlweise G3RUH-Descrambler
//! (`demodbit()`), HDLC, Signalqualität und Messung der TXDelay.
//!
//! Nachbau des Verfahrens aus afskmodem (dxlAPRS, Christian Rabler OE5DXL), GPL-2.0-or-later

use crate::fx25::{Fx25Decoder, Fx25Event};
use crate::hdlc::HdlcDecoder;
use crate::modem::{Fx25Stats, RxFrame};

/// Ein Halbbit = `BAUDSAMP` Schritte des Phasenakkumulators.
pub(crate) const BAUDSAMP: i32 = 65_536;
/// Mindest-Spitze-Spitze-Pegel in 16-Bit-Einheiten (`leveldcd`).
const LEVEL_DCD: f32 = 10.0;
/// DCD an, solange der Rauschanteil darunter liegt (`squelchdcd`, 0,14).
const SQUELCH_DCD: f32 = 0.14;
/// Glättung der Mittelwerte je Bit (`sqmed`, `noise`).
const SQ_ALPHA: f32 = 0.05;
/// Pegelmessung in Blöcken von 16 ms (afskmodem: 256 Abtastwerte bei 16 kHz).
const BLOCK_S: f64 = 0.016;

/// Bits 12 und 17 des G3RUH-Scramblers (1 + x¹² + x¹⁷).
const SCRAMB_TAPS: u32 = (1 << 12) | (1 << 17);

/// Entscheidung, Bittakt und Rahmenbildung für einen Empfänger mit der
/// internen Rate `irate`.
pub(crate) struct BitSync {
    baud: u32,
    /// Nachführschritt der PLL je Pegelwechsel (`pllshift`).
    pllshift: i32,
    hdlc: HdlcDecoder,
    /// Läuft neben `hdlc` über dieselben Bits.
    fx25: Fx25Decoder,
    /// Rahmen, den HDLC im laufenden FX.25-Block schon geliefert hat.
    block_frame: Option<Vec<u8>>,
    /// Nach einem FX.25-Block bis zum nächsten Flag: HDLC steckt noch in den
    /// Prüfbyte, sein Prüfsummenfehler zählt nicht.
    block_tail: bool,
    fx25_stats: Fx25Stats,
    /// Letzter NRZI-Pegel.
    level: bool,
    /// G3RUH-Descrambler: letzte empfangene Bits, jüngstes in Bit 0 (`scrambler`).
    descrambler: Option<u32>,
    /// Bittakt mit doppelter Baudrate: abwechselnd Bitgrenze und Bitmitte.
    cbit: bool,
    oldd: bool,
    plld: bool,
    /// Mittelwerte der Entscheidungswerte je Seite und mittlere Abweichung.
    sqmed: [f32; 2],
    noise: f32,
    /// Pegelmessung (Spitze-Spitze, 16-Bit-Einheiten).
    block_len: usize,
    block_pos: usize,
    block_min: f32,
    block_max: f32,
    /// Spitze-Spitze des laufenden Blocks bis zum aktuellen Wert.
    pp: f32,
    last_block_pp: f32,
    adcmax: f32,
    gated: bool,
    dcd: bool,
    /// Bits sauberen Signals seit dem letzten Taktfehler (`flagc`).
    clean_bits: u32,
    /// `clean_bits` beim Beginn des laufenden Rahmens.
    lead_bits: Option<u32>,
    /// Im laufenden Durchgang kam schon ein Rahmen: keine TXDelay mehr messen.
    after_frame: bool,
    /// Rahmen mit falscher Prüfsumme bei erkanntem Signal.
    bad_frames: u64,
}

impl BitSync {
    /// `scrambler`: Empfang mit G3RUH-Descrambler.
    pub(crate) fn new(irate: f64, baud: u32, pllshift: i32, scrambler: bool) -> Self {
        Self {
            baud: baud.max(1),
            pllshift,
            hdlc: HdlcDecoder::new(),
            fx25: Fx25Decoder::new(),
            block_frame: None,
            block_tail: false,
            fx25_stats: Fx25Stats::default(),
            level: false,
            descrambler: scrambler.then_some(0),
            cbit: false,
            oldd: false,
            plld: false,
            sqmed: [0.0; 2],
            noise: 0.0,
            block_len: (irate * BLOCK_S).round() as usize,
            block_pos: 0,
            block_min: 0.0,
            block_max: 0.0,
            pp: 0.0,
            last_block_pp: 0.0,
            adcmax: 0.0,
            gated: true,
            dcd: false,
            clean_bits: 0,
            lead_bits: None,
            after_frame: false,
            bad_frames: 0,
        }
    }

    pub(crate) fn dcd(&self) -> bool {
        self.dcd
    }

    pub(crate) fn bad_frames(&self) -> u64 {
        self.bad_frames
    }

    pub(crate) fn fx25_stats(&self) -> Fx25Stats {
        self.fx25_stats
    }

    /// Pegel des letzten vollen und des laufenden Blocks als Spitze in dBFS.
    fn level_dbfs(&self) -> f32 {
        let peak = self.last_block_pp.max(self.pp) / 2.0 / 32768.0;
        (20.0 * peak.max(1e-5).log10()).min(0.0)
    }

    /// Rauschanteil 0,0 (sauber) … etwa 0,25 (nur Rauschen), wie `noiselevel()`.
    fn noise_level(&self) -> f32 {
        let spread = self.sqmed[1] - self.sqmed[0];
        if spread == 0.0 {
            0.0
        } else {
            self.noise / spread
        }
    }

    /// Signalqualität 0–100 wie der `Q`-Wert von afskmodem.
    fn quality(&self) -> u8 {
        (100.5 - self.noise_level() * 200.0).clamp(1.0, 100.0) as u8
    }

    /// Stille: angefangene Messung verwerfen, nächster Durchgang misst neu.
    fn end_burst(&mut self) {
        self.clean_bits = 0;
        self.lead_bits = None;
        self.after_frame = false;
    }

    /// Pegelmessung blockweise wie `getadc()` für einen Wert mit interner Rate
    /// (Skala ±32768). Liefert `true`, wenn genug Pegel da ist und der Wert
    /// demoduliert werden soll; danach immer [`BitSync::end_sample`] aufrufen.
    pub(crate) fn gate(&mut self, v: f32) -> bool {
        if self.block_pos == 0 {
            self.adcmax *= 15.0 / 16.0;
            self.noise *= 0.99;
            self.block_min = v;
            self.block_max = v;
        }
        self.block_min = self.block_min.min(v);
        self.block_max = self.block_max.max(v);
        self.pp = self.block_max - self.block_min;
        self.adcmax = self.adcmax.max(self.pp);

        if self.adcmax >= LEVEL_DCD {
            self.gated = false;
            true
        } else {
            if !self.gated {
                // Stille: angefangenen Rahmen verwerfen (`rxp := 0`)
                self.gated = true;
                self.hdlc = HdlcDecoder::new();
                self.fx25 = Fx25Decoder::new();
                self.block_frame = None;
                self.block_tail = false;
                self.end_burst();
            }
            false
        }
    }

    /// Abschluss eines Werts: Blockwechsel und DCD.
    pub(crate) fn end_sample(&mut self) {
        let pp = self.pp;
        self.block_pos += 1;
        if self.block_pos >= self.block_len {
            self.block_pos = 0;
            self.last_block_pp = pp;
        }
        // DCD je Abtastwert wie die Sende-DCD (`dcdclock`) in `getadc()`. Zusätzlich
        // zur abklingenden Spitze muss der laufende oder letzte Block selbst Pegel
        // haben, sonst bliebe DCD nach Signalende in Stille bis zu 2 s an.
        self.dcd = !self.gated
            && self.last_block_pp.max(pp) >= LEVEL_DCD
            && self.noise_level() < SQUELCH_DCD;
        if self.last_block_pp.max(pp) < LEVEL_DCD {
            // Kein Pegel (Stille nach dem Durchgang, Spitze klingt noch ab):
            // nicht als sauberes Signal zählen.
            self.clean_bits = 0;
        }
        if !self.dcd {
            // Durchgang zu Ende (auch bei offener Rauschsperre): der erste
            // Rahmen des nächsten bekommt wieder eine TXDelay.
            self.after_frame = false;
        }
    }

    /// Wie `demod()`: abwechselnd Bitgrenze und Bitmitte; PLL-Nachführung und
    /// Rauschmessung in der Bitmitte. `u` ≥ 0 ist Pegel `false` (bei AFSK:
    /// Frequenz über der Mitte, Space). Liefert in der Bitmitte die Korrektur
    /// des Phasenakkumulators (0 oder ±`pllshift`), an der Bitgrenze `None`.
    pub(crate) fn demod(&mut self, u: f32, out: &mut Vec<RxFrame>) -> Option<i32> {
        let d = u >= 0.0;
        let cbit = self.cbit;
        self.cbit = !self.cbit;
        if !cbit {
            self.plld = d;
            return None;
        }
        self.demod_bit(d, out);
        let mut adjust = 0;
        if d != self.oldd {
            // Wechsel schon an der Bitgrenze gesehen: Takt zu spät, sonst zu früh
            adjust = if d == self.plld {
                self.pllshift
            } else {
                -self.pllshift
            };
            self.oldd = d;
        } else if d != self.plld {
            // Wechsel in der Bitmitte statt an der Grenze: Taktfehler
            self.clean_bits = 0;
        }
        self.clean_bits = self.clean_bits.saturating_add(1);
        let side = usize::from(d);
        self.sqmed[side] += (u - self.sqmed[side]) * SQ_ALPHA;
        self.noise += ((u - self.sqmed[side]).abs() - self.noise) * SQ_ALPHA;
        Some(adjust)
    }

    /// Wie `demodbit()`: Descrambler, dann NRZI-Pegel an den HDLC-Empfänger;
    /// bei Rahmenende Qualität und TXDelay dazu.
    fn demod_bit(&mut self, d: bool, out: &mut Vec<RxFrame>) {
        let level = match self.descrambler.as_mut() {
            Some(s) => {
                // x = y ⊕ y[n−12] ⊕ y[n−17]
                *s = (*s << 1) | u32::from(d);
                (*s & 1 != 0) ^ ((*s & SCRAMB_TAPS).count_ones() & 1 != 0)
            }
            None => d,
        };
        let bit = level == self.level;
        self.level = level;
        let bad = self.hdlc.bad_fcs();
        let frame = self.hdlc.push_data_bit(bit);
        // Im FX.25-Block entscheidet dessen Ende, ob der Rahmen verloren ist.
        if self.dcd && !self.fx25.in_block() && !self.block_tail {
            self.bad_frames += self.hdlc.bad_fcs() - bad;
        }
        if self.hdlc.frame_bits() == 0 {
            self.block_tail = false;
        }
        if let Some(data) = frame {
            if self.fx25.in_block() {
                self.block_frame = Some(data.clone());
            }
            self.deliver(data, out);
        }
        match self.fx25.push(bit) {
            Fx25Event::Nothing => {}
            Fx25Event::Started => {
                self.block_frame = None;
                // Vorlauf bis vor die Kennung
                self.lead_bits = Some(self.clean_bits.saturating_sub(64));
            }
            Fx25Event::Finished(read) => {
                let seen = self.block_frame.take();
                self.block_tail = true;
                match read {
                    Some(data) => {
                        self.fx25_stats.frames += 1;
                        if seen.as_ref() != Some(&data) {
                            self.fx25_stats.rescued += 1;
                            self.deliver(data, out);
                        }
                    }
                    None if seen.is_none() && self.dcd => self.bad_frames += 1,
                    None => {}
                }
            }
        }
        if self.hdlc.frame_bits() == 8 && !self.fx25.in_block() {
            // Erstes Rahmenbyte: Vorlauf bis davor (wie `flags := flagc`,
            // aber ohne das Byte selbst)
            self.lead_bits = Some(self.clean_bits.saturating_sub(8));
        }
    }

    /// Rahmen mit Qualität, Pegel und TXDelay (nur beim ersten im Durchgang) ausgeben.
    fn deliver(&mut self, data: Vec<u8>, out: &mut Vec<RxFrame>) {
        let txdelay_ms = self
            .lead_bits
            .take()
            .filter(|_| !self.after_frame)
            .map(|b| (u64::from(b) * 1000 / u64::from(self.baud)).min(u64::from(u16::MAX)) as u16)
            .filter(|&ms| ms > 0);
        out.push(RxFrame {
            data,
            quality: self.quality(),
            level_dbfs: self.level_dbfs(),
            txdelay_ms,
        });
        self.after_frame = true;
        self.clean_bits = 0;
    }
}
