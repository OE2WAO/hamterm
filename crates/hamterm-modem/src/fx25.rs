//! FX.25: Fehlerkorrektur (Reed-Solomon) um einen normalen AX.25-Rahmen.
//! Aufbau einer Sendung: 64-Bit-Kennung, Datenblock (Flag, gestopfter Rahmen
//! mit FCS, Flag, Rest im Flag-Muster), Prüfbyte. Wer FX.25 nicht kennt,
//! überliest Kennung und Prüfbyte und liest den Rahmen im Datenblock.
//!
//! Kennwerte nach Dire Wolf (`fx25_init.c`, John Langner WB2OSZ, GPL-2.0-or-later);
//! die Spezifikation der Stensat Group (2006) war nicht zugänglich.

use crate::hdlc::{self, HdlcDecoder};
use crate::rs;

/// Höchstens so viele falsche Bit in der Kennung.
const TAG_TOLERANCE: u32 = 8;
const TAG_BYTES: usize = 8;

/// Ein Blockformat: Kennung (niedrigstes Bit zuerst gesendet), Daten- und Prüfbyte.
struct Format {
    tag: u64,
    data: usize,
    check: usize,
}

const fn fmt(tag: u64, data: usize, check: usize) -> Format {
    Format { tag, data, check }
}

/// Kennungen 01 bis 0B; je Prüfbyte-Zahl aufsteigend nach Größe.
const FORMATS: [Format; 11] = [
    fmt(0x8F05_6EB4_3696_60EE, 32, 16),
    fmt(0xC7DC_0508_F3D9_B09E, 64, 16),
    fmt(0x26FF_60A6_00CC_8FDE, 128, 16),
    fmt(0xB74D_B7DF_8A53_2F3E, 239, 16),
    fmt(0xDBF8_69BD_2DBB_1776, 32, 32),
    fmt(0x1EB7_B9CD_BC09_C00E, 64, 32),
    fmt(0xFF94_DC63_4F1C_FF4E, 128, 32),
    fmt(0x6E26_0B1A_C583_5FAE, 223, 32),
    fmt(0x4A4A_BEC4_A724_B796, 64, 64),
    fmt(0xAB69_DB6A_5431_88D6, 128, 64),
    fmt(0x3ADB_0C13_DEAE_2836, 191, 64),
];

/// Kleinstes Format mit `check` Prüfbyte für `bits` Bit Nutzlast.
fn pick(bits: usize, check: usize) -> Option<&'static Format> {
    FORMATS
        .iter()
        .find(|f| f.check == check && f.data * 8 >= bits)
}

/// Bit der Sendung (vor NRZI) für `frame` (ohne FCS) mit `check` Prüfbyte;
/// `None`, wenn der Rahmen in keinen Block passt oder `check` unbekannt ist.
pub(crate) fn block_bits(frame: &[u8], check: usize) -> Option<Vec<bool>> {
    let mut bits = Vec::new();
    hdlc::push_flag(&mut bits);
    hdlc::push_stuffed(&mut bits, frame);
    hdlc::push_flag(&mut bits);
    let format = pick(bits.len(), check)?;
    // Auffüllen: das Flag-Muster läuft Bit für Bit weiter
    let mut k = 0;
    while bits.len() < format.data * 8 {
        bits.push(hdlc::FLAG >> (k % 8) & 1 != 0);
        k += 1;
    }
    let data = to_bytes(&bits);
    let check = rs::encode(&data, format.check);
    Some(
        format
            .tag
            .to_le_bytes()
            .iter()
            .chain(&data)
            .chain(&check)
            .flat_map(|&b| (0..8).map(move |i| b >> i & 1 != 0))
            .collect(),
    )
}

/// Länge der Sendung von `frame` in Bit samt einem Flag danach, wie sie
/// [`crate::hdlc::encode_stream`] erzeugt (FX.25 oder normales AX.25).
pub fn air_bits(frame: &[u8], check: u8) -> usize {
    let mut bits = Vec::new();
    hdlc::push_stuffed(&mut bits, frame);
    match pick(bits.len() + 16, usize::from(check)) {
        Some(f) => (TAG_BYTES + f.data + f.check + 1) * 8,
        None => bits.len() + 8,
    }
}

fn to_bytes(bits: &[bool]) -> Vec<u8> {
    bits.chunks(8)
        .map(|c| {
            c.iter()
                .enumerate()
                .fold(0, |a, (i, &b)| a | (u8::from(b) << i))
        })
        .collect()
}

/// Was der Empfänger nach einem Bit meldet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Fx25Event {
    Nothing,
    /// Kennung erkannt: ab jetzt läuft ein Block.
    Started,
    /// Block zu Ende: der Rahmen (ohne FCS), wenn er lesbar war.
    Finished(Option<Vec<u8>>),
}

/// Bitweiser FX.25-Empfänger (Bit nach NRZI).
#[derive(Default)]
pub(crate) struct Fx25Decoder {
    window: u64,
    block: Option<(&'static Format, Vec<bool>)>,
}

impl Fx25Decoder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Zwischen Kennung und letztem Prüfbyte.
    pub(crate) fn in_block(&self) -> bool {
        self.block.is_some()
    }

    pub(crate) fn push(&mut self, bit: bool) -> Fx25Event {
        let Some((format, bits)) = &mut self.block else {
            self.window = self.window >> 1 | u64::from(bit) << 63;
            let Some(format) = FORMATS
                .iter()
                .find(|f| (f.tag ^ self.window).count_ones() <= TAG_TOLERANCE)
            else {
                return Fx25Event::Nothing;
            };
            self.block = Some((format, Vec::with_capacity((format.data + format.check) * 8)));
            return Fx25Event::Started;
        };
        bits.push(bit);
        if bits.len() < (format.data + format.check) * 8 {
            return Fx25Event::Nothing;
        }
        let frame = read_block(to_bytes(bits), format);
        self.block = None;
        self.window = 0;
        Fx25Event::Finished(frame)
    }
}

fn read_block(mut block: Vec<u8>, format: &Format) -> Option<Vec<u8>> {
    rs::decode(&mut block, format.check)?;
    let mut hdlc = HdlcDecoder::new();
    block[..format.data]
        .iter()
        .flat_map(|&b| (0..8).map(move |i| b >> i & 1 != 0))
        .find_map(|bit| hdlc.push_data_bit(bit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modem::{new_modem, Fx25Stats, ModemMode, ModemParams, RxFrame};
    use crate::testutil::{add_noise, count_ok, noise_sigma_bw, signal_power, Rng};

    fn frame(len: usize, seed: u64) -> Vec<u8> {
        let mut rng = Rng::new(seed);
        (0..len).map(|_| rng.next_u64() as u8).collect()
    }

    /// Ergebnis des (einen) Blocks in `bits`.
    fn read(bits: &[bool]) -> Option<Vec<u8>> {
        let mut d = Fx25Decoder::new();
        let mut got = bits.iter().filter_map(|&b| match d.push(b) {
            Fx25Event::Finished(f) => Some(f),
            _ => None,
        });
        let first = got.next().expect("kein Block erkannt");
        assert!(got.next().is_none(), "mehr als ein Block");
        first
    }

    /// Jedes Format: Länge der Sendung, Rundlauf, und mit der höchsten Zahl
    /// korrigierbarer Byte.
    #[test]
    fn all_formats_roundtrip() {
        for f in &FORMATS {
            // Knapp unter der Blockgröße, damit gerade dieses Format passt
            let fr = frame(f.data * 7 / 8 - 4, f.data as u64);
            let bits = block_bits(&fr, f.check).unwrap();
            assert_eq!(bits.len(), (8 + f.data + f.check) * 8);
            assert_eq!(bits.len() + 8, air_bits(&fr, f.check as u8));
            assert_eq!(read(&bits), Some(fr.clone()));
            let mut hurt = bits.clone();
            let step = (f.data + f.check) / (f.check / 2);
            for e in 0..f.check / 2 {
                for i in 0..8 {
                    let at = (8 + e * step) * 8 + i;
                    hurt[at] = !hurt[at];
                }
            }
            assert_eq!(read(&hurt), Some(fr), "({}, {})", f.data, f.check);
        }
    }

    #[test]
    fn tag_with_eight_wrong_bits_is_found_nine_not() {
        let fr = frame(20, 7);
        let mut bits = block_bits(&fr, 16).unwrap();
        for i in 0..8 {
            bits[i * 7] = !bits[i * 7];
        }
        assert_eq!(read(&bits), Some(fr));
        bits[60] = !bits[60];
        let mut d = Fx25Decoder::new();
        assert!(bits.iter().all(|&b| d.push(b) == Fx25Event::Nothing));
    }

    /// Verschiedene Kennungen liegen so weit auseinander, dass 8 falsche Bit
    /// nie zur falschen führen.
    #[test]
    fn tags_are_far_apart() {
        for (i, a) in FORMATS.iter().enumerate() {
            for b in &FORMATS[..i] {
                assert!((a.tag ^ b.tag).count_ones() > 2 * TAG_TOLERANCE);
            }
        }
    }

    #[test]
    fn oversized_frame_and_unknown_check_give_none() {
        assert!(block_bits(&frame(256 + 16, 1), 16).is_none());
        assert!(block_bits(&frame(20, 1), 0).is_none());
        assert!(block_bits(&frame(20, 1), 20).is_none());
    }

    /// Grenzen im Formular (`FX25_PACLEN`): Info-Feld mit Kopf und einem
    /// Digipeater passt noch in einen Block.
    #[test]
    fn recommended_paclen_fits() {
        for (check, paclen) in [(16, 200), (32, 180), (64, 150)] {
            for seed in 0..200 {
                let fr = frame(paclen + 16 + 7, seed);
                assert!(block_bits(&fr, check).is_some(), "{check}/{paclen}/{seed}");
            }
        }
    }

    const AFSK1200: ModemParams = ModemParams::AFSK1200;
    const FSK9600: ModemParams = ModemParams {
        mode: ModemMode::Fsk { scrambler: true },
        baud: 9600,
    };
    const RATE: u32 = 48_000;

    /// Je Rahmen ein Durchgang, dazwischen 100 ms Stille.
    fn signal(p: ModemParams, check: u8, frames: &[Vec<u8>]) -> Vec<f32> {
        let (mut tx, _) = new_modem(p, RATE, 0.5);
        tx.set_fx25(check);
        let gap = vec![0.0f32; RATE as usize / 10];
        let mut s = gap.clone();
        for f in frames {
            s.extend(tx.modulate(std::slice::from_ref(f), 100, 10));
            s.extend(&gap);
        }
        s
    }

    fn receive(p: ModemParams, s: &[f32]) -> (Vec<RxFrame>, Fx25Stats, u64) {
        let (_, mut rx) = new_modem(p, RATE, 0.5);
        let mut out = Vec::new();
        rx.process(s, &mut out);
        (out, rx.fx25_stats(), rx.bad_frames())
    }

    fn frames(n: usize) -> Vec<Vec<u8>> {
        (0..n)
            .map(|i| frame(16 + i * 37 % 170, i as u64 + 90))
            .collect()
    }

    /// Ungestört: jeder Rahmen genau einmal, nichts „gerettet“, die Prüfbyte
    /// gelten nicht als gestörte Rahmen, TXDelay ohne die Kennung.
    #[test]
    fn clean_signal_once_each_without_false_errors() {
        for p in [AFSK1200, FSK9600] {
            for check in [16, 32, 64] {
                let fr = frames(30);
                let (got, stats, bad) = receive(p, &signal(p, check, &fr));
                let data: Vec<_> = got.iter().map(|f| f.data.clone()).collect();
                assert_eq!(data, fr, "{p:?} {check}");
                assert_eq!(
                    (stats.frames, stats.rescued, bad),
                    (30, 0, 0),
                    "{p:?} {check}"
                );
                for f in &got {
                    let ms = f.txdelay_ms.expect("TXDelay fehlt");
                    assert!((80..=110).contains(&ms), "{p:?} {check}: {ms} ms");
                }
            }
        }
    }

    /// Mehrere Rahmen in einem Durchgang, gemischt mit einem zu langen, der
    /// als normales AX.25 hinausgeht.
    #[test]
    fn burst_with_an_oversized_frame() {
        let fr = vec![frame(30, 1), frame(272, 2), frame(100, 3), frame(17, 4)];
        for p in [AFSK1200, FSK9600] {
            let (mut tx, _) = new_modem(p, RATE, 0.5);
            tx.set_fx25(16);
            let mut s = vec![0.0f32; 4800];
            s.extend(tx.modulate(&fr, 100, 10));
            s.extend([0.0f32; 4800]);
            let (got, stats, bad) = receive(p, &s);
            let data: Vec<_> = got.iter().map(|f| f.data.clone()).collect();
            assert_eq!(data, fr);
            assert_eq!((stats.frames, stats.rescued, bad), (3, 0, 0));
            assert!(got[1..].iter().all(|f| f.txdelay_ms.is_none()));
        }
    }

    /// Kurze Störung mitten im Rahmen: normales AX.25 verliert ihn, FX.25 nicht.
    #[test]
    fn short_dropout_is_repaired() {
        for p in [AFSK1200, FSK9600] {
            let fr = frames(20);
            let hit = |mut s: Vec<f32>| {
                // Je Durchgang 4 Byte lang Stille, 30 Byte nach dem Vorlauf
                let mut i = 0;
                let per_byte = (RATE / p.baud * 8) as usize;
                while i < s.len() {
                    if s[i] == 0.0 {
                        i += 1;
                        continue;
                    }
                    let start = i + RATE as usize / 10 + 30 * per_byte;
                    let end = (start + 4 * per_byte).min(s.len());
                    if start < end {
                        s[start..end].fill(0.001);
                    }
                    // bis zur nächsten Pause (über 50 ms Stille)
                    while i < s.len() && s[i..(i + 2400).min(s.len())].iter().any(|v| *v != 0.0) {
                        i += 1;
                    }
                }
                s
            };
            let fr: Vec<_> = fr.into_iter().filter(|f| f.len() > 40).collect();
            let (plain, _, _) = receive(p, &hit(signal(p, 0, &fr)));
            let (got, stats, _) = receive(p, &hit(signal(p, 32, &fr)));
            assert_eq!(plain.len(), 0, "{p:?}: Störung wirkt nicht");
            let data: Vec<_> = got.iter().map(|f| f.data.clone()).collect();
            assert_eq!(data, fr, "{p:?}");
            assert_eq!(stats.rescued as usize, fr.len());
        }
    }

    /// Angekommene Rahmen von 60 (je 120 Byte) bei `snr` dB in der Bandbreite der Baudrate.
    fn received_in_noise(p: ModemParams, snr: f64, check: u8) -> usize {
        let fr: Vec<_> = (0..60).map(|i| frame(120, i + 300)).collect();
        let mut s = signal(p, check, &fr);
        let sg = noise_sigma_bw(RATE, signal_power(&s), snr, f64::from(p.baud));
        add_noise(&mut s, sg, 5);
        let (got, _, _) = receive(p, &s);
        let ok = count_ok(&fr, &got);
        assert_eq!(ok, got.len(), "falscher oder doppelter Rahmen");
        ok
    }

    /// An der Empfangsgrenze kommen mit FX.25 deutlich mehr Rahmen an.
    #[test]
    fn noise_near_the_limit() {
        for (p, snr) in [(AFSK1200, 10.0), (FSK9600, 8.5)] {
            let (plain, fec) = (received_in_noise(p, snr, 0), received_in_noise(p, snr, 32));
            assert!(plain <= 20 && fec >= 50, "{p:?}: ohne {plain}, mit {fec}");
        }
    }

    /// Messreihe für die Dokumentation: `cargo test -p hamterm-modem -- --ignored --nocapture noise_curve`
    #[test]
    #[ignore = "Messreihe, dauert"]
    fn noise_curve() {
        for p in [AFSK1200, FSK9600] {
            for half_db in 10..=28 {
                let snr = f64::from(half_db) / 2.0;
                let n = [0, 16, 32, 64].map(|c| received_in_noise(p, snr, c));
                println!("{} Bd {snr:4.1} dB: aus/16/32/64 = {n:?}", p.baud);
            }
        }
    }

    /// Zerstörter Block: ein verlorener Rahmen zählt einmal.
    #[test]
    fn unreadable_block_counts_once() {
        let fr = vec![frame(100, 8)];
        let mut s = signal(AFSK1200, 16, &fr);
        // Ab 20 Byte nach dem Vorlauf 60 Byte lang das Vorzeichen zufällig
        let start = 4800 + 4800 + 20 * 320;
        let mut rng = Rng::new(4);
        for c in s[start..start + 60 * 320].chunks_mut(40) {
            if rng.next_u64() & 1 != 0 {
                c.iter_mut().for_each(|v| *v = -*v);
            }
        }
        let (got, stats, bad) = receive(AFSK1200, &s);
        assert_eq!((got.len(), stats.frames), (0, 0));
        assert_eq!(bad, 1);
    }

    /// Ein reiner HDLC-Empfänger (Station ohne FX.25) liest die Rahmen mit.
    #[test]
    fn plain_receiver_reads_along() {
        let fr = frames(40);
        for check in [16, 32, 64] {
            let mut rx = HdlcDecoder::new();
            let got: Vec<_> = hdlc::encode_stream(&fr, 20, 3, check)
                .into_iter()
                .filter_map(|l| rx.push_bit(l))
                .collect();
            assert_eq!(got, fr);
        }
    }
}
