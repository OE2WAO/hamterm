//! Positionen aus APRS-Texten: unkomprimiert, komprimiert (Base91), DAO,
//! Kurs/Geschwindigkeit und Höhe.

use crate::types::{Position, Symbol};

const KN_ZU_KMH: f32 = 1.852;
const FUSS_ZU_M: f64 = 0.3048;

/// Ziffer lesen; Leerzeichen (Unschärfe) zählen als 0.
fn digit(b: u8) -> Option<u32> {
    match b {
        b'0'..=b'9' => Some(u32::from(b - b'0')),
        b' ' => Some(0),
        _ => None,
    }
}

fn digits(s: &[u8]) -> Option<u32> {
    s.iter().try_fold(0u32, |a, &b| Some(a * 10 + digit(b)?))
}

/// Grad, Minuten und Hundertstel (`DD`/`DDD`, `MM`, `.hh`) zu Dezimalgrad.
fn grad_min(deg: &[u8], min: &[u8], hund: &[u8]) -> Option<f64> {
    let d = digits(deg)?;
    let m = digits(min)?;
    let h = digits(hund)?;
    if m >= 60 {
        return None;
    }
    Some(f64::from(d) + (f64::from(m) + f64::from(h) / 100.0) / 60.0)
}

/// Unkomprimierte Position `DDMM.mmN/DDDMM.mmEs`; liefert Rest ab Offset.
pub fn parse_uncompressed(s: &[u8]) -> Option<(Position, Symbol, usize)> {
    if s.len() < 19 || s[4] != b'.' || s[14] != b'.' {
        return None;
    }
    let mut lat = grad_min(&s[0..2], &s[2..4], &s[5..7])?;
    let mut lon = grad_min(&s[9..12], &s[12..14], &s[15..17])?;
    match s[7] {
        b'N' => {}
        b'S' => lat = -lat,
        _ => return None,
    }
    match s[17] {
        b'E' => {}
        b'W' => lon = -lon,
        _ => return None,
    }
    if lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    let table = char::from(s[8]);
    if !(table == '/' || table == '\\' || table.is_ascii_uppercase() || table.is_ascii_digit()) {
        return None;
    }
    let code = s[18];
    if !(0x21..=0x7e).contains(&code) {
        return None;
    }
    let sym = Symbol {
        table,
        code: char::from(code),
    };
    Some((Position { lat, lon }, sym, 19))
}

/// Vier Base91-Zeichen als Zahl.
fn base91(s: &[u8]) -> Option<u32> {
    s.iter().try_fold(0u32, |a, &b| {
        if (33..=123).contains(&b) {
            Some(a * 91 + u32::from(b - 33))
        } else {
            None
        }
    })
}

type Komprimiert = (
    Position,
    Symbol,
    Option<u16>,
    Option<f32>,
    Option<i32>,
    usize,
);

/// Komprimierte Position (13 Byte, APRS101 Kap. 9): Tabelle, Breite, Länge,
/// Symbol, `cs`, Typ. Kurs/Geschwindigkeit bzw. Höhe aus `cs`.
pub fn parse_compressed(s: &[u8]) -> Option<Komprimiert> {
    if s.len() < 13 {
        return None;
    }
    let table = match s[0] {
        b'/' => '/',
        b'\\' => '\\',
        b'A'..=b'Z' => char::from(s[0]),
        b'a'..=b'j' => char::from(b'0' + (s[0] - b'a')),
        _ => return None,
    };
    let lat = 90.0 - f64::from(base91(&s[1..5])?) / 380_926.0;
    let lon = -180.0 + f64::from(base91(&s[5..9])?) / 190_463.0;
    if lat.abs() > 90.0 || lon.abs() > 180.0 {
        return None;
    }
    let code = s[9];
    if !(0x21..=0x7e).contains(&code) {
        return None;
    }
    let (mut course, mut speed, mut alt) = (None, None, None);
    let (c, sb, t) = (s[10], s[11], s[12]);
    if c != b' ' && (33..=123).contains(&c) && (33..=123).contains(&sb) && (33..=123).contains(&t) {
        let cv = u32::from(c - 33);
        let sv = u32::from(sb - 33);
        let quelle = ((t - 33) >> 3) & 3;
        if quelle == 2 {
            // GGA: Höhe in Fuß = 1,002^cs
            alt = Some((1.002f64.powi((cv * 91 + sv) as i32) * FUSS_ZU_M).round() as i32);
        } else if cv < 90 {
            course = Some((cv * 4) as u16);
            speed = Some(((1.08f64.powi(sv as i32) - 1.0) as f32) * KN_ZU_KMH);
        }
    }
    Some((
        Position { lat, lon },
        Symbol {
            table,
            code: char::from(code),
        },
        course,
        speed,
        alt,
        13,
    ))
}

/// DAO-Erweiterung (`!Wxy!` Ziffern, `!wxy!` Base91) aus dem Kommentar
/// entfernen und auf die Position anwenden (erhöht die Auflösung).
pub fn apply_dao(pos: Position, comment: &mut String) -> Position {
    let b = comment.as_bytes();
    let mut i = 0;
    while i + 4 < b.len() {
        if b[i] == b'!' && (b[i + 1] == b'W' || b[i + 1] == b'w') {
            // Standardform `!Wxy!` bzw. `!wxy!`
            if i + 4 >= b.len() || b[i + 4] != b'!' {
                i += 1;
                continue;
            }
            let ende = i + 4;
            let basis91 = b[i + 1] == b'w';
            let wert = |c: u8| -> Option<f64> {
                if basis91 {
                    (33..=123)
                        .contains(&c)
                        .then(|| f64::from(c - 33) * 0.01 / 91.0)
                } else {
                    c.is_ascii_digit().then(|| f64::from(c - b'0') * 0.001)
                }
            };
            let dlat = wert(b[i + 2]);
            let dlon = wert(b[i + 3]);
            if let (Some(dlat), Some(dlon)) = (dlat, dlon) {
                let mut p = pos;
                p.lat += dlat / 60.0 * if pos.lat < 0.0 { -1.0 } else { 1.0 };
                p.lon += dlon / 60.0 * if pos.lon < 0.0 { -1.0 } else { 1.0 };
                comment.replace_range(i..=ende, "");
                return p;
            }
        }
        i += 1;
    }
    pos
}

/// `CCC/SSS` am Kommentaranfang (Kurs, Geschwindigkeit in kn) und
/// `/A=nnnnnn` (Höhe in Fuß) auslesen und aus dem Kommentar entfernen.
pub fn course_speed_alt(comment: &mut String) -> (Option<u16>, Option<f32>, Option<i32>) {
    let (mut course, mut speed, mut alt) = (None, None, None);
    let b = comment.as_bytes();
    if b.len() >= 7 && b[3] == b'/' && b[0..3].iter().chain(&b[4..7]).all(u8::is_ascii_digit) {
        let c: u16 = comment[0..3].parse().unwrap_or(0);
        let v: f32 = comment[4..7].parse().unwrap_or(0.0);
        if c <= 360 {
            course = Some(c);
            speed = Some(v * KN_ZU_KMH);
            comment.replace_range(0..7, "");
        }
    }
    if let Some(p) = comment.find("/A=") {
        let b = comment.as_bytes();
        let t = &b[p + 3..];
        let neg = t.first() == Some(&b'-');
        let ziffern = &t[usize::from(neg)..];
        if ziffern.len() >= if neg { 5 } else { 6 }
            && ziffern[..if neg { 5 } else { 6 }]
                .iter()
                .all(u8::is_ascii_digit)
        {
            let n = if neg { 5 } else { 6 };
            let ft: i32 = std::str::from_utf8(&ziffern[..n])
                .unwrap()
                .parse()
                .unwrap_or(0);
            let ft = if neg { -ft } else { ft };
            alt = Some((f64::from(ft) * FUSS_ZU_M).round() as i32);
            comment.replace_range(p..p + 3 + usize::from(neg) + n, "");
        }
    }
    (course, speed, alt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uncompressed_example() {
        let (p, s, rest) = parse_uncompressed(b"4903.50N/07201.75W-").unwrap();
        assert!((p.lat - 49.058333).abs() < 1e-5);
        assert!((p.lon + 72.029166).abs() < 1e-5);
        assert_eq!(
            s,
            Symbol {
                table: '/',
                code: '-'
            }
        );
        assert_eq!(rest, 19);
    }

    #[test]
    fn uncompressed_ambiguity_spaces() {
        let (p, _, _) = parse_uncompressed(b"4903.  N/07201.  W-").unwrap();
        assert!((p.lat - 49.05).abs() < 1e-9);
    }

    #[test]
    fn compressed_example() {
        let (p, s, c, v, a, rest) = parse_compressed(b"/5L!!<*e7>7P[").unwrap();
        assert!((p.lat - 49.5).abs() < 1e-4);
        assert!((p.lon + 72.75).abs() < 1e-4);
        assert_eq!(
            s,
            Symbol {
                table: '/',
                code: '>'
            }
        );
        assert_eq!(c, Some(88));
        assert!((v.unwrap() - 67.0).abs() < 0.5);
        assert_eq!(a, None);
        assert_eq!(rest, 13);
    }

    #[test]
    fn compressed_altitude() {
        // Typ-Byte mit GGA-Quelle (Bits 4-3 = 10): cs ist die Höhe
        let (_, _, c, v, a, _) = parse_compressed(b"/5L!!<*e7>S]Q").unwrap();
        assert_eq!((c, v), (None, None));
        // cs = 50*91+60 = 4610; 1,002^4610 ft = 10003,6 ft = 3049 m
        assert_eq!(a, Some(3049));
    }

    #[test]
    fn dao_applied() {
        let pos = Position {
            lat: 49.058333,
            lon: -72.029166,
        };
        let mut k = String::from("!W50!hello");
        let p = apply_dao(pos, &mut k);
        assert!((p.lat - 49.058417).abs() < 1e-6);
        assert_eq!(k, "hello");
    }

    #[test]
    fn dao_full_form_and_base91() {
        let pos = Position {
            lat: 49.0,
            lon: -72.0,
        };
        let mut k = String::from("x!W55!y");
        let p = apply_dao(pos, &mut k);
        assert!((p.lat - (49.0 + 0.005 / 60.0)).abs() < 1e-9);
        assert!((p.lon - (-72.0 - 0.005 / 60.0)).abs() < 1e-9);
        assert_eq!(k, "xy");
        let mut k = String::from("!w{{!");
        let p = apply_dao(pos, &mut k);
        let d = 0.01 * 90.0 / 91.0 / 60.0;
        assert!((p.lat - (49.0 + d)).abs() < 1e-9);
        assert!((p.lon - (-72.0 - d)).abs() < 1e-9);
        assert_eq!(k, "");
        // Kurzform `!W5!` ist keine DAO-Angabe und bleibt unberührt
        let mut k = String::from("!W5!hello");
        assert_eq!(apply_dao(pos, &mut k), pos);
        assert_eq!(k, "!W5!hello");
    }

    #[test]
    fn course_speed_alt_parsed() {
        let mut k = String::from("088/036/A=001234 x");
        let (c, v, a) = course_speed_alt(&mut k);
        assert_eq!(c, Some(88));
        assert!((v.unwrap() - 66.7).abs() < 0.1);
        assert_eq!(a, Some(376));
        assert_eq!(k, " x");
    }

    #[test]
    fn rejects_out_of_range_and_bad_minutes() {
        assert!(parse_uncompressed(b"9100.00N/07201.75W-").is_none());
        assert!(parse_uncompressed(b"4903.50N/18100.00E-").is_none());
        assert!(parse_uncompressed(b"4760.00N/07201.75W-").is_none());
        assert!(parse_uncompressed(b"4903.50N/07260.00W-").is_none());
    }
}
