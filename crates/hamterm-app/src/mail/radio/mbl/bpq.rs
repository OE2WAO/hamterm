//! BPQMail (LinBPQ, G8BPQ): Ausgaben der Box zerlegen. Texte und Quellstellen:
//! `docs/protokolle/bpqmail-benutzerdialog.md`.

use super::{
    day_ms_without_year, month_of, text_lines, KillResult, ListEntry, MblKind, Profile, Question,
    ReadMsg, SendResult,
};

/// Pausen-Aufforderungen bei eingeschaltetem Seitenumbruch (ohne CR).
const PAUSES: [&str; 3] = [
    "<A>bort, <CR> Continue..>",
    "<A>bort, <R Msg(s)>, <CR> = Continue..>",
    "<A>bort, <R Message>, <CR> = Continue..>",
];

/// Anfänge von Fehlerzeilen der Box.
const ERRORS: [&str; 4] = [
    "Invalid Command",
    "Too many errors",
    "*** Error",
    "Message Number too high",
];

const TITLE_PROMPT: &str = "Enter Title (only):";
const TEXT_PROMPT: &str = "Enter Message Text (end with /ex or ctrl/z)";

/// Profil für BPQMail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bpq;

/// Erstes Wort und Rest (ohne führende Leerzeichen).
fn next_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((&s[..end], s[end..].trim_start()))
}

/// `dd-Mon` → (Tag, Monat); Monat `None`, wenn unbekannt. `None` insgesamt,
/// wenn das Wort nicht die Form hat.
fn split_date(w: &str) -> Option<(i64, Option<i64>)> {
    let (d, m) = w.split_once('-')?;
    if d.is_empty() || d.len() > 2 || !d.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if m.len() != 3 || !m.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    Some((d.parse().ok()?, month_of(m)))
}

/// Listenzeile: `nr dd-Mon TS size to[ @via] from title`.
fn parse_list_line(line: &str, today_ms: i64) -> Option<ListEntry> {
    let (nr, r) = next_word(line)?;
    let number: i64 = nr.parse().ok()?;
    let (date, r) = next_word(r)?;
    let (day, month) = split_date(date)?;
    let (ts, r) = next_word(r)?;
    let mut ts_chars = ts.chars();
    let (kind, status) = match (ts_chars.next(), ts_chars.next(), ts_chars.next()) {
        (Some(k), Some(s), None) if k.is_ascii_alphabetic() => (k, s),
        _ => return None,
    };
    let (size, r) = next_word(r)?;
    let size: i64 = size.parse().ok()?;
    let (to_word, mut r) = next_word(r)?;
    let plain = {
        let low = to_word.to_ascii_lowercase();
        low.starts_with("rms:") || low.starts_with("smtp:")
    };
    let (to, mut at) = match to_word.split_once('@') {
        Some((to, at)) if !plain && !to.is_empty() => (to.to_string(), at.to_string()),
        _ => (to_word.to_string(), String::new()),
    };
    if at.is_empty() && !plain {
        // `%-7s@%-6s`: das `@` kann durch Leerzeichen vom Ziel getrennt sein.
        if let Some((w, rest)) = next_word(r) {
            if let Some(via) = w.strip_prefix('@') {
                if via.is_empty() {
                    let (via, rest) = next_word(rest)?;
                    at = via.to_string();
                    r = rest;
                } else {
                    at = via.to_string();
                    r = rest;
                }
            }
        }
    }
    let (from, subject) = next_word(r)?;
    Some(ListEntry {
        number,
        kind,
        status,
        size,
        to,
        at,
        from: from.to_string(),
        subject: subject.trim_end().to_string(),
        date_ms: month.and_then(|m| day_ms_without_year(day, m, today_ms)),
    })
}

/// Datum der Lesekopfzeile `dd-Mon hh:mmZ`.
fn read_date_ms(v: &str, today_ms: i64) -> Option<i64> {
    let (date, r) = next_word(v)?;
    let (day, month) = split_date(date)?;
    let day_ms = day_ms_without_year(day, month?, today_ms)?;
    let (time, _) = next_word(r)?;
    let time = time.strip_suffix(['Z', 'z']).unwrap_or(time);
    let (hh, mm) = time.split_once(':')?;
    let hh: i64 = hh.parse().ok()?;
    let mm: i64 = mm.parse().ok()?;
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return None;
    }
    Some(day_ms + hh * 3_600_000 + mm * 60_000)
}

fn end_marker(n: i64) -> String {
    format!("[End of Message #{n} from ")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Letzte nicht leere Zeile des Puffers (getrimmt).
fn last_line(buf: &str) -> &str {
    text_lines(buf)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .last()
        .unwrap_or("")
}

impl Profile for Bpq {
    fn kind(&self) -> MblKind {
        MblKind::Bpq
    }

    fn is_prompt(&self, line: &str) -> bool {
        let t = line.trim();
        t.ends_with('>') && !PAUSES.contains(&t) && parse_list_line(t, 0).is_none()
    }

    fn paging(&self, buf: &str) -> Option<usize> {
        let t = buf.trim_end();
        PAUSES
            .iter()
            .find(|p| t.ends_with(*p))
            .map(|p| buf.len() - (t.len() - p.len()))
    }

    fn question(&self, buf: &str) -> Option<Question> {
        let lines: Vec<&str> = text_lines(buf).collect();
        let tail = &lines[lines.len().saturating_sub(4)..];
        tail.iter()
            .any(|l| l.contains("Please enter your Name"))
            .then_some(Question::Name)
    }

    fn parse_list(&self, text: &str, today_ms: i64) -> Result<Vec<ListEntry>, String> {
        let mut out = Vec::new();
        for line in text_lines(text) {
            let t = line.trim();
            if t.is_empty() || t == "No New Messages" {
                continue;
            }
            match parse_list_line(t, today_ms) {
                Some(e) => out.push(e),
                None => return Err(t.to_string()),
            }
        }
        Ok(out)
    }

    fn read_done(&self, buf: &str, n: i64) -> bool {
        let marker = end_marker(n);
        buf.starts_with(&marker) || buf.contains(&format!("\n{marker}"))
    }

    fn parse_read(&self, text: &str, n: i64) -> Option<ReadMsg> {
        self.parse_read_at(text, n, now_ms())
    }

    fn parse_kill(&self, text: &str) -> Option<KillResult> {
        text_lines(text).map(str::trim).find_map(|l| {
            if l.starts_with("Message #") && l.ends_with(" Killed") {
                Some(KillResult::Killed)
            } else if l.starts_with("Message ") && l.ends_with(" not found") {
                Some(KillResult::NotFound)
            } else if l.starts_with("Not your message") {
                Some(KillResult::Denied(l.to_string()))
            } else {
                None
            }
        })
    }

    fn title_prompt(&self, buf: &str) -> bool {
        last_line(buf).starts_with(TITLE_PROMPT)
    }

    fn text_prompt(&self, buf: &str) -> bool {
        last_line(buf).starts_with(TEXT_PROMPT)
    }

    fn parse_sent(&self, text: &str) -> SendResult {
        for l in text_lines(text).map(str::trim) {
            if let Some(r) = l.strip_prefix("Message:") {
                let number = next_word(r).and_then(|(w, _)| w.parse().ok());
                let bid = l
                    .split_once("Bid:")
                    .and_then(|(_, r)| next_word(r))
                    .map(|(w, _)| w.to_string())
                    .filter(|w| w != "Size:");
                return SendResult::Stored { number, bid };
            }
        }
        let line = self.box_error(text).unwrap_or_else(|| {
            text_lines(text)
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .to_string()
        });
        SendResult::Unknown(line)
    }

    fn box_error(&self, text: &str) -> Option<String> {
        text_lines(text)
            .map(str::trim)
            .find(|l| ERRORS.iter().any(|e| l.starts_with(e)))
            .map(str::to_string)
    }
}

impl Bpq {
    /// Wie [`Profile::parse_read`], mit festem „heute“ für das Jahr des Datums.
    pub fn parse_read_at(&self, text: &str, n: i64, today_ms: i64) -> Option<ReadMsg> {
        let lines: Vec<&str> = text_lines(text).collect();
        let start = lines.iter().position(|l| l.starts_with("From: "))?;
        let marker = end_marker(n);
        let end = lines.iter().rposition(|l| l.starts_with(&marker))?;
        let head_end = start + lines[start..end].iter().position(|l| l.trim().is_empty())?;
        let header_lines: Vec<String> = lines[start..head_end]
            .iter()
            .map(|l| l.to_string())
            .collect();
        let field = |name: &str| {
            header_lines
                .iter()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_string())
        };
        let from_full = field("From:")?;
        let from = from_full.split('@').next().unwrap_or("").to_string();
        let mut body: Vec<&str> = lines[head_end + 1..end].to_vec();
        // BPQ setzt zwei Leerzeilen vor die Endmarke.
        for _ in 0..2 {
            if body.last().is_some_and(|l| l.trim().is_empty()) {
                body.pop();
            }
        }
        Some(ReadMsg {
            number: n,
            from,
            to: field("To:").unwrap_or_default(),
            bid: field("Bid:").unwrap_or_default(),
            subject: field("Title:").unwrap_or_default(),
            date_ms: field("Date/Time:").and_then(|v| read_date_ms(&v, today_ms)),
            header_lines,
            body: body.join("\n"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{days_from_civil, parse_sid};
    use super::*;

    const DAY: i64 = 86_400_000;

    fn ymd(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d) * DAY
    }

    /// 2026-12-10 12:00 UTC.
    fn today() -> i64 {
        ymd(2026, 12, 10) + 12 * 3_600_000
    }

    /// Fixture laden: Git-Zeilenenden vereinheitlichen (BPQ sendet nur CR,
    /// das kommt dekodiert als `\n` an).
    fn fx(s: &str) -> String {
        s.replace("\r\n", "\n")
    }
    fn fx_case(src: &str, label: &str) -> String {
        fx(src)
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{label}|")))
            .unwrap_or_else(|| panic!("Fall {label} fehlt"))
            .to_string()
    }
    fn login() -> String {
        fx(include_str!("fixtures/bpq/login.txt"))
    }
    fn login_new() -> String {
        fx(include_str!("fixtures/bpq/login_new.txt"))
    }
    fn list() -> String {
        fx(include_str!("fixtures/bpq/list.txt"))
    }
    fn read() -> String {
        fx(include_str!("fixtures/bpq/read.txt"))
    }
    fn kill(label: &str) -> String {
        fx_case(include_str!("fixtures/bpq/kill.txt"), label)
    }
    fn error(label: &str) -> String {
        fx_case(include_str!("fixtures/bpq/errors.txt"), label)
    }

    #[test]
    fn login_sid_and_prompt() {
        let text = login();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(parse_sid(lines[0]).unwrap().version, "6.0.24.1");
        assert!(!Bpq.is_prompt(lines[1]));
        assert!(Bpq.is_prompt(lines[2]));
        assert!(Bpq.is_prompt("de OE0BOX> "));
        assert!(Bpq.is_prompt("Mein Prompt>"));
        assert!(!Bpq.is_prompt(""));
        assert_eq!(Bpq.question(&text), None);
        assert_eq!(Bpq.kind(), MblKind::Bpq);
    }

    #[test]
    fn list_line_is_no_prompt() {
        assert!(!Bpq.is_prompt("12345  09-Dec PN     512 OE2WAO @OE0BOX DL1ABC Pfeil ->"));
        assert!(!Bpq.is_prompt("<A>bort, <CR> Continue..>"));
        assert!(!Bpq.is_prompt("<A>bort, <R Msg(s)>, <CR> = Continue..>"));
    }

    #[test]
    fn new_user_question() {
        let text = login_new();
        assert_eq!(Bpq.question(&text), Some(Question::Name));
        assert!(Bpq.is_prompt(text.lines().last().unwrap()));
        assert_eq!(Bpq.question("Hello Mike.\nde OE0BOX>\n"), None);
    }

    #[test]
    fn list_entries() {
        let v = Bpq.parse_list(&list(), today()).unwrap();
        assert_eq!(v.len(), 6);
        assert_eq!(
            v[0],
            ListEntry {
                number: 12345,
                kind: 'P',
                status: 'N',
                size: 512,
                to: "OE2WAO".into(),
                at: "OE0BOX".into(),
                from: "DL1ABC".into(),
                subject: "Test mail".into(),
                date_ms: Some(ymd(2026, 12, 9)),
            }
        );
        assert_eq!(
            v[1],
            ListEntry {
                number: 12344,
                kind: 'B',
                status: 'N',
                size: 1024,
                to: "ALL".into(),
                at: String::new(),
                from: "N1ABC".into(),
                subject: "Bulletin title".into(),
                date_ms: Some(ymd(2026, 12, 8)),
            }
        );
        // Datum nach heute: Vorjahr; Leerzeichen im Titel bleiben.
        assert_eq!(v[2].status, '$');
        assert_eq!(v[2].to, "WX");
        assert_eq!(v[2].at, "WW");
        assert_eq!(v[2].subject, "Wetter  mit zwei Leerzeichen");
        assert_eq!(v[2].date_ms, Some(ymd(2025, 12, 20)));
        // RMS-Ziel ohne @-Feld, Monat klein geschrieben.
        assert_eq!(v[3].to, "RMS:OE2WAO");
        assert_eq!(v[3].at, "");
        assert_eq!(v[3].from, "OE2WAO");
        assert_eq!(v[3].date_ms, Some(ymd(2026, 1, 15)));
        // Monat groß, morgen gilt noch als dieses Jahr.
        assert_eq!(v[4].kind, 'T');
        assert_eq!(v[4].at, "DB0ABC");
        assert_eq!(v[4].date_ms, Some(ymd(2026, 12, 11)));
        // Unbekannter Monat: kein Fehler, nur kein Datum.
        assert_eq!(v[5].number, 12340);
        assert_eq!(v[5].date_ms, None);
        assert_eq!(v[5].subject, "Monat unbekannt");
    }

    #[test]
    fn list_tolerant_columns() {
        let v = Bpq
            .parse_list(
                "12345  09-Dec PN      512 OE2WAO@DB0XYZ DL1ABC Test mail\n\
                 7 01-Dec BY 3 ALL @ WW DL1ABC x\n\
                 8 01-Dec PY 3 smtp:a@b.c       DL1ABC\n",
                today(),
            )
            .unwrap();
        assert_eq!(v[0].to, "OE2WAO");
        assert_eq!(v[0].at, "DB0XYZ");
        assert_eq!(v[1].at, "WW");
        assert_eq!(v[1].from, "DL1ABC");
        assert_eq!(v[1].subject, "x");
        assert_eq!(v[2].to, "smtp:a@b.c");
        assert_eq!(v[2].at, "");
        assert_eq!(v[2].subject, "");
    }

    #[test]
    fn list_empty_and_errors() {
        assert!(Bpq.parse_list("", today()).unwrap().is_empty());
        let none = fx(include_str!("fixtures/bpq/list_none.txt"));
        assert!(Bpq.parse_list(&none, today()).unwrap().is_empty());
        assert!(Bpq.parse_list("garbage line\n", today()).is_err());
        assert_eq!(
            Bpq.parse_list("Message Number too high\n", today()),
            Err("Message Number too high".to_string())
        );
        assert!(Bpq.parse_list("12345 09-Dec\n", today()).is_err());
    }

    #[test]
    fn read_message() {
        let text = read();
        assert!(Bpq.read_done(&text, 12345));
        assert!(!Bpq.read_done(&text, 1234));
        assert!(!Bpq.read_done(&text, 123456));
        // Zitat der Endmarke mitten in einer Textzeile beendet das Lesen nicht.
        assert!(!Bpq.read_done("Hallo\n> siehe [End of Message #7 from X]\n", 7));
        assert!(Bpq.read_done("[End of Message #7 from X]\n", 7));
        let m = Bpq.parse_read_at(&text, 12345, today()).unwrap();
        assert_eq!(m.number, 12345);
        assert_eq!(m.from, "DL1ABC");
        assert_eq!(m.to, "OE2WAO");
        assert_eq!(m.bid, "12345_OE0BOX");
        assert_eq!(m.subject, "Test mail");
        assert_eq!(
            m.date_ms,
            Some(ymd(2026, 12, 9) + 17 * 3_600_000 + 42 * 60_000)
        );
        assert_eq!(m.header_lines.len(), 6);
        assert_eq!(m.header_lines[0], "From: DL1ABC@OE0BOX.#OE2.AUT.EU");
        assert_eq!(m.header_lines[5], "Title: Test mail");
        assert_eq!(
            m.body,
            "R:261209/1742Z 12345@OE0BOX.#OE2.AUT.EU BPQ6.0.24\n\nHallo Mike,\nzweite Zeile.\n\n73 de DL1ABC"
        );
        // Ohne festes „heute“ ebenfalls lesbar.
        assert_eq!(Bpq.parse_read(&text, 12345).unwrap().subject, "Test mail");
    }

    #[test]
    fn read_wrong_or_missing() {
        let text = read();
        assert!(Bpq.parse_read_at(&text, 99, today()).is_none());
        assert!(Bpq
            .parse_read_at("Message 99 not found\n", 99, today())
            .is_none());
        let cut = text.split("[End").next().unwrap();
        assert!(Bpq.parse_read_at(cut, 12345, today()).is_none());
    }

    #[test]
    fn read_body_may_look_like_header() {
        let text =
            "From: A\nTo: B\nType/Status: PN\nDate/Time: 01-Xyz 10:00Z\nBid: 1_X\nTitle: t\n\n\
                    From: falsch\n[End of Message #2 from Z]\n\n\n[End of Message #1 from A]\n";
        let m = Bpq.parse_read_at(text, 1, today()).unwrap();
        assert_eq!(m.date_ms, None);
        assert_eq!(m.body, "From: falsch\n[End of Message #2 from Z]");
    }

    #[test]
    fn kill_results() {
        assert_eq!(Bpq.parse_kill(&kill("killed")), Some(KillResult::Killed));
        assert_eq!(
            Bpq.parse_kill(&kill("notfound")),
            Some(KillResult::NotFound)
        );
        assert!(matches!(
            Bpq.parse_kill(&kill("denied")),
            Some(KillResult::Denied(_))
        ));
        assert!(matches!(
            Bpq.parse_kill("Not your message\n"),
            Some(KillResult::Denied(_))
        ));
        assert_eq!(Bpq.parse_kill("de OE0BOX>\n"), None);
    }

    #[test]
    fn send_dialog() {
        let title = fx(include_str!("fixtures/bpq/send_title.txt"));
        assert!(Bpq.title_prompt(&title));
        assert!(!Bpq.text_prompt(&title));
        assert!(!Bpq.title_prompt("Address @OE0BOX added from HomeBBS\n"));
        let txt = fx(include_str!("fixtures/bpq/send_text.txt"));
        assert!(Bpq.text_prompt(&txt));
        assert!(!Bpq.title_prompt(&txt));
        assert_eq!(
            Bpq.parse_sent("Message: 123 Bid:  123_OE0BOX Size: 45\n"),
            SendResult::Stored {
                number: Some(123),
                bid: Some("123_OE0BOX".into())
            }
        );
        let ok = fx(include_str!("fixtures/bpq/send_ok.txt"));
        assert_eq!(
            Bpq.parse_sent(&ok),
            SendResult::Stored {
                number: Some(123),
                bid: Some("123_OE0BOX".into())
            }
        );
        assert_eq!(
            Bpq.parse_sent(&error("filter")),
            SendResult::Unknown(error("filter"))
        );
        assert_eq!(
            Bpq.parse_sent("\nIrgendwas\nde OE0BOX>\n"),
            SendResult::Unknown("Irgendwas".into())
        );
    }

    #[test]
    fn box_errors() {
        for label in ["invalid", "toomany", "noto", "toohigh", "filter"] {
            assert_eq!(Bpq.box_error(&error(label)), Some(error(label)), "{label}");
        }
        assert_eq!(
            Bpq.box_error("Hello\nInvalid Command\nde OE0BOX>\n"),
            Some("Invalid Command".into())
        );
        assert_eq!(Bpq.box_error(&login()), None);
        assert_eq!(Bpq.box_error(&read()), None);
    }

    #[test]
    fn paging_prompts() {
        let p = fx(include_str!("fixtures/bpq/paging.txt"));
        let cut = Bpq.paging(&p).unwrap();
        assert_eq!(&p[p.len() - cut..], "<A>bort, <CR> Continue..>");
        assert!(p[..p.len() - cut].ends_with("Test mail\n"));
        let p = fx(include_str!("fixtures/bpq/paging_list.txt"));
        let cut = Bpq.paging(&p).unwrap();
        assert_eq!(
            &p[p.len() - cut..],
            "<A>bort, <R Msg(s)>, <CR> = Continue..>"
        );
        let with_ws = "x\n<A>bort, <R Message>, <CR> = Continue..> \n";
        assert_eq!(Bpq.paging(with_ws), Some(with_ws.len() - 2));
        assert_eq!(Bpq.paging(&login()), None);
        assert_eq!(Bpq.paging(""), None);
    }
}
