//! YAPP-/YAPP-C-Codec (WA7MBL, OpenBCM-kompatibel): Paket-Layouts,
//! Prüfsumme und Strom-Parser. Reiner Codec ohne I/O; Protokollwerte siehe
//! `docs/protokolle/yapp.md`.

pub const SI: [u8; 2] = [5, 1];
pub const RR: [u8; 2] = [6, 1];
pub const RF: [u8; 2] = [6, 2];
pub const AF: [u8; 2] = [6, 3];
pub const AT: [u8; 2] = [6, 4];
pub const CA: [u8; 2] = [6, 5];
pub const RT: [u8; 2] = [6, 6];
pub const EF: [u8; 2] = [3, 1];
pub const ET: [u8; 2] = [4, 1];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Packet {
    Si,
    Rr,
    Rf,
    Rt,
    Af,
    At,
    Ca,
    Ef,
    Et,
    /// `size`/`datetime` sind `None`, wenn nicht lesbar; Name als Latin-1.
    Hd {
        name: String,
        size: Option<u64>,
        datetime: Option<u32>,
    },
    /// `chk_ok` ist `None` bei einem Parser ohne YAPP-C.
    Dt {
        data: Vec<u8>,
        chk_ok: Option<bool>,
    },
    Nr(String),
    Cn(String),
    Re {
        offset: u64,
        yappc: bool,
    },
    /// Server-Modus (`05 02`/`10`): erkannt und übersprungen.
    Ri(Vec<u8>),
    Tx(Vec<u8>),
    /// Unbekannter Quittungscode `06 xx` (xx nicht 01..06): kein Abbruch,
    /// die Automaten ignorieren ihn.
    Unknown([u8; 2]),
}

/// Summe aller Datenbytes modulo 256.
pub fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

fn latin1(s: &str) -> Vec<u8> {
    s.chars()
        .map(|c| if (c as u32) < 256 { c as u8 } else { b'_' })
        .collect()
}

fn from_latin1(b: &[u8]) -> String {
    b.iter().map(|&c| c as char).collect()
}

/// Paket mit Typbyte und 1-Byte-Länge; Nutzlast höchstens 255 Bytes.
fn with_len(typ: u8, payload: &[u8]) -> Vec<u8> {
    debug_assert!(payload.len() <= 255);
    let payload = &payload[..payload.len().min(255)];
    let mut v = Vec::with_capacity(payload.len() + 2);
    v.push(typ);
    v.push(payload.len() as u8);
    v.extend_from_slice(payload);
    v
}

/// HD; mit `dos` als YAPP-C-Header (8 Hex mit führenden Nullen).
pub fn build_hd(name: &str, size: u64, dos: Option<u32>) -> Vec<u8> {
    let mut p = latin1(name);
    p.push(0);
    p.extend_from_slice(size.to_string().as_bytes());
    p.push(0);
    if let Some(d) = dos {
        p.extend_from_slice(format!("{d:08X}").as_bytes());
        p.push(0);
    }
    with_len(1, &p)
}

/// DT mit 1..=256 Bytes (256 wird als Länge 0 gesendet); `chk` hängt die
/// YAPP-C-Prüfsumme an. Leere oder zu lange Blöcke sind ein Programmfehler
/// (Länge 0 hieße 256 Bytes).
pub fn build_dt(data: &[u8], chk: bool) -> Vec<u8> {
    assert!(
        (1..=256).contains(&data.len()),
        "DT-Block mit {} Bytes",
        data.len()
    );
    let mut v = Vec::with_capacity(data.len() + 3);
    v.push(2);
    v.push(if data.len() == 256 {
        0
    } else {
        data.len() as u8
    });
    v.extend_from_slice(data);
    if chk {
        v.push(checksum(data));
    }
    v
}

pub fn build_re(offset: u64, yappc: bool) -> Vec<u8> {
    let mut p = vec![b'R', 0];
    p.extend_from_slice(offset.to_string().as_bytes());
    p.push(0);
    if yappc {
        p.extend_from_slice(&[b'C', 0]);
    }
    with_len(0x15, &p)
}

fn reason(typ: u8, r: &str) -> Vec<u8> {
    let mut b = latin1(r);
    b.truncate(255);
    with_len(typ, &b)
}

pub fn build_nr(r: &str) -> Vec<u8> {
    reason(0x15, r)
}

pub fn build_cn(r: &str) -> Vec<u8> {
    reason(0x18, r)
}

/// DOS-Zeit-Feld (Datum+Zeit als Hex), tolerant: trimmt (LinPac sendet
/// führende Leerzeichen statt Nullen), 1..=8 Hexziffern.
pub fn parse_dos_field(s: &str) -> Option<u32> {
    let t = s.trim();
    if t.is_empty() || t.len() > 8 {
        return None;
    }
    u32::from_str_radix(t, 16).ok()
}

/// Strom-Parser: liefert Paket für Paket aus beliebig zerstückelten Bytes.
#[derive(Default)]
pub struct StreamParser {
    buf: Vec<u8>,
    yappc: bool,
}

impl StreamParser {
    /// YAPP-C: DT-Pakete tragen ein Prüfsummenbyte.
    pub fn set_yappc(&mut self, on: bool) {
        self.yappc = on;
    }

    /// Gesamtlänge des Pakets im Puffer: `Some(n)`, sobald bekannt;
    /// `Some(0)` = unbekanntes Typbyte (Resync), `None` = mehr Bytes nötig.
    fn needed(&self) -> Option<usize> {
        let b = &self.buf;
        let b0 = *b.first()?;
        match b0 {
            3 | 4 | 6 => Some(2),
            5 => match b.get(1)? {
                1 => Some(2),
                _ => Some(3 + usize::from(*b.get(2)?)),
            },
            1 | 0x10 | 0x15 | 0x18 => Some(2 + usize::from(*b.get(1)?)),
            2 => {
                let len = usize::from(*b.get(1)?);
                let len = if len == 0 { 256 } else { len };
                Some(2 + len + usize::from(self.yappc))
            }
            _ => Some(0),
        }
    }

    /// Nimmt Bytes aus `data`, bis ein Paket vollständig ist. Liefert die
    /// verbrauchten Bytes und ggf. das Paket. Ein unbekanntes erstes Byte
    /// wird verworfen (1 Byte verbraucht, kein Paket).
    pub fn feed_one(&mut self, data: &[u8]) -> (usize, Option<Packet>) {
        for (i, &byte) in data.iter().enumerate() {
            self.buf.push(byte);
            match self.needed() {
                Some(0) => {
                    self.buf.clear();
                    return (i + 1, None);
                }
                Some(n) if self.buf.len() >= n => {
                    let raw = std::mem::take(&mut self.buf);
                    return (i + 1, Some(self.decode(&raw)));
                }
                _ => {}
            }
        }
        (data.len(), None)
    }

    fn decode(&self, raw: &[u8]) -> Packet {
        match raw[0] {
            3 => Packet::Ef,
            4 => Packet::Et,
            6 => match raw[1] {
                1 => Packet::Rr,
                2 => Packet::Rf,
                3 => Packet::Af,
                4 => Packet::At,
                5 => Packet::Ca,
                6 => Packet::Rt,
                b => Packet::Unknown([6, b]),
            },
            5 if raw[1] == 1 => Packet::Si,
            5 => Packet::Ri(raw[3..].to_vec()),
            0x10 => Packet::Tx(raw[2..].to_vec()),
            1 => decode_hd(&raw[2..]),
            2 => {
                let end = raw.len() - usize::from(self.yappc);
                let data = raw[2..end].to_vec();
                let chk_ok = self.yappc.then(|| raw[end] == checksum(&data));
                Packet::Dt { data, chk_ok }
            }
            0x15 => decode_nr_re(&raw[2..]),
            _ => Packet::Cn(from_latin1(&raw[2..])),
        }
    }
}

fn decode_hd(p: &[u8]) -> Packet {
    let mut fields = p.split(|&b| b == 0);
    let name = from_latin1(fields.next().unwrap_or_default());
    let size = fields
        .next()
        .and_then(|f| from_latin1(f).trim().parse::<u64>().ok());
    let datetime = fields
        .next()
        .filter(|f| f.len() == 8)
        .and_then(|f| parse_dos_field(&from_latin1(f)));
    Packet::Hd {
        name,
        size,
        datetime,
    }
}

fn decode_nr_re(p: &[u8]) -> Packet {
    if p.len() > 3 && p[0] == b'R' && p[1] == 0 {
        if let Some(end) = p[2..].iter().position(|&b| b == 0) {
            let digits = from_latin1(&p[2..2 + end]);
            if let Ok(offset) = digits.trim().parse::<u64>() {
                let yappc = p[2 + end + 1..].starts_with(&[b'C', 0]);
                return Packet::Re { offset, yappc };
            }
        }
    }
    Packet::Nr(from_latin1(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transfer::autobin::from_dos_time;

    fn parse_all(p: &mut StreamParser, mut data: &[u8], step: usize) -> Vec<Packet> {
        let mut out = Vec::new();
        while !data.is_empty() {
            let chunk = &data[..data.len().min(step)];
            let (n, pkt) = p.feed_one(chunk);
            data = &data[n..];
            out.extend(pkt);
        }
        out
    }

    const HD_PLAIN: [u8; 10] = [1, 8, 0x41, 0x2E, 0x54, 0x58, 0x54, 0, 0x33, 0];

    fn hd_yappc() -> Vec<u8> {
        build_hd("A.TXT", 3, Some(0x5A6E_645C))
    }

    #[test]
    fn vektoren_bauen() {
        assert_eq!(SI, [5, 1]);
        assert_eq!(build_hd("A.TXT", 3, None), HD_PLAIN);
        assert_eq!(
            hd_yappc(),
            [
                1, 0x11, 0x41, 0x2E, 0x54, 0x58, 0x54, 0, 0x33, 0, 0x35, 0x41, 0x36, 0x45, 0x36,
                0x34, 0x35, 0x43, 0
            ]
        );
        assert_eq!(build_dt(b"Hi\n", false), [2, 3, 0x48, 0x69, 0x0A]);
        assert_eq!(build_dt(b"Hi\n", true), [2, 3, 0x48, 0x69, 0x0A, 0xBB]);
        let z = build_dt(&[0; 256], true);
        assert_eq!(&z[..2], [2, 0]);
        assert_eq!(z.len(), 2 + 256 + 1);
        assert!(z[2..].iter().all(|&b| b == 0));
        assert_eq!(&build_dt(&[7; 255], false)[..2], [2, 0xFF]);
        assert_eq!(
            build_re(100, false),
            [0x15, 6, 0x52, 0, 0x31, 0x30, 0x30, 0]
        );
        assert_eq!(
            build_re(100, true),
            [0x15, 8, 0x52, 0, 0x31, 0x30, 0x30, 0, 0x43, 0]
        );
        assert_eq!(
            build_cn("Bad Checksum"),
            [0x18, 0x0C, 0x42, 0x61, 0x64, 0x20, 0x43, 0x68, 0x65, 0x63, 0x6B, 0x73, 0x75, 0x6D]
        );
        assert_eq!(build_nr("Bad"), [0x15, 3, 0x42, 0x61, 0x64]);
    }

    #[test]
    fn grund_wird_gekuerzt_und_latin1() {
        let long = "x".repeat(300);
        assert_eq!(build_cn(&long).len(), 2 + 255);
        assert_eq!(build_nr("ä€"), [0x15, 2, 0xE4, b'_']);
        assert_eq!(&build_hd("ä€.t", 1, None)[2..6], [0xE4, b'_', b'.', b't']);
    }

    #[test]
    fn pruefsumme() {
        assert_eq!(checksum(&[1; 256]), 0);
        assert_eq!(checksum(b"Hi\n"), 0xBB);
    }

    #[test]
    fn dos_feld() {
        assert_eq!(parse_dos_field("5A6E645C"), Some(0x5A6E_645C));
        assert_eq!(parse_dos_field(" A6E645C"), Some(0x0A6E_645C));
        assert_eq!(parse_dos_field("zz"), None);
        assert_eq!(parse_dos_field(""), None);
        assert_eq!(parse_dos_field("123456789"), None);
        let t = from_dos_time(0x5A6E_645C).unwrap();
        assert_eq!(t.to_string(), "2025-03-14 12:34:56");
    }

    #[test]
    fn ablauf_5_1_bytweise() {
        let stream = [&HD_PLAIN[..], &build_dt(b"Hi\n", false), &EF[..], &ET[..]].concat();
        let mut p = StreamParser::default();
        assert_eq!(
            parse_all(&mut p, &stream, 1),
            vec![
                Packet::Hd {
                    name: "A.TXT".into(),
                    size: Some(3),
                    datetime: None
                },
                Packet::Dt {
                    data: b"Hi\n".to_vec(),
                    chk_ok: None
                },
                Packet::Ef,
                Packet::Et
            ]
        );
    }

    #[test]
    fn ablauf_5_2_yappc_und_teilungen() {
        let stream = [
            hd_yappc(),
            build_dt(b"Hi\n", true),
            EF.to_vec(),
            ET.to_vec(),
        ]
        .concat();
        let expect = vec![
            Packet::Hd {
                name: "A.TXT".into(),
                size: Some(3),
                datetime: Some(0x5A6E_645C),
            },
            Packet::Dt {
                data: b"Hi\n".to_vec(),
                chk_ok: Some(true),
            },
            Packet::Ef,
            Packet::Et,
        ];
        for step in 1..=stream.len() {
            let mut p = StreamParser::default();
            p.set_yappc(true);
            assert_eq!(parse_all(&mut p, &stream, step), expect, "step {step}");
        }
        for cut in 0..=stream.len() {
            let mut p = StreamParser::default();
            p.set_yappc(true);
            let mut v = parse_all(&mut p, &stream[..cut], 1000);
            v.extend(parse_all(&mut p, &stream[cut..], 1000));
            assert_eq!(v, expect, "cut {cut}");
        }
    }

    #[test]
    fn falsche_pruefsumme() {
        let mut dt = build_dt(b"Hi\n", true);
        *dt.last_mut().unwrap() ^= 1;
        let mut p = StreamParser::default();
        p.set_yappc(true);
        assert_eq!(
            parse_all(&mut p, &dt, 1),
            vec![Packet::Dt {
                data: b"Hi\n".to_vec(),
                chk_ok: Some(false)
            }]
        );
    }

    #[test]
    fn resume_und_nr() {
        let mut p = StreamParser::default();
        let v = parse_all(
            &mut p,
            &[build_re(100, false), build_re(100, true), build_nr("Bad")].concat(),
            1,
        );
        assert_eq!(
            v,
            vec![
                Packet::Re {
                    offset: 100,
                    yappc: false
                },
                Packet::Re {
                    offset: 100,
                    yappc: true
                },
                Packet::Nr("Bad".into())
            ]
        );
    }

    #[test]
    fn muellbyte_wird_verworfen() {
        let mut p = StreamParser::default();
        assert_eq!(p.feed_one(&[0xFF, 6, 1]), (1, None));
        assert_eq!(p.feed_one(&[6, 1]), (2, Some(Packet::Rr)));
    }

    #[test]
    fn dt_laenge_null_ist_256() {
        let stream = build_dt(&[9; 256], true);
        let mut p = StreamParser::default();
        p.set_yappc(true);
        assert_eq!(
            parse_all(&mut p, &stream, 7),
            vec![Packet::Dt {
                data: vec![9; 256],
                chk_ok: Some(true)
            }]
        );
        let mut p = StreamParser::default();
        assert_eq!(p.feed_one(&stream[..200]), (200, None));
    }

    #[test]
    fn server_modus_pakete() {
        let mut p = StreamParser::default();
        let v = parse_all(
            &mut p,
            &[5, 2, 3, 0x41, 0x42, 0x43, 0x10, 2, b'h', b'i', 6, 1],
            1,
        );
        assert_eq!(
            v,
            vec![
                Packet::Ri(b"ABC".to_vec()),
                Packet::Tx(b"hi".to_vec()),
                Packet::Rr
            ]
        );
    }

    #[test]
    fn hd_datum_ohne_acht_hex_ist_none() {
        let mut raw = vec![1, 0, b'A', 0, b'3', 0, b'A', b'B', b'C', 0];
        raw[1] = (raw.len() - 2) as u8;
        let mut p = StreamParser::default();
        assert_eq!(
            parse_all(&mut p, &raw, 3),
            vec![Packet::Hd {
                name: "A".into(),
                size: Some(3),
                datetime: None
            }]
        );
    }

    #[test]
    fn unbekannte_quittung_ist_kein_abbruch() {
        let mut p = StreamParser::default();
        let v = parse_all(&mut p, &[6, 0, 6, 7, 6, 0xFF, 6, 5], 1);
        assert_eq!(
            v,
            vec![
                Packet::Unknown([6, 0]),
                Packet::Unknown([6, 7]),
                Packet::Unknown([6, 0xFF]),
                Packet::Ca
            ]
        );
    }

    #[test]
    #[should_panic]
    fn dt_ohne_daten_ist_unmoeglich() {
        build_dt(&[], false);
    }

    #[test]
    #[should_panic]
    fn dt_ueber_256_ist_unmoeglich() {
        build_dt(&[0; 257], true);
    }

    #[test]
    fn re_mit_unlesbarer_zahl_ist_nr() {
        let raw = [0x15, 6, b'R', 0, b'x', b'1', b'0', 0];
        let mut p = StreamParser::default();
        assert_eq!(
            parse_all(&mut p, &raw, 1),
            vec![Packet::Nr("R\u{0}x10\u{0}".into())]
        );
    }

    #[test]
    fn hd_mit_nicht_ascii_namen() {
        let mut raw = vec![1, 0, 0xE4, b'r', 0xDF, b'.', 0xFF, 0, b'7', 0];
        raw[1] = (raw.len() - 2) as u8;
        let mut p = StreamParser::default();
        assert_eq!(
            parse_all(&mut p, &raw, 2),
            vec![Packet::Hd {
                name: "är\u{DF}.\u{FF}".into(),
                size: Some(7),
                datetime: None
            }]
        );
    }

    #[test]
    fn hd_datum_mit_leerzeichen() {
        let mut p = StreamParser::default();
        let mut raw = vec![1, 0];
        raw.extend_from_slice(b"A\x003\x00 A6E645C\x00");
        raw[1] = (raw.len() - 2) as u8;
        assert_eq!(
            parse_all(&mut p, &raw, 100),
            vec![Packet::Hd {
                name: "A".into(),
                size: Some(3),
                datetime: Some(0x0A6E_645C)
            }]
        );
    }
}
