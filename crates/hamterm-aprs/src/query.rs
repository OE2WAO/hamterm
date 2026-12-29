//! APRS-Anfragen (APRS 1.0.1, Kapitel 15): Erkennen und Zerlegen.
//!
//! Gerichtete Anfragen kommen als Nachricht (`?APRSP`), allgemeine als
//! eigenes Paket (`?APRS?`, wahlweise mit Gebiet). Was hier nicht erkannt
//! wird (`?CPU`, `?DX`, Unbekanntes), bleibt eine gewöhnliche Nachricht.

use crate::geo::distance_km;
use crate::types::Position;

/// Kilometer je (Land-)Meile; das Gebiet einer Anfrage zählt in Meilen.
const KM_PER_MILE: f64 = 1.609_344;

/// Gerichtete Anfrage an eine Station.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Query {
    /// `?APRSP` (oder `?APRS?` als Nachricht)
    Position,
    /// `?APRSS`
    Status,
    /// `?APRST`, `?PING?`: Weg, auf dem die Anfrage ankam
    Path,
    /// `?APRSD`: direkt gehörte Stationen
    Directs,
    /// `?APRSH RUFZEICHEN`: wurde diese Station gehört?
    Heard(String),
    /// `?APRSM`: offene Nachrichten an den Fragenden
    Messages,
    /// `?APRSO`: eigene Objekte
    Objects,
    /// `?VER`, `?APRSV`, `?ABOUT`: Programm und Version (nicht in APRS
    /// 1.0.1, aber verbreitet)
    Version,
    /// `?WX?`: Wetterdaten der Station
    Weather,
    /// `?IGATE?`: Angaben zum IGate
    Igate,
}

/// Gebiet einer allgemeinen Anfrage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Area {
    All,
    Circle { center: Position, radius_km: f64 },
}

impl Area {
    /// Liegt `pos` im Gebiet?
    pub fn contains(&self, pos: Position) -> bool {
        match *self {
            Area::All => true,
            Area::Circle { center, radius_km } => distance_km(center, pos) <= radius_km,
        }
    }
}

/// Text einer Nachricht als gerichtete Anfrage; Groß- und Kleinschreibung
/// gelten gleich (der Standard schreibt groß, viele Geräte tippen klein).
pub fn directed(text: &str) -> Option<Query> {
    let up = text.trim().to_ascii_uppercase();
    let mut words = up.split_ascii_whitespace();
    let (cmd, arg) = (words.next()?, words.next());
    if words.next().is_some() {
        return None;
    }
    match (cmd, arg) {
        // `?APRS?` gezielt an uns statt an alle: ebenfalls die Position.
        ("?APRSP" | "?APRS?", None) => Some(Query::Position),
        ("?APRSS", None) => Some(Query::Status),
        ("?APRST" | "?PING?" | "?PING", None) => Some(Query::Path),
        ("?VER" | "?VER?" | "?APRSV" | "?ABOUT", None) => Some(Query::Version),
        // Der Standard kennt beide nur an alle; gezielt gefragt wird trotzdem.
        ("?WX?" | "?WX", None) => Some(Query::Weather),
        ("?IGATE?" | "?IGATE", None) => Some(Query::Igate),
        ("?APRSD", None) => Some(Query::Directs),
        ("?APRSM", None) => Some(Query::Messages),
        ("?APRSO", None) => Some(Query::Objects),
        ("?APRSH", Some(call)) if call.is_ascii() && call.len() <= 9 => {
            Some(Query::Heard(call.to_string()))
        }
        _ => None,
    }
}

/// Eigener Text als Anfrage zum Senden (in Großbuchstaben, manche Programme
/// unterscheiden sie), sonst `None`. Anfragen gehen nach APRS 1.0.1 einmal
/// hinaus, ohne Nummer und damit ohne Quittung; das gilt auch für bekannte
/// Anfragen, die hamterm selbst nicht beantwortet.
pub fn outgoing(text: &str) -> Option<String> {
    /// Bekannte Anfragen, die `directed` nicht erkennt.
    const OTHERS: [&str; 5] = ["?APRSB", "?APRSL", "?CPU", "?DX", "?ABOUT?"];
    let up = text.trim().to_ascii_uppercase();
    (directed(&up).is_some() || OTHERS.contains(&up.as_str())).then_some(up)
}

/// Infofeld als allgemeine Anfrage `?APRS?` an alle, wahlweise mit Gebiet
/// `Breite,Länge,Radius` (Dezimalgrad, Meilen); ein unlesbares Gebiet gilt
/// nicht als Anfrage, damit nicht alle antworten.
pub fn general(raw: &str) -> Option<Area> {
    let head = raw.get(..6)?;
    if !head.eq_ignore_ascii_case("?APRS?") {
        return None;
    }
    let area = raw[6..].trim();
    if area.is_empty() {
        return Some(Area::All);
    }
    let v: Vec<f64> = area
        .split(',')
        .map(|s| s.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [lat, lon, miles] = v[..] else {
        return None;
    };
    let ok = (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && miles.is_finite()
        && miles >= 0.0;
    ok.then_some(Area::Circle {
        center: Position { lat, lon },
        radius_km: miles * KM_PER_MILE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directed_queries_any_case_and_padding() {
        for (text, want) in [
            ("?APRSP", Query::Position),
            ("?aprsp ", Query::Position),
            ("?APRSS", Query::Status),
            ("?APRST", Query::Path),
            ("?PING?", Query::Path),
            ("?APRSD", Query::Directs),
            ("?APRSH oe5xyz-9 ", Query::Heard("OE5XYZ-9".into())),
            ("?APRSM", Query::Messages),
            ("?APRSO", Query::Objects),
            ("?PING", Query::Path),
            ("?APRS?", Query::Position),
            ("?VER", Query::Version),
            ("?ver?", Query::Version),
            ("?APRSV", Query::Version),
            ("?ABOUT", Query::Version),
            ("?WX?", Query::Weather),
            ("?wx", Query::Weather),
            ("?IGATE?", Query::Igate),
            ("?igate", Query::Igate),
        ] {
            assert_eq!(directed(text), Some(want), "{text}");
        }
    }

    #[test]
    fn other_texts_are_no_query() {
        for text in [
            "",
            "?",
            "Hallo?",
            "APRSP",
            "?APRSP bitte",
            "?APRSH",
            "?APRSH A B",
            "?APRSH ZULANGESRUFZEICHEN",
            "?APRSX",
            "?CPU",
            "?WX? Wien",
        ] {
            assert_eq!(directed(text), None, "{text}");
        }
    }

    #[test]
    fn outgoing_queries_recognized_and_uppercase() {
        for (text, want) in [
            ("?ver", "?VER"),
            (" ?aprsp ", "?APRSP"),
            ("?aprsh oe5xyz-9", "?APRSH OE5XYZ-9"),
            ("?APRSL", "?APRSL"),
            ("?aprs?", "?APRS?"),
            ("?WX?", "?WX?"),
            ("?igate", "?IGATE"),
            ("?cpu", "?CPU"),
        ] {
            assert_eq!(outgoing(text).as_deref(), Some(want), "{text}");
        }
        // Gewöhnlicher Text behält Nummer, Wiederholung und Schreibweise.
        for text in [
            "",
            "?",
            "?Que tal?",
            "?wer da",
            "Hallo?",
            "?APRSP bitte",
            "?APRSDATEN",
        ] {
            assert_eq!(outgoing(text), None, "{text}");
        }
    }

    #[test]
    fn general_query_with_and_without_area() {
        assert_eq!(general("?APRS?"), Some(Area::All));
        assert_eq!(general("?APRS?\r"), Some(Area::All));
        let Some(area @ Area::Circle { radius_km, .. }) = general("?APRS? 47.80, 13.04,0010")
        else {
            panic!("Gebiet nicht erkannt");
        };
        assert!((radius_km - 16.09).abs() < 0.01);
        let at = |lat, lon| Position { lat, lon };
        assert!(area.contains(at(47.9, 13.04)));
        assert!(!area.contains(at(48.2, 16.37)));
        assert!(Area::All.contains(at(-30.0, 100.0)));
        // Südliche Breite, westliche Länge ohne Leerzeichen.
        let sw = general("?APRS?-34.02,-117.15,200").unwrap();
        assert!(sw.contains(at(-34.0, -117.0)));
    }

    #[test]
    fn broken_or_foreign_general_queries_ignored() {
        for raw in [
            "?IGATE?",
            "?WX?",
            "?APRSP",
            "?APRS? 47.80",
            "?APRS? 47.80,13.04",
            "?APRS? a,b,c",
            "?APRS? NaN,13.04,10",
            "?APRS? 47.80,13.04,-5",
            "?APRS? 95,13.04,10",
            "?APRS? 47.80,13.04,10,1",
            "",
        ] {
            assert_eq!(general(raw), None, "{raw}");
        }
    }
}
