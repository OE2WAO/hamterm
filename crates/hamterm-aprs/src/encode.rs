//! Kodieren von APRS-Infofeldern (Position, Nachricht, Quittung).
//!
//! Der Text ist reines ASCII; andere Zeichen werden durch `?` ersetzt.

use crate::types::{Position, Symbol};

pub(crate) const MAX_MESSAGE_LEN: usize = 67;

/// Nur druckbares ASCII: deutsche Umlaute und ß umgeschrieben (ü → ue),
/// alles andere außerhalb von ASCII wird zu `?`.
pub(crate) fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'Ä' => out.push_str("Ae"),
            'Ö' => out.push_str("Oe"),
            'Ü' => out.push_str("Ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// Wandelt Grad in (Grad, Minuten mit 2 Nachkommastellen als Hundertstel), Übertrag bei 60,00.
fn deg_min(value: f64) -> (u32, u32) {
    let abs = value.abs();
    let mut deg = abs.floor() as u32;
    let mut hundredths = ((abs - f64::from(deg)) * 6000.0).round() as u32;
    if hundredths >= 6000 {
        deg += 1;
        hundredths = 0;
    }
    (deg, hundredths)
}

/// Positionsbericht mit Nachrichtenfähigkeit: `=DDMM.mmN/DDDMM.mmE<code><comment>`.
/// Breite wird auf -90..90, Länge auf -180..180 begrenzt; NaN gilt als 0.
pub fn position(pos: Position, symbol: Symbol, comment: &str) -> String {
    let clamp = |v: f64, lim: f64| if v.is_nan() { 0.0 } else { v.clamp(-lim, lim) };
    let pos = Position {
        lat: clamp(pos.lat, 90.0),
        lon: clamp(pos.lon, 180.0),
    };
    let (lat_d, lat_h) = deg_min(pos.lat);
    let (lon_d, lon_h) = deg_min(pos.lon);
    let ns = if pos.lat < 0.0 { 'S' } else { 'N' };
    let ew = if pos.lon < 0.0 { 'W' } else { 'E' };
    format!(
        "={:02}{:02}.{:02}{}{}{:03}{:02}.{:02}{}{}{}",
        lat_d,
        lat_h / 100,
        lat_h % 100,
        ns,
        symbol.table,
        lon_d,
        lon_h / 100,
        lon_h % 100,
        ew,
        symbol.code,
        ascii(comment)
    )
}

/// Position als Text einer Nachricht: `DDMM.mmN/DDDMM.mmE`.
pub fn position_text(pos: Position) -> String {
    let symbol = Symbol {
        table: '/',
        code: '-',
    };
    // Ohne `=` am Anfang und Symbol am Ende.
    position(pos, symbol, "")
        .trim_matches(['=', '-'])
        .to_string()
}

/// Adressatenfeld: Großbuchstaben, nur druckbares ASCII ohne `:`, auf 9 Zeichen gekürzt/aufgefüllt.
fn addressee_field(addressee: &str) -> String {
    let a: String = ascii(addressee)
        .to_ascii_uppercase()
        .chars()
        .filter(|&c| c != ':')
        .take(9)
        .collect();
    format!(":{a:<9}:")
}

/// Nachrichtennummer/Reply-Ack: nur ASCII-Buchstaben und Ziffern, höchstens 5 Zeichen.
fn clean_number(n: &str) -> String {
    n.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(5)
        .collect()
}

/// Nachricht: `:ADDRESSEE:text{MM}AA`.
pub fn message(
    addressee: &str,
    text: &str,
    number: Option<&str>,
    reply_ack: Option<&str>,
) -> String {
    let clean: String = ascii(text)
        .chars()
        .map(|c| if matches!(c, '|' | '~' | '{') { ' ' } else { c })
        .take(MAX_MESSAGE_LEN)
        .collect();
    let mut out = addressee_field(addressee);
    out.push_str(&clean);
    let number = number.map(clean_number).filter(|n| !n.is_empty());
    if let Some(n) = number {
        out.push('{');
        out.push_str(&n);
        out.push('}');
        if let Some(r) = reply_ack.map(clean_number) {
            out.push_str(&r);
        }
    }
    out
}

/// Quittung: `:ADDRESSEE:ackMM`.
pub fn ack(addressee: &str, number: &str) -> String {
    format!("{}ack{}", addressee_field(addressee), clean_number(number))
}

/// Ablehnung: `:ADDRESSEE:rejMM`.
pub fn rej(addressee: &str, number: &str) -> String {
    format!("{}rej{}", addressee_field(addressee), clean_number(number))
}

/// Nachrichtennummer als zwei Zeichen zur Basis 62 (`0-9A-Za-z`).
pub fn msg_number(n: u32) -> String {
    const DIGITS: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let n = (n % 3844) as usize;
    let mut s = String::with_capacity(2);
    s.push(char::from(DIGITS[n / 62]));
    s.push(char::from(DIGITS[n % 62]));
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::{parse, Body};

    #[test]
    fn encode_position_roundtrip() {
        let pos = Position {
            lat: 47.8017,
            lon: 13.04483,
        };
        let sym = Symbol {
            table: '/',
            code: '-',
        };
        let s = position(pos, sym, "hamterm");
        assert_eq!(s, "=4748.10N/01302.69E-hamterm");
        let p = parse("OE2WAO", "APHMTM", &[], s.as_bytes());
        match p.body {
            Body::Position(r) => {
                assert_eq!(r.symbol, sym);
                assert!((r.pos.lat - 47.8017).abs() < 1e-4);
                assert!((r.pos.lon - 13.04483).abs() < 1e-4);
            }
            other => panic!("unerwartet: {other:?}"),
        }
    }

    #[test]
    fn encode_position_rounding_and_hemispheres() {
        let sym = Symbol {
            table: '/',
            code: '-',
        };
        let s = position(
            Position {
                lat: 47.99999,
                lon: 13.0,
            },
            sym,
            "",
        );
        assert!(s.starts_with("=4800.00N/01300.00E"), "{s}");
        let s = position(
            Position {
                lat: -33.5,
                lon: -70.25,
            },
            sym,
            "",
        );
        assert_eq!(s, "=3330.00S/07015.00W-");
    }

    #[test]
    fn encode_ascii_only() {
        let sym = Symbol {
            table: '/',
            code: '-',
        };
        let s = position(Position { lat: 1.0, lon: 2.0 }, sym, "Grüße");
        assert!(s.ends_with("Gruesse"), "{s}");
        assert_eq!(message("OE2ABC", "Grüße", None, None), ":OE2ABC   :Gruesse");
        assert_eq!(
            message("OE2ABC", "Ärger Öl Übung € ok", None, None),
            ":OE2ABC   :Aerger Oel Uebung ? ok"
        );
    }

    #[test]
    fn encode_message_padding_and_cleaning() {
        assert_eq!(
            message("OE2ABC-7", "a|b~c{d", Some("AB"), Some("CD")),
            ":OE2ABC-7 :a b c d{AB}CD"
        );
        let long = "x".repeat(80);
        let m = message("OE2ABC", &long, None, None);
        assert_eq!(m, format!(":OE2ABC   :{}", "x".repeat(67)));
        assert_eq!(
            message("OE2ABC", "hi", Some("1A"), None),
            ":OE2ABC   :hi{1A}"
        );
    }

    #[test]
    fn encode_addressee_hardened() {
        assert_eq!(message("oe2abc-7", "x", None, None), ":OE2ABC-7 :x");
        assert_eq!(message("ABCDEFGHIJKL", "x", None, None), ":ABCDEFGHI:x");
        let m = message("AB:CD", "x", None, None);
        assert_eq!(m.as_bytes()[10], b':');
        assert_eq!(m, ":ABCD     :x");
        assert_eq!(super::ack("a:b", "1").as_bytes()[10], b':');
    }

    #[test]
    fn encode_number_cleaned_and_position_clamped() {
        assert_eq!(
            message("A", "x", Some("a{b}c-d123456"), None),
            ":A        :x{abcd1}"
        );
        assert_eq!(message("A", "x", Some("{}"), Some("CD")), ":A        :x");
        assert_eq!(super::ack("A", "1}2"), ":A        :ack12");
        let sym = Symbol {
            table: '/',
            code: '-',
        };
        let s = position(
            Position {
                lat: f64::NAN,
                lon: 500.0,
            },
            sym,
            "",
        );
        assert_eq!(s, "=0000.00N/18000.00E-");
    }

    #[test]
    fn encode_ack() {
        assert_eq!(super::ack("OE2ABC-7", "AB"), ":OE2ABC-7 :ackAB");
        assert_eq!(rej("OE2ABC-7", "AB"), ":OE2ABC-7 :rejAB");
    }

    #[test]
    fn msg_number_base62() {
        assert_eq!(msg_number(0), "00");
        assert_eq!(msg_number(61), "0z");
        assert_eq!(msg_number(62), "10");
        assert_eq!(msg_number(3843), "zz");
    }
}
