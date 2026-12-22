//! Winlink-Adressen: Rufzeichen, `RUF@winlink.org` und Internet-Adressen.
//!
//! Regeln nach `AddressFromString` aus wl2k-go (github.com/la5nta/wl2k-go,
//! Paket `fbb`, `message.go`, Copyright (c) Martin Hebnes Pedersen LA5NTA,
//! MIT-Lizenz): ein Rufzeichen steht ohne Zusatz im Kopf (Großbuchstaben),
//! `RUF@winlink.org` wird zu `RUF`, jede andere Adresse mit `@` bekommt das
//! Präfix `SMTP:`.

/// Rufzeichen (auch mit SSID): 3 bis 7 Zeichen aus Buchstaben/Ziffern mit
/// mindestens je einem Buchstaben und einer Ziffer, optional `-0`…`-15`.
fn is_callsign(s: &str) -> bool {
    let (base, ssid) = match s.split_once('-') {
        Some((b, x)) => (b, Some(x)),
        None => (s, None),
    };
    if let Some(x) = ssid {
        if x.is_empty() || x.len() > 2 || !x.bytes().all(|c| c.is_ascii_digit()) {
            return false;
        }
    }
    (3..=7).contains(&base.len())
        && base.bytes().all(|c| c.is_ascii_alphanumeric())
        && base.bytes().any(|c| c.is_ascii_digit())
        && base.bytes().any(|c| c.is_ascii_alphabetic())
}

/// Einfache Prüfung einer Internet-Adresse (`name@domain.tld`).
fn is_internet(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    s.len() <= 254
        && !local.is_empty()
        && !domain.contains('@')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
        && !local.contains(['<', '>', ',', ';', ':', '"'])
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !domain.contains("..")
        && !domain.contains(['<', '>', ',', ';', ':', '"'])
}

/// Adresse für den Nachrichtenkopf: `oe2wao` → `OE2WAO`,
/// `OE2WAO@winlink.org` → `OE2WAO`, `x@y.at` → `SMTP:x@y.at`.
pub fn to_wire(addr: &str) -> Result<String, String> {
    let a = addr.trim();
    if a.is_empty() {
        return Err("Adresse ist leer".into());
    }
    let a = match a.get(..5) {
        Some(p) if p.eq_ignore_ascii_case("smtp:") => &a[5..],
        _ => a,
    };
    match a.split_once('@') {
        None => {
            if is_callsign(a) {
                Ok(a.to_ascii_uppercase())
            } else {
                Err(format!("Ungültige Adresse: {addr}"))
            }
        }
        Some((local, domain)) if domain.eq_ignore_ascii_case("winlink.org") => {
            if is_callsign(local) {
                Ok(local.to_ascii_uppercase())
            } else {
                Err(format!("Ungültige Adresse: {addr}"))
            }
        }
        Some(_) if is_internet(a) => Ok(format!("SMTP:{a}")),
        Some(_) => Err(format!("Ungültige Adresse: {addr}")),
    }
}

/// Adresse aus dem Kopf für die Anzeige (`SMTP:x@y.at` → `x@y.at`).
pub fn from_wire(addr: &str) -> String {
    let a = addr.trim();
    match a.get(..5) {
        Some(p) if p.eq_ignore_ascii_case("smtp:") => a[5..].trim().to_string(),
        _ => a.to_string(),
    }
}

/// Gültige Empfängeradresse?
pub fn validate(addr: &str) -> bool {
    to_wire(addr).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regeln wie `TestAddressFromString` in wl2k-go (MIT) plus Fehlerfälle.
    #[test]
    fn address_rules() {
        assert_eq!(to_wire("oe2wao").unwrap(), "OE2WAO");
        assert_eq!(to_wire("OE2WAO@winlink.org").unwrap(), "OE2WAO");
        assert_eq!(to_wire("la5nta@WINLINK.org").unwrap(), "LA5NTA");
        assert_eq!(to_wire("x@y.at").unwrap(), "SMTP:x@y.at");
        assert_eq!(to_wire("SMTP:x@y.at").unwrap(), "SMTP:x@y.at");
        assert_eq!(to_wire(" oe2wao-7 ").unwrap(), "OE2WAO-7");
        for bad in [
            "", "  ", "a b", "x@", "@y.at", "x@y", "x y@z.at", "AB", "12345", "OE2WAO-", "a@b@c.at",
        ] {
            assert!(to_wire(bad).is_err(), "{bad:?}");
            assert!(!validate(bad));
        }
        assert!(validate("OE2WAO") && validate("a.b@c.example.org"));
        assert_eq!(from_wire("SMTP:x@y.at"), "x@y.at");
        assert_eq!(from_wire("OE2WAO"), "OE2WAO");
    }
}
