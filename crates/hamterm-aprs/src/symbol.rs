//! Symbol aus dem Zielrufzeichen (`GPSxyz`, `SPCxyz`, `SYMxyz`).
//!
//! Nachbau des Verfahrens `GetSym` aus aprsmap/aprspos (dxlAPRS, Christian Rabler OE5DXL),
//! GPL-2.0-or-later.

use crate::types::Symbol;

/// Zwei-Zeichen-Kürzel der Primärtabelle (`/`), Symbolcode = `'!' + Index`.
const PRIMARY: &[u8] = b"BBBCBDBEBFBGBHBIBJBKBLBMBNBOBPP0P1P2P3P4P5P6P7P8P9MRMSMTMUMVMWMXPAPBPCPDPEPFPGPHPIPJPKPLPMPNPOPPPQPRPSPTPUPVPWPXPYPZHSHTHUHVHWHXLALBLCLDLELFLGLHLILJLKLLLMLNLOLPLQLRLSLTLULVLWLXLYLZJ1J2J3J4";
/// Zwei-Zeichen-Kürzel der Sekundärtabelle (`\`).
const SECONDARY: &[u8] = b"OBOCODOEOFOGOHOIOJOKOLOMONOOOPA0A1A2A3A4A5A6A7A8A9NRNSNTNUNVNWNXAAABACADAEAFAGAHAIAJAKALAMANAOAPAQARASATAUAVAWAXAYAZDSDTDUDVDWDXSASBSCSDSESFSGSHSISJSKSLSMSNSOSPSQSRSSSTSUSVSWSXSYSZQ1Q2Q3Q4";

/// Symbol aus dem Zielrufzeichen; `None`, wenn das Ziel kein Symbol vorgibt.
pub fn from_dest(dest: &str) -> Option<Symbol> {
    let base = dest.split('-').next().unwrap_or("").as_bytes();
    let head = base.get(..3)?;
    let rest = &base[3..];
    // GPSCnn / GPSEnn: Symbolnummer 1..94 direkt
    if head == b"GPS" && matches!(rest.first(), Some(b'C' | b'E')) {
        if let (Some(&a), Some(&b)) = (rest.get(1), rest.get(2)) {
            if a.is_ascii_digit() && b.is_ascii_digit() {
                let n = (a - b'0') * 10 + (b - b'0');
                if (1..=94).contains(&n) {
                    let table = if rest[0] == b'C' { '/' } else { '\\' };
                    return Some(Symbol {
                        table,
                        code: char::from(32 + n),
                    });
                }
            }
        }
        return None;
    }
    if head != b"GPS" && head != b"SPC" && head != b"SYM" {
        return None;
    }
    let Some(&c1) = rest.first() else {
        return Some(Symbol {
            table: '/',
            code: '/',
        });
    };
    let c2 = *rest.get(1)?;
    for (n, (p, s)) in PRIMARY.chunks(2).zip(SECONDARY.chunks(2)).enumerate() {
        let code = char::from(33 + u8::try_from(n).ok()?);
        if p == [c1, c2] {
            return Some(Symbol { table: '/', code });
        }
        if s == [c1, c2] {
            let table = match rest.get(2) {
                Some(&o) if o.is_ascii_digit() || o.is_ascii_uppercase() => char::from(o),
                _ => '\\',
            };
            return Some(Symbol { table, code });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_from_dest() {
        // Tabelle: "BB" = 1. Eintrag der Primärtabelle -> '!' (Polizei)
        assert_eq!(
            from_dest("GPSBB"),
            Some(Symbol {
                table: '/',
                code: '!'
            })
        );
        // "OB" = 1. Eintrag der Sekundärtabelle, Overlay "7"
        assert_eq!(
            from_dest("GPSOB7"),
            Some(Symbol {
                table: '7',
                code: '!'
            })
        );
        assert_eq!(
            from_dest("GPSC02"),
            Some(Symbol {
                table: '/',
                code: '"'
            })
        );
        assert_eq!(
            from_dest("SPC"),
            Some(Symbol {
                table: '/',
                code: '/'
            })
        );
        assert_eq!(from_dest("APZHMT"), None);
        assert_eq!(from_dest(""), None);
        assert_eq!(from_dest("GPSZZ"), None);
    }
}
