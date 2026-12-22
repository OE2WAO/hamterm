//! HDLC-Rahmenbildung (Flags, Bit-Stuffing, FCS) mit NRZI-Kodierung.

use crate::fx25;
use hamterm_ax25::fcs;

pub(crate) const FLAG: u8 = 0x7E;
/// Kürzester/längster Rahmen vor der FCS (Bytes).
const MIN_LEN: usize = 15;
const MAX_LEN: usize = 330;
/// Obergrenze der gesammelten Bits (Rahmen + FCS + Flag-Rest), sonst Neustart.
const MAX_BITS: usize = (MAX_LEN + 2) * 8 + 16;

/// Baut den gesendeten Bitstrom (NRZI-Pegel, Startzustand `false`).
/// `frame` ohne FCS; die FCS wird angehängt, dann Bit-Stuffing (LSB zuerst),
/// davor `pre_flags` und danach `post_flags` Flags (`0x7E`).
pub fn encode_bits(frame: &[u8], pre_flags: usize, post_flags: usize) -> Vec<bool> {
    encode_stream(&[frame], pre_flags, post_flags, 0)
}

/// Wie [`encode_bits`] für mehrere Rahmen in einem Sendedurchgang: `pre_flags`
/// Flags, Rahmen 1, ein Flag, Rahmen 2, …, `post_flags` Flags. Der NRZI-Pegel
/// läuft über die ganze Übertragung durch (Startzustand `false`).
/// `fx25`: Prüfbyte je Rahmen (16, 32, 64) oder 0; ein Rahmen, der in keinen
/// FX.25-Block passt, geht als normales AX.25 hinaus.
pub fn encode_stream<T: AsRef<[u8]>>(
    frames: &[T],
    pre_flags: usize,
    post_flags: usize,
    fx25: u8,
) -> Vec<bool> {
    let mut raw: Vec<bool> = Vec::new();
    let push_flags = |raw: &mut Vec<bool>, n: usize| {
        for _ in 0..n {
            push_flag(raw);
        }
    };
    push_flags(&mut raw, pre_flags);
    for (n, frame) in frames.iter().enumerate() {
        match fx25::block_bits(frame.as_ref(), usize::from(fx25)) {
            Some(block) => raw.extend(block),
            None => push_stuffed(&mut raw, frame.as_ref()),
        }
        if n + 1 < frames.len() {
            push_flags(&mut raw, 1);
        }
    }
    push_flags(&mut raw, post_flags);

    // NRZI: 0-Bit = Pegelwechsel, 1-Bit = Pegel bleibt
    let mut level = false;
    raw.into_iter()
        .map(|bit| {
            if !bit {
                level = !level;
            }
            level
        })
        .collect()
}

/// Hängt ein Flag an.
pub(crate) fn push_flag(raw: &mut Vec<bool>) {
    raw.extend((0..8).map(|i| FLAG >> i & 1 != 0));
}

/// Hängt `frame` mit FCS und Bit-Stuffing an (LSB zuerst, ohne Flags).
pub(crate) fn push_stuffed(raw: &mut Vec<bool>, frame: &[u8]) {
    let mut data = frame.to_vec();
    fcs::append(&mut data);
    let mut ones = 0;
    for &b in &data {
        for i in 0..8 {
            let bit = b >> i & 1 != 0;
            raw.push(bit);
            if bit {
                ones += 1;
                if ones == 5 {
                    raw.push(false);
                    ones = 0;
                }
            } else {
                ones = 0;
            }
        }
    }
}

/// Bitweiser HDLC-Empfänger (NRZI-Pegel rein, Rahmen ohne FCS raus).
#[derive(Debug, Default)]
pub struct HdlcDecoder {
    prev: bool,
    ones: u32,
    synced: bool,
    bits: Vec<bool>,
    bad_fcs: u64,
}

impl HdlcDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Anzahl verworfener Rahmen mit falscher Prüfsumme.
    pub fn bad_fcs(&self) -> u64 {
        self.bad_fcs
    }

    /// Bits des laufenden Rahmens (ohne Flags); genau 8 heißt: das erste
    /// Rahmenbyte ist eben vollständig.
    pub fn frame_bits(&self) -> usize {
        if self.synced {
            self.bits.len()
        } else {
            0
        }
    }

    /// Nimmt einen NRZI-Pegel; liefert bei Rahmenende einen gültigen Rahmen.
    pub fn push_bit(&mut self, level: bool) -> Option<Vec<u8>> {
        let bit = level == self.prev;
        self.prev = level;
        self.push_data_bit(bit)
    }

    /// Wie [`HdlcDecoder::push_bit`], Bit schon NRZI-dekodiert.
    pub(crate) fn push_data_bit(&mut self, bit: bool) -> Option<Vec<u8>> {
        if bit {
            self.ones += 1;
            if self.ones == 7 {
                // Abbruch: auf das nächste Flag warten
                self.synced = false;
                self.bits.clear();
            } else if self.ones < 7 && self.synced {
                self.bits.push(true);
                if self.bits.len() > MAX_BITS {
                    self.synced = false;
                    self.bits.clear();
                }
            }
            return None;
        }

        let ones = std::mem::take(&mut self.ones);
        match ones {
            6 => {
                // Flag: führende 0 und sechs Einsen liegen am Ende von `bits`
                let frame = if self.synced && self.bits.len() > 7 {
                    let n = self.bits.len() - 7;
                    self.finish(n)
                } else {
                    None
                };
                self.synced = true;
                self.bits.clear();
                frame
            }
            5 => None, // eingefügte Null (Stuffing)
            _ => {
                if self.synced {
                    self.bits.push(false);
                    if self.bits.len() > MAX_BITS {
                        self.synced = false;
                        self.bits.clear();
                    }
                }
                None
            }
        }
    }

    /// Prüft die ersten `n` gesammelten Bits als Rahmen mit FCS.
    fn finish(&mut self, n: usize) -> Option<Vec<u8>> {
        if !n.is_multiple_of(8) {
            return None;
        }
        let bytes: Vec<u8> = self.bits[..n]
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u8, |a, (i, &b)| a | (u8::from(b) << i))
            })
            .collect();
        if bytes.len() < MIN_LEN + 2 || bytes.len() > MAX_LEN + 2 {
            return None;
        }
        match fcs::strip_checked(&bytes) {
            Some(data) => Some(data.to_vec()),
            None => {
                self.bad_fcs += 1;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pseudo(len: usize, seed: u32) -> Vec<u8> {
        let mut s = seed.wrapping_mul(2654435761).wrapping_add(12345);
        (0..len)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 24) as u8
            })
            .collect()
    }

    fn feed(dec: &mut HdlcDecoder, bits: &[bool]) -> Vec<Vec<u8>> {
        bits.iter().filter_map(|&b| dec.push_bit(b)).collect()
    }

    fn nrzi_decode(bits: &[bool]) -> Vec<bool> {
        let mut prev = false;
        bits.iter()
            .map(|&l| {
                let b = l == prev;
                prev = l;
                b
            })
            .collect()
    }

    fn nrzi_encode(bits: &[bool]) -> Vec<bool> {
        let mut lvl = false;
        bits.iter()
            .map(|&b| {
                if !b {
                    lvl = !lvl;
                }
                lvl
            })
            .collect()
    }

    #[test]
    fn roundtrip_all_lengths() {
        for len in 15..=330 {
            let frame = pseudo(len, len as u32);
            let bits = encode_bits(&frame, 4, 2);
            let mut dec = HdlcDecoder::new();
            let got = feed(&mut dec, &bits);
            assert_eq!(got, vec![frame], "Länge {len}");
        }
    }

    #[test]
    fn stuffing_after_five_ones() {
        let bits = nrzi_decode(&encode_bits(&[0xFF; 20], 0, 0));
        let mut run = 0;
        for b in bits {
            run = if b { run + 1 } else { 0 };
            assert!(run < 6, "sechs Einsen im Datenteil");
        }
    }

    #[test]
    fn bad_fcs_rejected() {
        let frame = pseudo(40, 7);
        let mut bits = nrzi_decode(&encode_bits(&frame, 3, 2));
        // Ein Datenbit kippen (hinter den drei Flags), Stuffing ggf. meiden
        let i = 3 * 8 + 20;
        bits[i] = !bits[i];
        let mut dec = HdlcDecoder::new();
        let got = feed(&mut dec, &nrzi_encode(&bits));
        assert!(got.is_empty());
        assert_eq!(dec.bad_fcs(), 1);
    }

    #[test]
    fn abort_resets() {
        let frame = pseudo(30, 3);
        let good = pseudo(25, 9);
        let mut bits = nrzi_decode(&encode_bits(&frame, 2, 0));
        bits.truncate(2 * 8 + 40);
        bits.extend([true; 7]);
        // Alles zusammen neu NRZI-kodieren, damit der Pegel nach dem Abbruch stimmt
        bits.extend(nrzi_decode(&encode_bits(&good, 2, 2)));
        let all = nrzi_encode(&bits);
        let mut dec = HdlcDecoder::new();
        let got = feed(&mut dec, &all);
        assert_eq!(got, vec![good]);
    }

    #[test]
    fn back_to_back_frames_share_flag() {
        let a = pseudo(20, 1);
        let b = pseudo(50, 2);
        let mut bits = nrzi_decode(&encode_bits(&a, 3, 1));
        bits.extend(nrzi_decode(&encode_bits(&b, 0, 3)));
        let mut dec = HdlcDecoder::new();
        let got = feed(&mut dec, &nrzi_encode(&bits));
        assert_eq!(got, vec![a, b]);
    }

    #[test]
    fn stream_single_frame_equals_encode_bits() {
        let f = pseudo(30, 5);
        assert_eq!(
            encode_stream(std::slice::from_ref(&f), 3, 2, 0),
            encode_bits(&f, 3, 2)
        );
    }

    #[test]
    fn stream_keeps_nrzi_level_across_frames() {
        let a = pseudo(20, 1);
        let b = pseudo(50, 2);
        let mut dec = HdlcDecoder::new();
        let got = feed(&mut dec, &encode_stream(&[a.clone(), b.clone()], 4, 2, 0));
        assert_eq!(got, vec![a, b]);
        assert_eq!(dec.bad_fcs(), 0);
    }
}
