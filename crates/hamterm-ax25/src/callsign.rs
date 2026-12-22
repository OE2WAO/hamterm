//! AX.25-Rufzeichen und Adressfeld (Ziel, Quelle, bis zu 8 Digipeater).

use std::fmt;

/// Maximale Anzahl Digipeater im Adressfeld.
pub const MAX_DIGIS: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AddrError {
    Empty,
    TooLong,
    BadChar,
    BadSsid,
    Truncated,
    TooManyDigis,
}

impl fmt::Display for AddrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            AddrError::Empty => "empty callsign",
            AddrError::TooLong => "callsign too long",
            AddrError::BadChar => "invalid character in callsign",
            AddrError::BadSsid => "invalid SSID",
            AddrError::Truncated => "address field truncated",
            AddrError::TooManyDigis => "too many digipeaters",
        })
    }
}

impl std::error::Error for AddrError {}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Callsign {
    pub call: String,
    pub ssid: u8,
}

impl Callsign {
    /// Parst `CALL` oder `CALL-SSID` (Gross-/Kleinschreibung egal).
    pub fn parse(s: &str) -> Result<Callsign, AddrError> {
        let (call, ssid) = match s.split_once('-') {
            Some((c, n)) => {
                if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(AddrError::BadSsid);
                }
                let v: u8 = n.parse().map_err(|_| AddrError::BadSsid)?;
                (c, v)
            }
            None => (s, 0),
        };
        if ssid > 15 {
            return Err(AddrError::BadSsid);
        }
        let call = call.to_ascii_uppercase();
        Self::validate_call(&call)?;
        Ok(Callsign { call, ssid })
    }

    fn validate_call(call: &str) -> Result<(), AddrError> {
        if call.is_empty() {
            return Err(AddrError::Empty);
        }
        if call.len() > 6 {
            return Err(AddrError::TooLong);
        }
        if !call
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            return Err(AddrError::BadChar);
        }
        Ok(())
    }
}

impl fmt::Display for Callsign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ssid == 0 {
            f.write_str(&self.call)
        } else {
            write!(f, "{}-{}", self.call, self.ssid)
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Digi {
    pub call: Callsign,
    /// H-Bit: Frame wurde von diesem Digipeater bereits wiederholt.
    pub repeated: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Address {
    pub dest: Callsign,
    pub src: Callsign,
    pub digis: Vec<Digi>,
    /// true = Kommando (C-Bit Ziel gesetzt, Quelle gelöscht), false = Antwort.
    pub command: bool,
}

fn encode_one(c: &Callsign, bit7: bool, last: bool, out: &mut Vec<u8>) {
    let bytes = c.call.as_bytes();
    for i in 0..6 {
        out.push(bytes.get(i).copied().unwrap_or(b' ') << 1);
    }
    out.push(0x60 | (u8::from(bit7) << 7) | ((c.ssid & 0x0F) << 1) | u8::from(last));
}

/// Liefert (Rufzeichen, Bit 7 des SSID-Bytes, Ende-Bit).
fn decode_one(b: &[u8]) -> Result<(Callsign, bool, bool), AddrError> {
    // Bit 0 der Zeichenbytes muss 0 sein, sonst ist die Adresse fehlgerahmt.
    if b[..6].iter().any(|x| x & 1 != 0) {
        return Err(AddrError::BadChar);
    }
    let raw: Vec<u8> = b[..6].iter().map(|x| x >> 1).collect();
    let call = std::str::from_utf8(&raw)
        .map_err(|_| AddrError::BadChar)?
        .trim_end_matches(' ');
    Callsign::validate_call(call)?;
    let s = b[6];
    Ok((
        Callsign {
            call: call.to_string(),
            ssid: (s >> 1) & 0x0F,
        },
        s & 0x80 != 0,
        s & 0x01 != 0,
    ))
}

impl Address {
    pub fn encode(&self, out: &mut Vec<u8>) {
        let no_digis = self.digis.is_empty();
        encode_one(&self.dest, self.command, false, out);
        encode_one(&self.src, !self.command, no_digis, out);
        let n = self.digis.len();
        for (i, d) in self.digis.iter().enumerate() {
            encode_one(&d.call, d.repeated, i + 1 == n, out);
        }
    }

    /// Dekodiert das Adressfeld; liefert die Adresse und die verbrauchten Bytes.
    pub fn decode(buf: &[u8]) -> Result<(Address, usize), AddrError> {
        let block = |i: usize| buf.get(i * 7..i * 7 + 7).ok_or(AddrError::Truncated);
        let (dest, dest_c, dest_end) = decode_one(block(0)?)?;
        let (src, src_c, src_end) = decode_one(block(1)?)?;
        if dest_end {
            // Ende-Bit vor der Quelladresse: kein gültiges Adressfeld.
            return Err(AddrError::Truncated);
        }
        let mut digis = Vec::new();
        let mut end = src_end;
        let mut i = 2;
        while !end {
            if digis.len() == MAX_DIGIS {
                return Err(AddrError::TooManyDigis);
            }
            let (call, repeated, e) = decode_one(block(i)?)?;
            digis.push(Digi { call, repeated });
            end = e;
            i += 1;
        }
        let command = dest_c && !src_c;
        Ok((
            Address {
                dest,
                src,
                digis,
                command,
            },
            i * 7,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cs(s: &str) -> Callsign {
        Callsign::parse(s).unwrap()
    }

    #[test]
    fn parse_and_display() {
        assert_eq!(Callsign::parse("oe2wao-1").unwrap().to_string(), "OE2WAO-1");
        assert_eq!(Callsign::parse("OE2XZR").unwrap().ssid, 0);
        assert!(Callsign::parse("OE2WAO-16").is_err());
        assert!(Callsign::parse("TOOLONG1").is_err());
        assert!(Callsign::parse("").is_err());
    }

    #[test]
    fn parse_errors() {
        assert_eq!(Callsign::parse("OE2WAO-"), Err(AddrError::BadSsid));
        assert_eq!(Callsign::parse("OE2WAO-x"), Err(AddrError::BadSsid));
        assert_eq!(Callsign::parse("OE2 AO"), Err(AddrError::BadChar));
        assert_eq!(Callsign::parse("-1"), Err(AddrError::Empty));
        assert_eq!(Callsign::parse("TOOLONG"), Err(AddrError::TooLong));
    }

    #[test]
    fn encode_known_bytes() {
        // dest OE2XZR-8, src OE2WAO-1, Kommando: C-Bit dest=1, src=0
        let a = Address {
            dest: cs("OE2XZR-8"),
            src: cs("OE2WAO-1"),
            digis: vec![],
            command: true,
        };
        let mut b = vec![];
        a.encode(&mut b);
        assert_eq!(
            &b[..7],
            &[0x9E, 0x8A, 0x64, 0xB0, 0xB4, 0xA4, 0xE0 | (8 << 1)]
        );
        assert_eq!(b[13] & 0x01, 1); // Ende-Bit am letzten Adressbyte
        assert_eq!(b[13] & 0x80, 0); // C-Bit Quelle = 0 bei Kommando
        assert_eq!(b[6] & 0x01, 0);
    }

    #[test]
    fn roundtrip_with_digis() {
        let a = Address {
            dest: cs("OE2XZR"),
            src: cs("OE2WAO-1"),
            digis: vec![
                Digi {
                    call: cs("OE2XZR-1"),
                    repeated: true,
                },
                Digi {
                    call: cs("OE5DXL"),
                    repeated: false,
                },
            ],
            command: false,
        };
        let mut b = vec![];
        a.encode(&mut b);
        assert_eq!(Address::decode(&b).unwrap(), (a, 28));
    }

    #[test]
    fn roundtrip_command_and_short_call() {
        let a = Address {
            dest: cs("CQ"),
            src: cs("DL1A-15"),
            digis: vec![],
            command: true,
        };
        let mut b = vec![];
        a.encode(&mut b);
        assert_eq!(Address::decode(&b).unwrap(), (a, 14));
    }

    #[test]
    fn rejects_truncated() {
        assert_eq!(Address::decode(&[0x9E, 0x8A]), Err(AddrError::Truncated));
        // vollständiges Ziel+Quelle ohne Ende-Bit
        let a = Address {
            dest: cs("A"),
            src: cs("B"),
            digis: vec![],
            command: true,
        };
        let mut b = vec![];
        a.encode(&mut b);
        b[13] &= !1;
        assert_eq!(Address::decode(&b), Err(AddrError::Truncated));
    }

    #[test]
    fn too_many_digis_and_bad_char() {
        let digis = (0..9)
            .map(|_| Digi {
                call: cs("DIGI"),
                repeated: false,
            })
            .collect();
        let a = Address {
            dest: cs("A"),
            src: cs("B"),
            digis,
            command: true,
        };
        let mut b = vec![];
        a.encode(&mut b);
        assert_eq!(Address::decode(&b), Err(AddrError::TooManyDigis));

        let mut ok = vec![];
        Address {
            dest: cs("A"),
            src: cs("B"),
            digis: vec![],
            command: true,
        }
        .encode(&mut ok);
        ok[0] = 0x21 << 1; // '!'
        assert_eq!(Address::decode(&ok), Err(AddrError::BadChar));
    }

    fn encoded_min() -> Vec<u8> {
        let mut b = vec![];
        Address {
            dest: cs("A"),
            src: cs("B"),
            digis: vec![],
            command: true,
        }
        .encode(&mut b);
        b
    }

    #[test]
    fn decode_rejects_char_with_bit0_set() {
        let mut b = encoded_min();
        b[2] |= 1;
        assert_eq!(Address::decode(&b), Err(AddrError::BadChar));
    }

    #[test]
    fn decode_rejects_interior_space() {
        let mut b = encoded_min();
        for (i, c) in b"OE 2WA".iter().enumerate() {
            b[i] = c << 1;
        }
        assert_eq!(Address::decode(&b), Err(AddrError::BadChar));
    }

    fn with_digis(n: usize) -> Vec<u8> {
        let digis = (0..n)
            .map(|_| Digi {
                call: cs("DIGI"),
                repeated: false,
            })
            .collect();
        let mut b = vec![];
        Address {
            dest: cs("A"),
            src: cs("B"),
            digis,
            command: true,
        }
        .encode(&mut b);
        b
    }

    #[test]
    fn decode_accepts_exactly_8_digis() {
        let b = with_digis(8);
        let (a, used) = Address::decode(&b).unwrap();
        assert_eq!((a.digis.len(), used), (8, 70));
        assert_eq!(
            Address::decode(&with_digis(9)),
            Err(AddrError::TooManyDigis)
        );
    }

    #[test]
    fn decode_end_bit_on_destination_is_truncated() {
        let mut b = encoded_min();
        b[6] |= 1;
        assert_eq!(Address::decode(&b), Err(AddrError::Truncated));
    }
}
