//! Notfallkennzeichen in APRS-Paketen.
//!
//! Als Notfall gelten der Mic-E-Status „Emergency“, das Symbol `\!` und die
//! Kennungen `!EMERGENCY!` bzw. `!EM!` im Kommentar oder Statustext.
//! `!TESTALARM!` macht daraus eine Probe. Schwächere Kennungen
//! (`!ALARM!`, `!WARNING!`, `!PRIORITY!` …) lösen nichts aus.

use serde::{Deserialize, Serialize};

use crate::mice::MiceMsg;
use crate::parse::Body;
use crate::types::PosReport;

/// Dringlichkeit; die Ordnung (Probe < Notfall) wird zum Vergleichen benutzt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EmergencyKind {
    Test,
    Emergency,
}

/// Woran der Notfall erkannt wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencySign {
    MicE,
    Symbol,
    Keyword,
    /// Kennung in einer persönlichen Nachricht.
    Message,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emergency {
    pub kind: EmergencyKind,
    pub sign: EmergencySign,
}

const KEYWORDS: [&str; 2] = ["!EMERGENCY!", "!EM!"];
const TEST_KEYWORD: &str = "!TESTALARM!";

/// Notfallkennung in einem Text; `!TESTALARM!` hat Vorrang.
pub fn detect_text(text: &str) -> Option<EmergencyKind> {
    let text = text.to_ascii_uppercase();
    if text.contains(TEST_KEYWORD) {
        Some(EmergencyKind::Test)
    } else if KEYWORDS.iter().any(|k| text.contains(k)) {
        Some(EmergencyKind::Emergency)
    } else {
        None
    }
}

/// Notfallkennzeichen eines Pakets. Gelöschte Objekte zählen nicht,
/// Nachrichten auch nicht: Sie gelten einem Empfänger, der sie selbst mit
/// [`detect_text`] prüft.
pub fn detect(body: &Body, mice: Option<MiceMsg>) -> Option<Emergency> {
    let (text, report): (&str, Option<&PosReport>) = match body {
        Body::Position(r) | Body::Weather { pos: Some(r), .. } => (&r.comment, Some(r)),
        Body::Object {
            alive: true,
            report,
            ..
        }
        | Body::Item {
            alive: true,
            report,
            ..
        } => (&report.comment, Some(report)),
        Body::Status { text } => (text, None),
        _ => return None,
    };
    let word = detect_text(text);
    if word == Some(EmergencyKind::Test) {
        return Some(Emergency {
            kind: EmergencyKind::Test,
            sign: EmergencySign::Keyword,
        });
    }
    let sign = if mice == Some(MiceMsg::Emergency) {
        EmergencySign::MicE
    } else if report.is_some_and(|r| r.symbol.table == '\\' && r.symbol.code == '!') {
        EmergencySign::Symbol
    } else if word.is_some() {
        EmergencySign::Keyword
    } else {
        return None;
    };
    Some(Emergency {
        kind: EmergencyKind::Emergency,
        sign,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn of(dest: &str, info: &[u8]) -> Option<(EmergencyKind, EmergencySign)> {
        parse("OE0BBB-9", dest, &[], info)
            .emergency
            .map(|e| (e.kind, e.sign))
    }

    #[test]
    fn mice_emergency_only_for_all_bits_zero() {
        use EmergencyKind::Emergency;
        use EmergencySign::MicE;
        // Drei Ziffern am Anfang des Ziels: Bits 000.
        assert_eq!(of("332U6T", b"`(_fn\"Oj/Hilfe"), Some((Emergency, MicE)));
        assert_eq!(of("S32U6T", b"`(_fn\"Oj/Hilfe"), None);
        // Dasselbe Ziel ohne Mic-E-Datentyp ist kein Mic-E.
        assert_eq!(of("332U6T", b"!4748.10N/01302.69E-x"), None);
    }

    #[test]
    fn emergency_symbol_in_position_and_live_object() {
        use EmergencyKind::Emergency;
        use EmergencySign::Symbol;
        let hit = Some((Emergency, Symbol));
        assert_eq!(of("APRS", b"!4748.10N\\01302.69E!"), hit);
        assert_eq!(of("APRS", b"!4748.10N/01302.69E!Polizei"), None);
        assert_eq!(of("APRS", b";UNFALL   *092345z4748.10N\\01302.69E!A1"), hit);
        assert_eq!(
            of("APRS", b";UNFALL   _092345z4748.10N\\01302.69E!A1"),
            None
        );
    }

    #[test]
    fn keywords_in_comment_and_status_but_not_in_messages() {
        use EmergencyKind::Emergency;
        use EmergencySign::Keyword;
        let hit = Some((Emergency, Keyword));
        assert_eq!(of("APRS", b"!4748.10N/01302.69E>Bruch !EMERGENCY!"), hit);
        assert_eq!(of("APRS", b"!4748.10N/01302.69E>!em! Hilfe"), hit);
        assert_eq!(of("APRS", b">!EMERGENCY! Hilfe"), hit);
        assert_eq!(of("APRS", b":OE0AAA   :!EMERGENCY! Hilfe"), None);
        for weak in [
            "!ALARM!",
            "!ALERT!",
            "!WARNING!",
            "!WXALARM!",
            "!PRIORITY!",
            "EMERGENCY",
        ] {
            assert_eq!(of("APRS", format!(">{weak} x").as_bytes()), None, "{weak}");
        }
    }

    #[test]
    fn test_alarm_wins_over_every_emergency_sign() {
        use EmergencyKind::Test;
        use EmergencySign::Keyword;
        let test = Some((Test, Keyword));
        assert_eq!(of("APRS", b">!TESTALARM! Probe"), test);
        assert_eq!(of("APRS", b"!4748.10N\\01302.69E!!TESTALARM!"), test);
        assert_eq!(of("332U6T", b"`(_fn\"Oj/!TESTALARM!"), test);
    }
}
