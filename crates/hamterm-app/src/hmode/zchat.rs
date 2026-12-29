//! Chat-Kompression im hamterm-Modus (Version 2), Codec „hzc1“ (`hzc`):
//! LZ77 über ein Fenster aus Wörterbuch + Verbindungsverlauf (32 KB) mit
//! festen Huffman-Tabellen, die beide Seiten beim Start aus dem Wörterbuch
//! ableiten. Kontext über die ganze Verbindung: spätere Nachrichten
//! verweisen auf Wendungen aus dem Wörterbuch und aus früheren Nachrichten.
//!
//! Beide Seiten beginnen mit `DICT_V1` als Verlauf. Nach `RESET_AFTER` Byte
//! Klartext (bzw. nach einer roh gesendeten Nachricht) wird neu vorgeladen
//! (Verlauf = nur Wörterbuch); der Block trägt dann `FLAG_RESET`. Dasselbe
//! geschieht beim ersten Block und alle `REFRESH_AFTER_MS`, damit später
//! dazugekommene Stationen bald mitlesen können (`ChatZ::set_time`).
//! Nutzdaten eines Blocks: `[flag] ++ bitstrom`.

use super::frame::MAX_PAYLOAD;
use super::hzc;

/// Version des Wörterbuchs (wird in der Modus-Absprache genannt).
pub const DICT_VERSION: u8 = 1;
/// Wörterbuch v1: eingefroren, darf sich nie mehr ändern (`dict_v1_is_frozen`).
pub const DICT_V1: &[u8] = include_bytes!("dict/v1.txt");
/// Klartext-Byte seit dem letzten Vorladen, ab denen neu vorgeladen wird.
pub const RESET_AFTER: usize = 16 * 1024;
/// Zeit seit dem letzten Vorladen, ab der die nächste Nachricht neu vorlädt.
pub const REFRESH_AFTER_MS: u64 = 15 * 60 * 1000;
/// Flag-Bit im ersten Nutzbyte: vor diesem Block neu vorladen.
pub const FLAG_RESET: u8 = 0x01;

/// Höchstlänge Klartext je Block (Schutz beim Entpacken; `pack` liefert für
/// Längeres `Raw`). Echte Blöcke tragen höchstens `MAX_PAYLOAD` Byte.
const MAX_TEXT: usize = 4 * MAX_PAYLOAD;

/// Ergebnis von [`ChatZ::pack`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Packed {
    /// Nicht kürzer geworden: roh senden. Der nächste gepackte Block lädt neu vor.
    Raw,
    /// Nutzdaten inkl. Flag-Byte vorn.
    Z(Vec<u8>),
}

/// Sende-Seite: Verlauf mit Suchindex je Verbindung.
pub struct ChatZ {
    m: hzc::Matcher,
    /// Klartext-Byte seit dem letzten Vorladen.
    since: usize,
    /// Nach `Raw` muss der nächste Block neu vorladen.
    need_reset: bool,
    /// Uhrzeit laut `set_time` und Zeitpunkt des letzten Vorladens.
    now: u64,
    loaded_at: Option<u64>,
}

impl Default for ChatZ {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatZ {
    pub fn new() -> ChatZ {
        ChatZ {
            m: hzc::Matcher::fresh_from(&hzc::model().dict),
            since: 0,
            need_reset: false,
            now: 0,
            loaded_at: None,
        }
    }

    /// Vor einer Nachricht: aktuelle Zeit in Millisekunden. Beim ersten Mal
    /// und nach `REFRESH_AFTER_MS` lädt der nächste Block neu vor.
    pub fn set_time(&mut self, now: u64) {
        self.now = now;
        if self
            .loaded_at
            .is_none_or(|t| now.saturating_sub(t) >= REFRESH_AFTER_MS)
        {
            self.need_reset = true;
        }
    }

    /// Verlauf zurück auf das Wörterbuch.
    fn preload(&mut self) {
        self.m.reset_to(&hzc::model().dict);
        self.since = 0;
        self.loaded_at = Some(self.now);
    }

    /// Packt eine Nachricht (bzw. ein Stück ≤ 250 Byte).
    pub fn pack(&mut self, text: &[u8]) -> Packed {
        if text.is_empty() || text.len() > MAX_TEXT {
            // Nichts angehängt; trotzdem wie jedes `Raw` behandeln.
            self.need_reset = true;
            return Packed::Raw;
        }
        let mut flag = 0u8;
        if self.need_reset || self.since + text.len() > RESET_AFTER {
            self.preload();
            self.need_reset = false;
            flag |= FLAG_RESET;
        }
        self.since += text.len();
        let data = hzc::encode(&mut self.m, text);
        if 1 + data.len() >= text.len() {
            // Die Gegenseite sieht diesen Block nie: Verläufe laufen auseinander.
            self.need_reset = true;
            return Packed::Raw;
        }
        let mut out = Vec::with_capacity(1 + data.len());
        out.push(flag);
        out.extend_from_slice(&data);
        Packed::Z(out)
    }
}

/// Empfangs-Seite: Verlauf je Verbindung.
pub struct ChatUnz {
    buf: Vec<u8>,
    /// Nach einem Fehler: Verlauf passt nicht mehr zum Sender (der hat den
    /// Block in seinen Verlauf genommen). Bis zu einem Block mit
    /// `FLAG_RESET` wird alles abgelehnt, statt falschen Text zu liefern.
    desync: bool,
}

impl Default for ChatUnz {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatUnz {
    pub fn new() -> ChatUnz {
        let mut buf = Vec::with_capacity(DICT_V1.len() + RESET_AFTER);
        buf.extend_from_slice(DICT_V1);
        ChatUnz { buf, desync: false }
    }

    /// Sperrt den Empfang wie nach einem Fehler: Nur ein Block mit
    /// `FLAG_RESET` wird wieder entpackt (etwa wenn Daten fehlen oder doppelt
    /// sein können, z. B. nach einem Neuaufbau des Links).
    pub fn lock(&mut self) {
        self.desync = true;
    }

    /// Entpackt einen Block (Flag-Byte + Bitstrom). Jeder Fehler sperrt den
    /// Empfang, bis ein Block mit `FLAG_RESET` kommt.
    pub fn unpack(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let r = self.unpack_inner(payload);
        if r.is_err() {
            self.desync = true;
        }
        r
    }

    /// Entpackt probeweise mit dem aktuellen Verlauf, ohne ihn zu ändern
    /// (Block mit falschem Prüfzeichen, Protokoll 9.5). Gesperrt nimmt auch
    /// die Probe nur Blöcke mit `FLAG_RESET` an.
    pub fn probe(&self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut copy = ChatUnz {
            buf: self.buf.clone(),
            desync: self.desync,
        };
        copy.unpack_inner(payload)
    }

    /// Verlauf nach einer Zählerlücke gesperrt (9.5)?
    pub fn is_locked(&self) -> bool {
        self.desync
    }

    fn unpack_inner(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let (&flag, data) = payload.split_first().ok_or("Chat-Block ohne Flag-Byte")?;
        if flag & !FLAG_RESET != 0 {
            return Err(format!("Chat-Block: unbekannte Flags {flag:#04x}"));
        }
        if flag & FLAG_RESET != 0 {
            self.buf.truncate(DICT_V1.len());
            self.desync = false;
        } else if self.desync {
            return Err("Chat-Block: Verlauf nach Fehler nicht synchron".into());
        }
        hzc::decode(&mut self.buf, data, MAX_TEXT, DICT_V1.len() + RESET_AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::huffman;
    use sha2::{Digest, Sha256};

    /// SHA-256 über die Codelängen (Literal/Länge, Abstand) der Tabellen v1.
    const TABLES_V1_SHA256: &str =
        "615b7795b8194a2d6aa2141b8a3835fe05e680aa6b29cbb3766712a7a9180120";
    const SAMPLES: &str = include_str!("dict/samples.txt");
    /// SHA-256 von `DICT_V1`: Wörterbuch v1 ist eingefroren.
    const DICT_V1_SHA256: &str = "af191f2f25857d72e46997742b52a5b5d177f0bc1685c9ac37f3cbd293138be4";

    /// Nachrichten aus `samples.txt`, je Zeile mit CR wie vom Terminal gesendet.
    fn messages() -> Vec<Vec<u8>> {
        SAMPLES
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut m = l.as_bytes().to_vec();
                m.push(b'\r');
                m
            })
            .collect()
    }

    /// Byte auf der Strecke wie im //COMP-Pfad der Engine.
    fn comp_bytes(msg: &[u8]) -> usize {
        msg.chunks(255).map(|p| huffman::compress(p).len()).sum()
    }

    /// Packt und entpackt; liefert die gesendete Nutzlast-Länge.
    fn send(z: &mut ChatZ, u: &mut ChatUnz, msg: &[u8]) -> usize {
        match z.pack(msg) {
            Packed::Raw => msg.len(),
            Packed::Z(p) => {
                assert_eq!(u.unpack(&p).unwrap(), msg);
                p.len()
            }
        }
    }

    #[test]
    fn roundtrip_stream() {
        let msgs = messages();
        assert!(msgs.len() >= 40);
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        for m in &msgs {
            assert!((10..=201).contains(&m.len()), "Länge {}", m.len());
            send(&mut z, &mut u, m);
        }
    }

    #[test]
    fn beats_comp() {
        let msgs = messages();
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        let plain: usize = msgs.iter().map(Vec::len).sum();
        let zsum: usize = msgs.iter().map(|m| send(&mut z, &mut u, m)).sum();
        let csum: usize = msgs.iter().map(|m| comp_bytes(m)).sum();
        println!("Klartext {plain}, Z {zsum}, //COMP {csum}");
        assert!(zsum * 100 <= csum * 60, "Z {zsum} > 60 % von //COMP {csum}");

        let msg = b"Lagemeldung: Strom in Sektor 3 ausgefallen";
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        let zn = send(&mut z, &mut u, msg);
        let cn = comp_bytes(msg);
        println!("Einzelnachricht {}: Z {zn}, //COMP {cn}", msg.len());
        assert!(zn < cn, "Z {zn} nicht kleiner als //COMP {cn}");
    }

    #[test]
    fn incompressible_goes_raw_and_resyncs() {
        use rand::{RngCore, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(5);
        let mut noise = [0u8; 120];
        rng.fill_bytes(&mut noise);
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        send(&mut z, &mut u, b"Hallo, wie geht es dir heute?\r");
        assert_eq!(z.pack(&noise), Packed::Raw);
        let msg = b"Danke, alles gut hier, 73!\r";
        let Packed::Z(p) = z.pack(msg) else {
            panic!("nach Raw muss gepackt werden")
        };
        assert_eq!(p[0], FLAG_RESET);
        assert_eq!(u.unpack(&p).unwrap(), msg);
        // Weiter ohne Neuvorladen.
        let Packed::Z(p) = z.pack(b"Bis morgen, 73\r") else {
            panic!("gepackt erwartet")
        };
        assert_eq!(p[0], 0);
        assert_eq!(u.unpack(&p).unwrap(), b"Bis morgen, 73\r");
    }

    #[test]
    fn reset_after_16k() {
        let msgs = messages();
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        let mut total = 0usize;
        let mut resets = 0;
        let mut i = 0;
        while total <= RESET_AFTER + 2000 {
            let m = &msgs[i % msgs.len()];
            i += 1;
            let before = z.since;
            match z.pack(m) {
                Packed::Raw => {}
                Packed::Z(p) => {
                    if before + m.len() > RESET_AFTER {
                        assert_eq!(p[0], FLAG_RESET, "nach {total} Byte");
                    }
                    if p[0] == FLAG_RESET {
                        resets += 1;
                    }
                    assert_eq!(u.unpack(&p).unwrap(), m.as_slice());
                }
            }
            total += m.len();
        }
        assert!(resets >= 1);
    }

    #[test]
    fn roundtrip_with_reset_in_middle() {
        use rand::{RngCore, SeedableRng};
        let msgs = messages();
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        let mid = msgs.len() / 2;
        for (i, m) in msgs.iter().enumerate() {
            if i == mid {
                let mut noise = [0u8; 200];
                rand::rngs::StdRng::seed_from_u64(9).fill_bytes(&mut noise);
                assert_eq!(z.pack(&noise), Packed::Raw);
                let Packed::Z(p) = z.pack(m) else {
                    panic!("gepackt erwartet")
                };
                assert_eq!(p[0], FLAG_RESET);
                assert_eq!(u.unpack(&p).unwrap(), m.as_slice());
                continue;
            }
            send(&mut z, &mut u, m);
        }
    }

    #[test]
    fn decoder_rejects_garbage() {
        use rand::{Rng, SeedableRng};
        let mut rng = rand::rngs::StdRng::seed_from_u64(77);
        let mut u = ChatUnz::new();
        let mut ok = 0;
        for _ in 0..10_000 {
            let n = rng.gen_range(0..=260);
            let mut p: Vec<u8> = (0..n).map(|_| rng.gen()).collect();
            if let Some(f) = p.first_mut() {
                // Meist gültige Flags, damit der Dekoder selbst geprüft wird.
                if rng.gen_bool(0.9) {
                    *f &= FLAG_RESET;
                }
            }
            if let Ok(out) = u.unpack(&p) {
                assert!(out.len() <= MAX_TEXT);
                ok += 1;
            }
        }
        // Verlauf nie über die Grenze gewachsen.
        assert!(u.buf.len() <= DICT_V1.len() + RESET_AFTER);
        println!("Zufallsblöcke angenommen: {ok} von 10000");
        // Danach funktioniert der Empfang mit Neuvorladen wieder.
        let mut z = ChatZ::new();
        z.need_reset = true;
        let Packed::Z(p) = z.pack(b"Hallo, alles klar bei dir?\r") else {
            panic!("gepackt erwartet")
        };
        assert_eq!(u.unpack(&p).unwrap(), b"Hallo, alles klar bei dir?\r");
    }

    #[test]
    fn tables_are_frozen() {
        let t0 = std::time::Instant::now();
        let t = &hzc::model().tables;
        println!(
            "Tabellen abgeleitet in {} ms (falls erster Zugriff)",
            t0.elapsed().as_millis()
        );
        let mut h = Sha256::new();
        h.update(&t.lit.lens);
        h.update(&t.dist.lens);
        let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, TABLES_V1_SHA256);
    }

    /// Die Protokollbeschreibung listet die Codelängen vollständig
    /// (Offenlegung: eine fremde Umsetzung braucht keinen Code von hamterm).
    #[test]
    fn doc_lists_frozen_code_lengths() {
        let t = &hzc::model().tables;
        let rows = |lens: &[u8]| -> String {
            lens.chunks(16)
                .map(|c| {
                    c.iter()
                        .map(|l| l.to_string())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        let block = format!(
            "Literal/Länge (Symbole 0..280, je Zeile 16):\n{}\n\nAbstand (Symbole 0..29):\n{}",
            rows(&t.lit.lens),
            rows(&t.dist.lens)
        );
        let doc_path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/protokolle/hamterm.md"
        );
        let doc = std::fs::read_to_string(doc_path)
            .unwrap()
            .replace("\r\n", "\n");
        if std::env::var_os("HAMTERM_PRINT_TABLES").is_some() {
            println!("{block}");
        }
        assert!(
            doc.contains(&block),
            "Tabelle fehlt oder weicht ab:\n{block}"
        );
    }

    #[test]
    fn after_error_only_reset_block_is_accepted() {
        let (mut z, mut u) = (ChatZ::new(), ChatUnz::new());
        send(&mut z, &mut u, b"Hallo Franz, wie geht es dir heute?\r");
        // Block B geht unterwegs kaputt: der Sender hat ihn in seinen Verlauf genommen.
        let Packed::Z(mut b) = z.pack(b"Lagemeldung: Strom im Ortsteil Nord ausgefallen.\r") else {
            panic!("gepackt erwartet")
        };
        b.truncate(b.len() / 2);
        assert!(u.unpack(&b).is_err());
        // Block C ohne Neuvorladen: muss abgelehnt werden, nicht falschen Text liefern.
        let Packed::Z(c) = z.pack(b"Wasserversorgung im Ortsteil Nord ebenfalls ausgefallen.\r")
        else {
            panic!("gepackt erwartet")
        };
        assert_eq!(c[0], 0);
        assert!(u.unpack(&c).is_err());
        // Erst ein Block mit FLAG_RESET hebt die Sperre auf.
        z.need_reset = true;
        let Packed::Z(d) = z.pack(b"Bitte Lage bestaetigen.\r") else {
            panic!("gepackt erwartet")
        };
        assert_eq!(d[0], FLAG_RESET);
        assert_eq!(u.unpack(&d).unwrap(), b"Bitte Lage bestaetigen.\r");
        send(&mut z, &mut u, b"Danke, verstanden.\r");
    }

    #[test]
    fn locked_accepts_only_reset_block() {
        let mut z = ChatZ::new();
        let mut u = ChatUnz::new();
        let msgs = messages();
        let Packed::Z(a) = z.pack(&msgs[0]) else {
            panic!("nicht gepackt")
        };
        let Packed::Z(b) = z.pack(&msgs[1]) else {
            panic!("nicht gepackt")
        };
        assert_eq!(u.unpack(&a).unwrap(), msgs[0]);
        u.lock();
        assert!(u.unpack(&b).is_err(), "gesperrt: ohne RESET abgelehnt");
        // Nach Raw lädt der nächste Block neu vor und wird angenommen.
        assert_eq!(z.pack(&[]), Packed::Raw);
        let Packed::Z(c) = z.pack(&msgs[2]) else {
            panic!("nicht gepackt")
        };
        assert_eq!(c[0] & FLAG_RESET, FLAG_RESET);
        assert_eq!(u.unpack(&c).unwrap(), msgs[2]);
    }

    #[test]
    fn probe_leaves_history_unchanged() {
        let mut z = ChatZ::new();
        let mut u = ChatUnz::new();
        let msgs = messages();
        let Packed::Z(a) = z.pack(&msgs[0]) else {
            panic!("nicht gepackt")
        };
        let Packed::Z(b) = z.pack(&msgs[1]) else {
            panic!("nicht gepackt")
        };
        // Probe liefert den Text, nimmt ihn aber nicht in den Verlauf.
        assert_eq!(u.probe(&a).unwrap(), msgs[0]);
        assert_eq!(u.probe(&a).unwrap(), msgs[0]);
        assert_eq!(u.unpack(&a).unwrap(), msgs[0]);
        assert_eq!(u.unpack(&b).unwrap(), msgs[1]);
        // Gesperrt: Probe ohne RESET abgelehnt, Sperre bleibt.
        u.lock();
        assert!(u.is_locked());
        assert!(u.probe(&b).is_err());
        assert!(u.is_locked());
        assert!(u.probe(&[0x80]).is_err());
    }

    #[test]
    fn unknown_flag_is_error() {
        let mut u = ChatUnz::new();
        assert!(u.unpack(&[0x02, 0x03, 0x00]).is_err());
        assert!(u.unpack(&[0x80]).is_err());
        assert!(u.unpack(&[]).is_err());
    }

    #[test]
    fn dict_size_limit() {
        assert!(DICT_V1.len() <= 32 * 1024 && DICT_V1.len() >= 20 * 1024);
        assert!(std::str::from_utf8(DICT_V1).is_ok());
        assert!(!DICT_V1.contains(&b'\n'), "Zeilenende CR");
    }

    #[test]
    fn dict_v1_is_frozen() {
        let hex: String = Sha256::digest(DICT_V1)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, DICT_V1_SHA256);
    }
}
