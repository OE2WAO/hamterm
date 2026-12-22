//! Mic-E: Position, Kurs, Geschwindigkeit und Symbol aus Ziel und Infofeld.
//!
//! Nachbau des Verfahrens aus aprsmap/aprsdecode (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use crate::types::{PosReport, Position, Symbol};
use serde::{Deserialize, Serialize};

const KN_ZU_KMH: f32 = 1.852;

/// Mic-E-Statusmeldung (3 Bits aus den ersten drei Zeichen des Ziels).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MiceMsg {
    OffDuty,
    EnRoute,
    InService,
    Returning,
    Committed,
    Special,
    Priority,
    /// Benutzerdefiniert, Nummer 0..=6
    Custom(u8),
    Emergency,
}

/// Ziffer, Bit und Kennzeichen „benutzerdefiniert“ eines Zielzeichens.
fn dest_char(c: u8) -> Option<(u32, bool, bool)> {
    match c {
        b'0'..=b'9' => Some((u32::from(c - b'0'), false, false)),
        b'A'..=b'J' => Some((u32::from(c - b'A'), true, true)),
        b'K' => Some((0, true, true)),
        b'L' => Some((0, false, false)),
        b'P'..=b'Y' => Some((u32::from(c - b'P'), true, false)),
        b'Z' => Some((0, true, false)),
        _ => None,
    }
}

fn message(bits: [bool; 3], custom: bool) -> MiceMsg {
    let v = (u8::from(bits[0]) << 2) | (u8::from(bits[1]) << 1) | u8::from(bits[2]);
    if custom && v > 0 {
        return MiceMsg::Custom(7 - v);
    }
    match v {
        7 => MiceMsg::OffDuty,
        6 => MiceMsg::EnRoute,
        5 => MiceMsg::InService,
        4 => MiceMsg::Returning,
        3 => MiceMsg::Committed,
        2 => MiceMsg::Special,
        1 => MiceMsg::Priority,
        _ => MiceMsg::Emergency,
    }
}

/// Wert eines Infozeichens (Byte − 28), nur im gültigen Bereich.
fn val(b: u8) -> Option<i32> {
    (28..=127).contains(&b).then(|| i32::from(b) - 28)
}

/// Höhe `xxx}` (Base91, Bezug 10 km unter Meereshöhe) aus dem Kommentar herauslösen.
fn take_altitude(comment: &[u8]) -> (Option<i32>, Vec<u8>) {
    for end in 3..=5usize {
        if comment.get(end) != Some(&b'}') {
            continue;
        }
        let digits = &comment[end - 3..end];
        if digits.iter().all(|b| (33..=123).contains(b)) {
            let n = digits
                .iter()
                .fold(0i32, |a, &b| a * 91 + (i32::from(b) - 33));
            let mut rest = comment[..end - 3].to_vec();
            rest.extend_from_slice(&comment[end + 1..]);
            return (Some(n - 10000), rest);
        }
    }
    (None, comment.to_vec())
}

/// Mic-E-Paket auswerten; `info` beginnt mit dem Datentyp (`` ` `` oder `'`).
pub fn parse(dest: &str, info: &[u8]) -> Option<(PosReport, MiceMsg)> {
    let d = dest.split('-').next().unwrap_or("").as_bytes();
    if d.len() < 6 || info.len() < 9 || !matches!(info[0], b'`' | b'\'' | 0x1c | 0x1d) {
        return None;
    }
    let mut digit = [0u32; 6];
    let mut bit = [false; 6];
    let mut custom = false;
    for i in 0..6 {
        let (v, b, c) = dest_char(*d.get(i)?)?;
        digit[i] = v;
        bit[i] = b;
        if i < 3 && c {
            custom = true;
        }
    }
    let lat_deg = digit[0] * 10 + digit[1];
    let lat_min = digit[2] * 10 + digit[3];
    let lat_hund = digit[4] * 10 + digit[5];
    if lat_deg > 90 || lat_min >= 60 {
        return None;
    }
    let mut lat = f64::from(lat_deg) + (f64::from(lat_min) + f64::from(lat_hund) / 100.0) / 60.0;
    if !bit[3] {
        lat = -lat;
    }

    let mut deg = val(info[1])?;
    if bit[4] {
        deg += 100;
    }
    if (180..=189).contains(&deg) {
        deg -= 80;
    } else if (190..=199).contains(&deg) {
        deg -= 190;
    }
    let mut min = val(info[2])?;
    if min >= 60 {
        min -= 60;
    }
    let hund = val(info[3])?;
    let mut lon = f64::from(deg) + (f64::from(min) + f64::from(hund) / 100.0) / 60.0;
    if bit[5] {
        lon = -lon;
    }

    let sp = val(info[4])?;
    let dc = val(info[5])?;
    let se = val(info[6])?;
    let mut speed = sp * 10 + dc / 10;
    let mut course = (dc % 10) * 100 + se;
    if speed >= 800 {
        speed -= 800;
    }
    if course >= 400 {
        course -= 400;
    }

    // Kenwood-Geräte (TH-D7x/D74/D75, TM-D7x0) setzen `>` oder `]` als Gerätekennzeichen
    let mut rest = &info[9..];
    if matches!(rest.first(), Some(b'>' | b']')) {
        rest = &rest[1..];
    }
    let (altitude_m, comment) = take_altitude(rest);
    let report = PosReport {
        pos: Position { lat, lon },
        symbol: Symbol {
            table: char::from(info[8]),
            code: char::from(info[7]),
        },
        course: (1..=360).contains(&course).then_some(course as u16),
        speed_kmh: Some(speed as f32 * KN_ZU_KMH),
        altitude_m,
        comment: String::from_utf8_lossy(&comment).trim().to_string(),
        messaging: true,
        timestamp: None,
    };
    Some((report, message([bit[0], bit[1], bit[2]], custom)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mice_example() {
        let (r, m) = parse("S32U6T", b"`(_fn\"Oj/").expect("gültig");
        assert!((r.pos.lat - 33.427333).abs() < 1e-5);
        // Ziffer an 5. Stelle des Ziels: kein Längenversatz (nach APRS101 und aprsdecode)
        assert!((r.pos.lon + 12.129).abs() < 1e-3);
        assert_eq!(
            r.symbol,
            Symbol {
                table: '/',
                code: 'j'
            }
        );
        assert!((r.speed_kmh.unwrap() - 37.0).abs() < 0.1);
        assert_eq!(r.course, Some(251));
        assert_eq!(m, MiceMsg::Returning);
        assert!(r.messaging);
    }

    #[test]
    fn mice_longitude_offset() {
        // 5. Zielzeichen "V" (Buchstabe P-Y): Längenversatz +100 Grad
        let (r, _) = parse("S32UVT", b"`(_fn\"Oj/").expect("gültig");
        assert!((r.pos.lon + 112.129).abs() < 1e-3);
    }

    #[test]
    fn mice_altitude() {
        let (r, _) = parse("S32U6T", b"`(_fn\"Oj/\"3r}hello").expect("gültig");
        assert_eq!(r.altitude_m, Some(0));
        assert_eq!(r.comment, "hello");
    }

    #[test]
    fn mice_too_short() {
        assert!(parse("S32U6T", b"`(_fn").is_none());
    }

    /// Infofeld aus Rohwerten (je Byte = Wert + 28) bauen.
    fn info(raw: [u8; 6]) -> Vec<u8> {
        let mut v = vec![b'`'];
        v.extend(raw.iter().map(|b| b + 28));
        v.extend_from_slice(b"j/");
        v
    }

    #[test]
    fn mice_rules_table() {
        // (Ziel, Rohwerte lon_deg, lon_min, lon_hund, sp, dc, se)
        struct Case {
            dest: &'static str,
            raw: [u8; 6],
            msg: MiceMsg,
            lat_sign: f64,
            lon_abs_deg: f64,
            speed_kn: f32,
            course: Option<u16>,
        }
        let cases = [
            // benutzerdefinierte Bits A,0,C = 101 -> Custom(2)
            Case {
                dest: "A0CU6T",
                raw: [12, 7, 0, 0, 0, 0],
                msg: MiceMsg::Custom(2),
                lat_sign: 1.0,
                lon_abs_deg: 12.0 + 7.0 / 60.0,
                speed_kn: 0.0,
                course: None,
            },
            // 4. Zeichen Ziffer -> Süd
            Case {
                dest: "S3256T",
                raw: [12, 7, 0, 0, 0, 0],
                msg: MiceMsg::Returning,
                lat_sign: -1.0,
                lon_abs_deg: 12.0 + 7.0 / 60.0,
                speed_kn: 0.0,
                course: None,
            },
            // Längenversatz +100, dann 180..189 -> -80 (185 -> 105)
            Case {
                dest: "S32UVT",
                raw: [85, 7, 0, 0, 0, 0],
                msg: MiceMsg::Returning,
                lat_sign: 1.0,
                lon_abs_deg: 105.0 + 7.0 / 60.0,
                speed_kn: 0.0,
                course: None,
            },
            // 190..199 -> -190 (195 -> 5); Minuten 67 -> 7
            Case {
                dest: "S32UVT",
                raw: [95, 67, 0, 0, 0, 0],
                msg: MiceMsg::Returning,
                lat_sign: 1.0,
                lon_abs_deg: 5.0 + 7.0 / 60.0,
                speed_kn: 0.0,
                course: None,
            },
            // Geschwindigkeit 820 -> 20 kn, Kurs 501 -> 101
            Case {
                dest: "S32U6T",
                raw: [12, 7, 0, 82, 5, 1],
                msg: MiceMsg::Returning,
                lat_sign: 1.0,
                lon_abs_deg: 12.0 + 7.0 / 60.0,
                speed_kn: 20.0,
                course: Some(101),
            },
        ];
        for c in cases {
            let (r, m) = parse(c.dest, &info(c.raw)).expect(c.dest);
            assert_eq!(m, c.msg, "{} Meldung", c.dest);
            assert!(
                (r.pos.lat.signum() - c.lat_sign).abs() < 1e-9,
                "{} Breite",
                c.dest
            );
            assert!(
                (r.pos.lon + c.lon_abs_deg).abs() < 1e-6,
                "{} Länge {}",
                c.dest,
                r.pos.lon
            );
            assert!((r.speed_kmh.unwrap() - c.speed_kn * KN_ZU_KMH).abs() < 0.01);
            assert_eq!(r.course, c.course, "{} Kurs", c.dest);
        }
    }

    #[test]
    fn mice_kenwood_marker() {
        let mut i = b"`(_fn\"Oj/".to_vec();
        i.extend_from_slice(b">\"3r}hi");
        let (r, _) = parse("S32U6T", &i).expect("gültig");
        assert_eq!(r.altitude_m, Some(0));
        assert_eq!(r.comment, "hi");
        let mut j = b"`(_fn\"Oj/".to_vec();
        j.extend_from_slice(b"]hi");
        assert_eq!(parse("S32U6T", &j).unwrap().0.comment, "hi");
    }

    #[test]
    fn dest_non_ascii_or_short_gives_none() {
        assert!(parse("ÄÖÜ", b"`(_fn\"Oj/").is_none());
        assert!(parse("S3", b"`(_fn\"Oj/").is_none());
        assert!(parse("", b"`(_fn\"Oj/").is_none());
    }
}
