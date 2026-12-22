//! //COMP: Huffman-Kompression je I-Frame, bitgenau wie TNT/LinPac
//! (`encstathuf`/`decstathuf` in LinPac `src/comp.cc`).
//!
//! Frame-Aufbau: Byte 0 = Anzahl unkomprimierter Bytes − 1, danach die
//! Huffman-Bits (MSB zuerst, letztes Byte mit 0 aufgefüllt). Würde das
//! Ergebnis nicht kürzer, steht in Byte 0 `255` und danach folgen die Rohdaten.

use super::huffman_tables::{DECODE, ENCODE};

/// Kennung „nicht gepackt, Rohdaten folgen“ in Byte 0.
const RAW: u8 = 255;

/// Packt höchstens 255 Bytes zu einem //COMP-Frame (mit Längenbyte bzw.
/// `255` + Rohdaten). Leere oder zu lange Eingaben sind ein Aufruffehler
/// (`debug_assert`); im Release werden sie ungepackt als `255` + Rohdaten
/// geliefert, nie mit Panik.
pub fn compress(data: &[u8]) -> Vec<u8> {
    debug_assert!(
        (1..=255).contains(&data.len()),
        "//COMP: 1..=255 Bytes je Frame, nicht {}",
        data.len()
    );
    if data.is_empty() || data.len() > 255 {
        return raw_frame(data);
    }
    let src_len = data.len();
    let mut out = Vec::with_capacity(src_len + 1);
    out.push((src_len - 1) as u8);
    let mut cur: u8 = 0;
    let mut bit8 = 0u32;
    let mut done = 0usize; // vollständige Nutzbytes (ohne Längenbyte)
    for &b in data {
        let (code, len) = ENCODE[b as usize];
        for bit16 in 0..u32::from(len) {
            if code & (0x8000 >> bit16) != 0 {
                cur |= 0x80 >> bit8;
            }
            bit8 += 1;
            if bit8 > 7 {
                out.push(cur);
                done += 1;
                cur = 0;
                // Wie LinPac: sobald die gepackten Bytes die Eingabe erreichen,
                // lohnt sich das Packen nicht.
                if done >= src_len {
                    return raw_frame(data);
                }
                bit8 = 0;
            }
        }
    }
    if bit8 != 0 {
        out.push(cur);
    }
    out
}

fn raw_frame(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 1);
    out.push(RAW);
    out.extend_from_slice(data);
    out
}

/// Entpackt einen //COMP-Frame, so wie er von der Leitung kommt.
/// `None` heißt: kein gültig komprimierter Frame (zu kurz, Bits reichen
/// nicht, oder nach dem letzten Zeichen bleiben ganze Bytes übrig) – der
/// Aufrufer übernimmt den Frame dann unverändert (wie LinPac).
pub fn decompress(frame: &[u8]) -> Option<Vec<u8>> {
    let (&first, payload) = frame.split_first()?;
    if payload.is_empty() {
        return None;
    }
    if first == RAW {
        return Some(payload.to_vec());
    }
    let want = usize::from(first) + 1;
    let mut out = Vec::with_capacity(want);
    let mut node = 0usize;
    for (i, &byte) in payload.iter().enumerate() {
        let mut mask = 0x80u8;
        while mask != 0 {
            let (n0, n1) = DECODE[node];
            node = usize::from(if byte & mask != 0 { n1 } else { n0 });
            let (value, leaf) = DECODE[node];
            if leaf == 0 {
                out.push(value as u8);
                if out.len() == want {
                    // Fertig: nur noch Füllbits dieses Bytes erlaubt.
                    return (i + 1 == payload.len()).then_some(out);
                }
                node = 0;
            }
            mask >>= 1;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn pruefwerte_wie_linpac() {
        let faelle: [(&[u8], &str); 5] = [
            (b"Hallo Welt\r", "0a01a14b6e2045efa0"),
            (b"//COMP 0\r", "08326670f357f11f40"),
            (b"a", "00a0"),
            (&[0x00, 0x01, 0xff], "ff0001ff"),
            (
                b"de OE2WAO: Test der Kompression mit etwas laengerem Text.\r",
                "3972c3c93d20383c0f1b52ee72e631b6c11c52935b1ac6ee5da94962d1456b8acc6d3efb77a0",
            ),
        ];
        for (ein, erwartet) in faelle {
            let frame = compress(ein);
            assert_eq!(hex(&frame), erwartet, "packen {ein:?}");
            assert_eq!(
                decompress(&frame).as_deref(),
                Some(ein),
                "entpacken {ein:?}"
            );
        }
    }

    #[test]
    fn rundreise_zufaellige_laengen() {
        let mut rng = StdRng::seed_from_u64(0x4841_4d54);
        let text = b"de OE2WAO Mike, 73 und gute Verbindung! Mailbox OE2XZR-8 >\r";
        for runde in 0..2000 {
            let len = rng.gen_range(1..=255usize);
            let daten: Vec<u8> = if runde % 2 == 0 {
                (0..len).map(|_| rng.gen()).collect()
            } else {
                (0..len)
                    .map(|_| text[rng.gen_range(0..text.len())])
                    .collect()
            };
            let frame = compress(&daten);
            assert!(frame.len() <= daten.len() + 1, "zu lang bei {len}");
            assert_eq!(decompress(&frame), Some(daten), "Runde {runde}");
        }
    }

    #[test]
    fn text_wird_wirklich_kleiner() {
        let daten = b"Dies ist ein ganz gewoehnlicher Text, der sich gut packen laesst.\r";
        let frame = compress(daten);
        assert_ne!(frame[0], 255);
        assert!(frame.len() < daten.len());
    }

    #[test]
    fn muell_ergibt_none_ohne_panik() {
        assert_eq!(decompress(&[]), None);
        assert_eq!(decompress(&[3]), None);
        assert_eq!(decompress(&[255]), None);
        assert_eq!(decompress(&[5, 0xff]), None);
        // Ganze Bytes übrig nach dem letzten Zeichen.
        let mut frame = compress(b"Hallo Welt\r");
        frame.push(0);
        assert_eq!(decompress(&frame), None);
        // Bits reichen nicht.
        let frame = compress(b"Hallo Welt\r");
        assert_eq!(decompress(&frame[..frame.len() - 1]), None);
        // Beliebiger Müll darf nie zur Panik führen.
        let mut rng = StdRng::seed_from_u64(7);
        for _ in 0..5000 {
            let len = rng.gen_range(0..=40usize);
            let f: Vec<u8> = (0..len).map(|_| rng.gen()).collect();
            let _ = decompress(&f);
        }
    }

    #[test]
    fn rohframe_wird_ausgepackt() {
        assert_eq!(decompress(&[255, 1, 2, 3]), Some(vec![1, 2, 3]));
    }
}
