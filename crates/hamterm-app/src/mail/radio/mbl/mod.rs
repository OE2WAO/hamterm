//! MBL-Boxen (BPQMail, FBB): gemeinsame Typen, Box-Kennung (SID), Befehle und
//! Entschärfen von Mail-Zeilen. Reine Funktionen auf bereits dekodiertem Text
//! mit `\n` als Zeilenende; die Profile je Boxtyp zerlegen die Ausgaben.

pub mod bpq;
pub mod fbb;
pub mod run;
#[cfg(test)]
mod run_tests;

pub use bpq::Bpq;
pub use fbb::{Fbb, FbbLang, LangGuess};

/// Boxtyp eines MBL-Profils.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MblKind {
    Bpq,
    Fbb,
}

/// Box-Kennung aus der SID-Zeile, z. B. `[BPQ-6.0.24.1-IHJM$]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sid {
    pub name: String,
    pub version: String,
}

/// Eine Zeile der Nachrichtenliste.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListEntry {
    pub number: i64,
    pub kind: char,
    pub status: char,
    pub size: i64,
    pub to: String,
    pub at: String,
    pub from: String,
    pub subject: String,
    /// Tag (00:00 UTC) der Nachricht, falls lesbar.
    pub date_ms: Option<i64>,
}

/// Eine gelesene Nachricht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadMsg {
    pub number: i64,
    pub from: String,
    pub to: String,
    pub bid: String,
    pub subject: String,
    pub date_ms: Option<i64>,
    pub header_lines: Vec<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KillResult {
    Killed,
    NotFound,
    Denied(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendResult {
    Stored {
        number: Option<i64>,
        bid: Option<String>,
    },
    Unknown(String),
}

/// Frage der Box beim ersten Besuch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    Name,
    Qth,
    HomeBbs,
    Zip,
}

/// Dialekt einer MBL-Box: erkennt Aufforderungen und zerlegt Antworten.
pub trait Profile {
    fn kind(&self) -> MblKind;
    /// Zeile ist (getrimmt) ein Prompt der Box (endet auf `>`).
    fn is_prompt(&self, line: &str) -> bool;
    /// Länge der Umbruch-Aufforderung am Pufferende (zum Abschneiden).
    fn paging(&self, buf: &str) -> Option<usize>;
    fn question(&self, buf: &str) -> Option<Question>;
    /// Nachrichtenliste; `Err(Zeile)` bei einer unbekannten Zeile.
    fn parse_list(&self, text: &str, today_ms: i64) -> Result<Vec<ListEntry>, String>;
    /// Endmarke der Nachricht `n` am Zeilenanfang gesehen.
    fn read_done(&self, buf: &str, n: i64) -> bool;
    fn parse_read(&self, text: &str, n: i64) -> Option<ReadMsg>;
    fn parse_kill(&self, text: &str) -> Option<KillResult>;
    fn title_prompt(&self, buf: &str) -> bool;
    fn text_prompt(&self, buf: &str) -> bool;
    fn parse_sent(&self, text: &str) -> SendResult;
    /// Fehlertext der Box (die Zeile). Nur auf die eigene Ausgabe eines
    /// Befehls anwenden, nie auf den Text einer gelesenen Nachricht (der Text
    /// kann solche Zeilen enthalten).
    fn box_error(&self, text: &str) -> Option<String>;
}

/// Box-Kennung: Zeile beginnt mit `[` und endet auf `$]`, z. B.
/// `[BPQ-6.0.24.1-IHJM$]` oder `[FBB-7.0.10-AB1FHMRX$]`.
pub fn parse_sid(line: &str) -> Option<Sid> {
    let inner = line.trim().strip_prefix('[')?.strip_suffix("$]")?;
    if inner.is_empty()
        || inner
            .chars()
            .any(|c| c.is_whitespace() || c == '[' || c == ']')
    {
        return None;
    }
    let parts: Vec<&str> = inner.split('-').collect();
    let name = parts[0];
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let version = if parts.len() >= 3 { parts[1] } else { "" };
    Some(Sid {
        name: name.to_string(),
        version: version.to_string(),
    })
}

/// Steuerzeichen, die in einer gesendeten Zeile nichts verloren haben: C0
/// außer TAB (also auch CR, LF, NUL, Strg-Z) und DEL.
fn is_dropped_control(c: char) -> bool {
    (c.is_ascii_control() && c != '\t') || c == '\u{7f}'
}

/// Entschärft eine Mail-Zeile, die die Box als Befehl, Textende oder
/// Box-Kennung deuten könnte (führendes Leerzeichen). Steuerzeichen außer TAB
/// werden entfernt: Strg-Z beendet bei BPQ den Text an jeder Stelle der Zeile,
/// CR/LF würden die Zeile für die Box teilen.
pub fn defuse_line(kind: MblKind, line: &str) -> String {
    let line: String = line.chars().filter(|c| !is_dropped_control(*c)).collect();
    let low = line.to_ascii_lowercase();
    let mut lead = low.starts_with("/ex");
    match kind {
        MblKind::Bpq => {
            lead |= low.starts_with("invalid command")
                || low.starts_with("already connected")
                || low.starts_with("*** protocol error")
                || line.starts_with('[')
                || low.starts_with(";fw:");
        }
        MblKind::Fbb => lead |= low.starts_with("/ab"),
    }
    if lead {
        format!(" {line}")
    } else {
        line
    }
}

/// Entschärft einen ganzen Mail-Text: CRLF, CR und LF trennen Zeilen (wie bei
/// der Box), dann [`defuse_line`] je Zeile. Ein Zeilenumbruch am Ende ergibt
/// keine zusätzliche leere Zeile; TAB bleibt erhalten.
pub fn defuse_text(kind: MblKind, body: &str) -> Vec<String> {
    let norm = body.replace("\r\n", "\n").replace('\r', "\n");
    norm.lines().map(|l| defuse_line(kind, l)).collect()
}

/// Liste ab Nummer `n` (bis zur neuesten).
pub fn cmd_list_from(n: i64) -> String {
    format!("L {n}-")
}

/// Die letzten `n` Nachrichten (`LL 1` = neueste Nummer).
pub fn cmd_last(n: u32) -> String {
    format!("LL {n}")
}

/// Listenzeile einer einzelnen Nachricht.
pub fn cmd_list_one(n: i64) -> String {
    format!("L {n}")
}

pub fn cmd_read(n: i64) -> String {
    format!("R {n}")
}

pub fn cmd_kill(n: i64) -> String {
    format!("K {n}")
}

fn cmd_send(verb: &str, to: &str, at: Option<&str>) -> String {
    match at.map(str::trim).filter(|a| !a.is_empty()) {
        Some(at) => format!("{verb} {to} @ {at}"),
        None => format!("{verb} {to}"),
    }
}

/// Persönliche Mail: `SP <an>` bzw. `SP <an> @ <box>`.
pub fn cmd_send_personal(to: &str, at: Option<&str>) -> String {
    cmd_send("SP", to, at)
}

/// Bulletin: `SB <rubrik>` bzw. `SB <rubrik> @ <gebiet>`.
pub fn cmd_send_bulletin(to: &str, at: Option<&str>) -> String {
    cmd_send("SB", to, at)
}

pub const CMD_BYE: &str = "B";
pub const END_TEXT: &str = "/EX";

/// Zeilen eines Textes (`\n`), ohne Zeilenende.
pub(crate) fn text_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l))
}

/// Tage seit 1970-01-01 (proleptisch gregorianisch).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Jahr zu Tagen seit 1970-01-01.
fn year_of_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    yoe + era * 400 + i64::from(m <= 2)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

const DAY_MS: i64 = 86_400_000;

/// Englischer Monatsname (drei Buchstaben, Groß/Klein egal) → 1..=12.
pub(crate) fn month_of(name: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let low = name.to_ascii_lowercase();
    MONTHS.iter().position(|m| *m == low).map(|i| i as i64 + 1)
}

/// Tag (00:00 UTC) zu Tag und Monat ohne Jahr: das jüngste Jahr, in dem das
/// Datum nicht nach `today_ms` + 1 Tag liegt.
pub(crate) fn day_ms_without_year(day: i64, month: i64, today_ms: i64) -> Option<i64> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let limit = today_ms + DAY_MS;
    let mut year = year_of_days(today_ms.div_euclid(DAY_MS));
    // 29. Februar kann bis zu acht Jahre zurückliegen.
    for _ in 0..9 {
        if day <= days_in_month(year, month) {
            let ms = days_from_civil(year, month, day) * DAY_MS;
            if ms <= limit {
                return Some(ms);
            }
        }
        year -= 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ymd(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d) * DAY_MS
    }

    #[test]
    fn sid() {
        assert_eq!(parse_sid("[BPQ-6.0.24.1-IHJM$]").unwrap().name, "BPQ");
        assert_eq!(
            parse_sid("[BPQ-6.0.24.1-B2FWIHJM$]"),
            Some(Sid {
                name: "BPQ".into(),
                version: "6.0.24.1".into()
            })
        );
        assert_eq!(parse_sid(" [FBB-7.0.10-AB1FHMRX$] ").unwrap().name, "FBB");
        assert!(parse_sid("Re: [OT] Frage$]x").is_none());
        assert!(parse_sid("[OT] Frage$]").is_none());
        assert!(parse_sid("[BPQ-6.0.24.1-IHJM]").is_none());
        assert!(parse_sid("Hello Mike.").is_none());
        assert!(parse_sid("[$]").is_none());
    }

    #[test]
    fn defuse_bpq() {
        assert_eq!(
            defuse_line(MblKind::Bpq, "Invalid Command xyz"),
            " Invalid Command xyz"
        );
        assert_eq!(defuse_line(MblKind::Bpq, "/ex"), " /ex");
        assert_eq!(defuse_line(MblKind::Bpq, "/EX"), " /EX");
        assert_eq!(defuse_line(MblKind::Bpq, "/Extra"), " /Extra");
        assert_eq!(defuse_line(MblKind::Bpq, "[OT] Hallo"), " [OT] Hallo");
        assert_eq!(defuse_line(MblKind::Bpq, "Normal"), "Normal");
        assert_eq!(
            defuse_line(MblKind::Bpq, "already connected to"),
            " already connected to"
        );
        assert_eq!(
            defuse_line(MblKind::Bpq, "*** Protocol Error x"),
            " *** Protocol Error x"
        );
        assert_eq!(defuse_line(MblKind::Bpq, ";FW: OE0BOX"), " ;FW: OE0BOX");
        assert_eq!(defuse_line(MblKind::Bpq, "/ab"), "/ab");
        assert_eq!(defuse_line(MblKind::Bpq, "  /ex"), "  /ex");
    }

    #[test]
    fn defuse_ctrl_z_and_fbb() {
        // Strg-Z beendet bei BPQ den Text an jeder Stelle der Zeile.
        assert_eq!(defuse_line(MblKind::Bpq, "\u{1a}"), "");
        assert_eq!(defuse_line(MblKind::Bpq, "\u{1a}/ex"), " /ex");
        assert_eq!(defuse_line(MblKind::Bpq, "a\u{1a}b"), "ab");
        assert_eq!(defuse_line(MblKind::Fbb, "/AB"), " /AB");
        assert_eq!(defuse_line(MblKind::Fbb, "/ex"), " /ex");
        assert_eq!(defuse_line(MblKind::Fbb, "[OT] Hallo"), "[OT] Hallo");
        assert_eq!(
            defuse_line(MblKind::Fbb, "Invalid Command"),
            "Invalid Command"
        );
    }

    #[test]
    fn defuse_text_splits_like_the_box() {
        assert_eq!(
            defuse_text(MblKind::Bpq, "a\r/EX\nb"),
            vec!["a", " /EX", "b"]
        );
        assert_eq!(defuse_text(MblKind::Bpq, "x\u{0}y"), vec!["xy"]);
        // Ein Zeilenumbruch am Ende ergibt keine zusätzliche leere Zeile.
        assert_eq!(
            defuse_text(MblKind::Bpq, "Invalid Command\r\n"),
            vec![" Invalid Command"]
        );
        assert_eq!(
            defuse_text(MblKind::Fbb, "a\tb\r\n\r\n/ab\u{7f}\n"),
            vec!["a\tb", "", " /ab"]
        );
        assert!(defuse_text(MblKind::Bpq, "").is_empty());
    }

    #[test]
    fn defuse_line_drops_controls() {
        assert_eq!(defuse_line(MblKind::Bpq, "a\rb\nc"), "abc");
        assert_eq!(defuse_line(MblKind::Bpq, "\u{0}/ex"), " /ex");
        assert_eq!(defuse_line(MblKind::Bpq, "a\tb"), "a\tb");
    }

    #[test]
    fn commands() {
        assert_eq!(cmd_list_from(12346), "L 12346-");
        assert_eq!(cmd_last(1), "LL 1");
        assert_eq!(cmd_list_one(5), "L 5");
        assert_eq!(cmd_read(12345), "R 12345");
        assert_eq!(cmd_kill(12345), "K 12345");
        assert_eq!(cmd_send_personal("DL1ABC", None), "SP DL1ABC");
        assert_eq!(cmd_send_personal("DL1ABC", Some("")), "SP DL1ABC");
        assert_eq!(
            cmd_send_personal("DL1ABC", Some("DB0XYZ.#BAY.DEU.EU")),
            "SP DL1ABC @ DB0XYZ.#BAY.DEU.EU"
        );
        assert_eq!(cmd_send_bulletin("ALL", Some("WW")), "SB ALL @ WW");
        assert_eq!(cmd_send_bulletin("WX", None), "SB WX");
        assert_eq!(CMD_BYE, "B");
        assert_eq!(END_TEXT, "/EX");
    }

    #[test]
    fn dates_without_year() {
        let today = ymd(2026, 12, 10) + 12 * 3_600_000;
        assert_eq!(day_ms_without_year(9, 12, today), Some(ymd(2026, 12, 9)));
        assert_eq!(day_ms_without_year(11, 12, today), Some(ymd(2026, 12, 11)));
        assert_eq!(day_ms_without_year(12, 12, today), Some(ymd(2025, 12, 12)));
        assert_eq!(day_ms_without_year(15, 1, today), Some(ymd(2026, 1, 15)));
        assert_eq!(day_ms_without_year(29, 2, today), Some(ymd(2024, 2, 29)));
        assert_eq!(day_ms_without_year(31, 4, today), None);
        assert_eq!(day_ms_without_year(1, 13, today), None);
        let jan1 = ymd(2027, 1, 1);
        assert_eq!(day_ms_without_year(31, 12, jan1), Some(ymd(2026, 12, 31)));
        assert_eq!(day_ms_without_year(2, 1, jan1), Some(ymd(2027, 1, 2)));
        assert_eq!(month_of("dEc"), Some(12));
        assert_eq!(month_of("Xyz"), None);
    }
}
