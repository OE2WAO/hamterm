//! Platzhalter für Texte und Vorlagen (z. B. CTEXT). Rein, ohne Einstellungen.

use chrono::{DateTime, Local, NaiveDateTime};
use serde::Serialize;

use crate::settings::DateFormat;

/// Programmversion für `%version%`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Alle Platzhalter (ohne `%`).
pub const PLACEHOLDERS: &[&str] = &[
    "call",
    "name",
    "qth",
    "last_conn",
    "mycall",
    "myname",
    "myqth",
    "mylocator",
    "myemail",
    "mywebsite",
    "mynote",
    "date",
    "time",
    "version",
    "uptime",
];

/// Start des Programms (für `%uptime%`, `//UPTIME`); gesetzt beim ersten Zugriff,
/// die Engine greift beim Start zu.
static START: std::sync::LazyLock<std::time::Instant> =
    std::sync::LazyLock::new(std::time::Instant::now);

/// Merkt den Programmstart (Engine-Start).
pub fn mark_start() {
    std::sync::LazyLock::force(&START);
}

/// Laufzeit des Programms als Text, z. B. „2 h 05 min“.
pub fn uptime_text() -> String {
    format_duration(START.elapsed().as_millis() as u64)
}

/// Dauer: „3 d 4 h 05 min“, „2 h 05 min“, „12 min 30 s“, „45 s“.
pub fn format_duration(ms: u64) -> String {
    let s = ms / 1000;
    let (d, h, m, sec) = (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60);
    if d > 0 {
        format!("{d} d {h} h {m:02} min")
    } else if h > 0 {
        format!("{h} h {m:02} min")
    } else if m > 0 {
        format!("{m} min {sec:02} s")
    } else {
        format!("{sec} s")
    }
}

/// Werte für die Ersetzung.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub call: String,
    pub name: String,
    pub qth: String,
    pub last_conn: String,
    pub mycall: String,
    pub myname: String,
    pub myqth: String,
    pub mylocator: String,
    pub myemail: String,
    pub mywebsite: String,
    pub mynote: String,
    pub date: String,
    pub time: String,
    pub version: String,
    /// Laufzeit des Programms.
    pub uptime: String,
}

/// Ergebnis: ersetzter Text und unbekannte Platzhalter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Rendered {
    pub text: String,
    pub unknown: Vec<String>,
}

fn lookup<'a>(name: &str, v: &'a Values) -> Option<&'a str> {
    Some(match name {
        "call" => &v.call,
        "name" => &v.name,
        "qth" => &v.qth,
        "last_conn" => &v.last_conn,
        "mycall" => &v.mycall,
        "myname" => &v.myname,
        "myqth" => &v.myqth,
        "mylocator" => &v.mylocator,
        "myemail" => &v.myemail,
        "mywebsite" => &v.mywebsite,
        "mynote" => &v.mynote,
        "date" => &v.date,
        "time" => &v.time,
        "version" => &v.version,
        "uptime" => &v.uptime,
        _ => return None,
    })
}

/// Ersetzt Platzhalter. `%%` ergibt `%`, unbekannte Namen bleiben stehen und
/// werden gemeldet, ein einzelnes `%` bleibt wörtlich.
pub fn render(template: &str, v: &Values) -> Rendered {
    let mut text = String::with_capacity(template.len());
    let mut unknown: Vec<String> = Vec::new();
    let mut rest = template;
    while let Some(pos) = rest.find('%') {
        text.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let Some(end) = after.find('%') else {
            // Kein schließendes Prozentzeichen: wörtlich ausgeben.
            text.push('%');
            rest = after;
            continue;
        };
        let between = &after[..end];
        if between.is_empty() {
            text.push('%');
            rest = &after[end + 1..];
        } else if between.len() <= 20
            && between.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
        {
            match lookup(&between.to_ascii_lowercase(), v) {
                Some(value) => text.push_str(value),
                None => {
                    let literal = format!("%{between}%");
                    text.push_str(&literal);
                    if !unknown.contains(&literal) {
                        unknown.push(literal);
                    }
                }
            }
            rest = &after[end + 1..];
        } else {
            // Kein Name: erstes `%` wörtlich, ab dem nächsten Zeichen weiter.
            text.push('%');
            rest = after;
        }
    }
    text.push_str(rest);
    Rendered { text, unknown }
}

/// Konkreter Stil für Datum und Uhrzeit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    De,
    Iso,
    Us,
    Eu,
}

/// Löst `Auto` auf: Englisch -> `Us`, Spanisch und Französisch -> `Eu`, sonst `De`.
pub fn date_style(fmt: DateFormat, lang: &str) -> DateStyle {
    match fmt {
        // Nur Englisch schreibt den Monat zuerst; Deutsch, Italienisch usw. den Tag.
        DateFormat::Auto if lang == "en" => DateStyle::Us,
        DateFormat::Auto if lang == "es" || lang == "fr" => DateStyle::Eu,
        DateFormat::Auto => DateStyle::De,
        DateFormat::De => DateStyle::De,
        DateFormat::Iso => DateStyle::Iso,
        DateFormat::Us => DateStyle::Us,
        DateFormat::Eu => DateStyle::Eu,
    }
}

/// Datum: `22.11.2026`, `2026-11-22`, `11/22/2026` oder `22/11/2026`.
pub fn format_date(dt: NaiveDateTime, style: DateStyle) -> String {
    match style {
        DateStyle::De => dt.format("%d.%m.%Y"),
        DateStyle::Iso => dt.format("%Y-%m-%d"),
        DateStyle::Us => dt.format("%m/%d/%Y"),
        DateStyle::Eu => dt.format("%d/%m/%Y"),
    }
    .to_string()
}

/// Uhrzeit: `18:58` oder (US) `6:58 PM`.
pub fn format_time(dt: NaiveDateTime, style: DateStyle) -> String {
    match style {
        DateStyle::Us => dt.format("%-I:%M %p").to_string(),
        _ => dt.format("%H:%M").to_string(),
    }
}

/// Letzte Verbindung (Unix-ms) als Ortszeit `<Datum> <Zeit>`. Der Text für
/// "keine" richtet sich nach der Sprache.
pub fn format_last_conn(ms: Option<i64>, style: DateStyle, lang: &str) -> String {
    let none = if lang == "de" {
        "erste Verbindung"
    } else {
        "first contact"
    };
    let Some(local) = ms
        .and_then(DateTime::from_timestamp_millis)
        .map(|utc| utc.with_timezone(&Local).naive_local())
    else {
        return none.to_string();
    };
    format!(
        "{} {}",
        format_date(local, style),
        format_time(local, style)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::DateFormat;
    use chrono::NaiveDate;

    fn vals() -> Values {
        Values {
            call: "OE5DXL".into(),
            name: "Hans".into(),
            qth: "Linz".into(),
            last_conn: "LC".into(),
            mycall: "OE2WAO".into(),
            myname: "Mike".into(),
            myqth: "Salzburg".into(),
            mylocator: "JN67".into(),
            myemail: "m@x.at".into(),
            mywebsite: "x.at".into(),
            mynote: "Notiz".into(),
            date: "D".into(),
            time: "T".into(),
            version: "9.9".into(),
            uptime: "1 h 05 min".into(),
        }
    }

    #[test]
    fn replaces_all_placeholders() {
        let all: Vec<String> = PLACEHOLDERS.iter().map(|p| format!("%{p}%")).collect();
        let r = render(&all.join("|"), &vals());
        assert_eq!(
            r.text,
            "OE5DXL|Hans|Linz|LC|OE2WAO|Mike|Salzburg|JN67|m@x.at|x.at|Notiz|D|T|9.9|1 h 05 min"
        );
        assert!(r.unknown.is_empty());
        assert_eq!(PLACEHOLDERS.len(), 15);
    }

    #[test]
    fn case_insensitive() {
        assert_eq!(render("%CALL% %Call%", &vals()).text, "OE5DXL OE5DXL");
    }

    #[test]
    fn double_percent() {
        assert_eq!(render("50%% %call%", &vals()).text, "50% OE5DXL");
    }

    #[test]
    fn lone_percent_stays() {
        let r = render("100% sicher, %call%", &vals());
        assert_eq!(r.text, "100% sicher, OE5DXL");
        assert!(r.unknown.is_empty());
    }

    #[test]
    fn unknown_kept_and_listed() {
        let r = render("%foo% %bar% %foo%", &vals());
        assert_eq!(r.text, "%foo% %bar% %foo%");
        assert_eq!(r.unknown, vec!["%foo%", "%bar%"]);
    }

    #[test]
    fn unterminated() {
        let r = render("Hallo %call", &vals());
        assert_eq!(r.text, "Hallo %call");
        assert!(r.unknown.is_empty());
    }

    fn dt(h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 11, 22)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn date_style_auto_follows_language() {
        assert_eq!(date_style(DateFormat::Auto, "de"), DateStyle::De);
        assert_eq!(date_style(DateFormat::Auto, "en"), DateStyle::Us);
        assert_eq!(date_style(DateFormat::Auto, "it"), DateStyle::De);
        assert_eq!(date_style(DateFormat::Auto, "es"), DateStyle::Eu);
        assert_eq!(date_style(DateFormat::Auto, "fr"), DateStyle::Eu);
        assert_eq!(date_style(DateFormat::Eu, "de"), DateStyle::Eu);
        assert_eq!(date_style(DateFormat::De, "en"), DateStyle::De);
        assert_eq!(date_style(DateFormat::Iso, "de"), DateStyle::Iso);
        assert_eq!(date_style(DateFormat::Us, "de"), DateStyle::Us);
    }

    #[test]
    fn date_time_formats() {
        let d = dt(18, 58);
        assert_eq!(format_date(d, DateStyle::De), "22.11.2026");
        assert_eq!(format_date(d, DateStyle::Iso), "2026-11-22");
        assert_eq!(format_date(d, DateStyle::Us), "11/22/2026");
        assert_eq!(format_date(d, DateStyle::Eu), "22/11/2026");
        assert_eq!(format_time(d, DateStyle::Eu), "18:58");
        assert_eq!(format_time(d, DateStyle::De), "18:58");
        assert_eq!(format_time(d, DateStyle::Iso), "18:58");
        assert_eq!(format_time(d, DateStyle::Us), "6:58 PM");
        assert_eq!(format_time(dt(0, 5), DateStyle::Us), "12:05 AM");
        assert_eq!(format_time(dt(12, 5), DateStyle::Us), "12:05 PM");
    }

    #[test]
    fn last_conn_none() {
        assert_eq!(
            format_last_conn(None, DateStyle::De, "de"),
            "erste Verbindung"
        );
        assert_eq!(format_last_conn(None, DateStyle::Us, "en"), "first contact");
        assert_eq!(
            format_last_conn(None, DateStyle::Iso, "de"),
            "erste Verbindung"
        );
    }

    #[test]
    fn last_conn_shape() {
        let s = format_last_conn(Some(1_700_000_000_000), DateStyle::Iso, "en");
        assert_eq!(s.len(), "2026-11-22 10:30".len());
        assert!(s.contains(' '));
    }
}
