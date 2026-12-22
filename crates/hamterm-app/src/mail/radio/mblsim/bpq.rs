//! Texte der simulierten BPQMail-Box (Recherche
//! `2026-12-09-bpqmail-benutzerdialog.md`, Fixtures `mbl/fixtures/bpq`).

use super::{Greeting, Msg, TextLine, Texts};

/// Datum aller Nachrichten der Sim (Liste ohne, Lesen mit Uhrzeit).
const LIST_DATE: &str = "09-Dec";
const READ_DATE: &str = "09-Dec 17:42Z";

pub(super) struct BpqTexts;

impl BpqTexts {
    /// `%-6d %s %c%c   %5d %-7s[@%-6s| 8 Leer] %-6s %s`.
    fn line(m: &Msg) -> String {
        let to = if m.via().is_empty() {
            // Mit dem Leerzeichen danach acht wie im Original.
            format!("{:<7}       ", m.to)
        } else {
            format!("{:<7}@{:<6}", m.to, m.via())
        };
        format!(
            "{:<6} {LIST_DATE} {}{}   {:>5} {to} {:<6} {}\n",
            m.number,
            m.kind,
            m.status,
            m.size(),
            m.from,
            m.subject
        )
    }
}

impl Texts for BpqTexts {
    fn sid(&self, new_user: bool) -> &'static str {
        if new_user {
            "[BPQ-6.0.24.1-B2FWIHJM$]\n"
        } else {
            "[BPQ-6.0.24.1-IHJM$]\n"
        }
    }

    fn greeting(&self, g: &Greeting) -> String {
        format!(
            "Hello {}. Latest Message is {}, Last listed is {}\n",
            g.name, g.latest, g.listed
        )
    }

    fn first_contact(&self, _: &Greeting) -> String {
        String::new()
    }

    fn questions(&self) -> &'static [&'static str] {
        &["Please enter your Name\n>\n"]
    }

    fn after_questions(&self, g: &Greeting) -> String {
        format!(
            "{}Please enter your Home BBS using the Home command.\n\
             You may also enter your QTH and ZIP/Postcode using qth and zip commands.\n",
            self.greeting(g)
        )
    }

    fn prompt(&self, _channel: usize, g: &Greeting) -> String {
        format!("de {}>\n", g.box_call)
    }

    fn notice(&self, _: usize, _: &str) -> String {
        String::new()
    }

    fn list(&self, msgs: &[&Msg], _lc: &str, plain: bool) -> String {
        if msgs.is_empty() && plain {
            return "No New Messages\n".into();
        }
        msgs.iter().map(|m| Self::line(m)).collect()
    }

    fn read(&self, m: &Msg) -> String {
        let mut s = format!(
            "From: {}\nTo: {}\nType/Status: {}{}\nDate/Time: {READ_DATE}\nBid: {}\nTitle: {}\n\n",
            m.from, m.to, m.kind, m.status, m.bid, m.subject
        );
        for l in m.body_lines() {
            s.push_str(l);
            s.push('\n');
        }
        s.push_str(&format!(
            "\n\n[End of Message #{} from {}]\n",
            m.number, m.from
        ));
        s
    }

    fn read_denied(&self, n: i64) -> String {
        format!("Message {n} not for you\n")
    }

    fn read_missing(&self, n: i64) -> String {
        format!("Message {n} not found\n")
    }

    fn killed(&self, n: i64) -> String {
        format!("Message #{n} Killed\n")
    }

    fn kill_denied(&self, _: i64) -> String {
        "Not your message\n".into()
    }

    fn kill_missing(&self, n: i64) -> String {
        format!("Message {n} not found\n")
    }

    fn to_missing(&self) -> String {
        "*** Error: The 'TO' callsign is missing\n".into()
    }

    fn title_prompt(&self, _: &str) -> String {
        "Enter Title (only):\n".into()
    }

    fn text_prompt(&self) -> String {
        "Enter Message Text (end with /ex or ctrl/z)\n".into()
    }

    fn cancelled(&self, _: &str) -> String {
        "*** Message Cancelled\n".into()
    }

    /// `/ex` nur als ganze Zeile; Strg-Z an jeder Stelle (Rest davor zählt).
    fn text_line(&self, line: &str) -> TextLine {
        if line.eq_ignore_ascii_case("/ex") {
            TextLine::End(None)
        } else if let Some(i) = line.find('\u{1a}') {
            TextLine::End(Some(line[..i].to_string()))
        } else {
            TextLine::Text
        }
    }

    fn confirm(&self, m: &Msg) -> String {
        format!("Message: {} Bid:  {} Size: {}\n", m.number, m.bid, m.size())
    }

    fn invalid(&self, _: &str) -> String {
        "Invalid Command\n".into()
    }

    fn list_option(&self, word: &str) -> String {
        let c = word.chars().nth(1).unwrap_or(' ').to_ascii_uppercase();
        format!("*** Error: Invalid List option {c}\n")
    }

    fn max_errors(&self) -> usize {
        5
    }

    fn too_many(&self) -> &'static str {
        "Too many errors - closing\n"
    }

    fn bye(&self, box_call: &str) -> String {
        format!("73 de {box_call}\n")
    }

    fn pause(&self, list: bool) -> &'static str {
        if list {
            "<A>bort, <R Msg(s)>, <CR> = Continue..>"
        } else {
            "<A>bort, <CR> Continue..>"
        }
    }

    fn aborted(&self) -> &'static str {
        "\nOutput aborted\n"
    }

    fn pause_when_full(&self) -> bool {
        false
    }

    /// BPQ trennt bei diesen Zeilenanfängen sofort, auch im Mailtext.
    fn drops_link(&self, line: &str) -> bool {
        let low = line.to_ascii_lowercase();
        ["invalid command", "already connected", "*** protocol error"]
            .iter()
            .any(|p| low.starts_with(p))
    }

    fn bid(&self, n: i64, box_call: &str) -> String {
        format!("{n}_{box_call}")
    }
}
