//! Texte der simulierten FBB-Box, englisch (`english.txt`, 7.05f) und
//! deutsch (`DEUTSCH.TXT`, Recherche Abschnitt 12); Fixtures
//! `mbl/fixtures/fbb`. Ortsname, Kanal und Zeiten sind Beispielwerte.

use super::super::mbl::FbbLang;
use super::{Greeting, Msg, TextLine, Texts};

/// Datum aller Nachrichten der Sim: Liste `MMDD/HHMM`, Lesen je Sprache.
const LIST_DATE: &str = "1209/1742";

pub(super) struct FbbTexts {
    pub(super) lang: FbbLang,
}

impl FbbTexts {
    fn en(&self) -> bool {
        self.lang == FbbLang::En
    }

    /// T_MBL+37: `%-6ld TSLD %5ld %-6s[@%-6s| 7 Leer] %-6s MMDD/HHMM Titel`,
    /// höchstens 79 Zeichen.
    fn line(m: &Msg) -> String {
        let route = if m.via().is_empty() {
            "       ".to_string()
        } else {
            format!("@{:<6}", m.via())
        };
        let l = if m.local { 'L' } else { ' ' };
        let line = format!(
            "{:<6} {}{}{l}  {:>5} {:<6}{route} {:<6} {LIST_DATE} {}",
            m.number,
            m.kind,
            m.status,
            m.size(),
            m.to,
            m.from,
            m.subject
        );
        let mut line: String = line.chars().take(79).collect();
        line.push('\n');
        line
    }

    /// `@%-6s  ` hinter dem Empfänger im Lesekopf.
    fn read_route(m: &Msg) -> String {
        if m.via().is_empty() {
            String::new()
        } else {
            format!("@{:<6}  ", m.via())
        }
    }

    fn body(m: &Msg) -> String {
        m.body_lines().map(|l| format!("{l}\n")).collect()
    }
}

impl Texts for FbbTexts {
    fn sid(&self, _: bool) -> &'static str {
        "[FBB-7.05f-AB1FHMR$]\n"
    }

    fn greeting(&self, g: &Greeting) -> String {
        if self.en() {
            format!(
                "{b} BBS, QTH JN67NT.\nHello {name}, you are now on channel 2.\n\
                 Here are {act} active messages, {last} is last message and \n\
                 {listed} is the last you have listed.\n\nAssigned channels:\n\
                 Ch. 2  (144.800) : {own}-0  - Wed 09/12/26 12:34\n\n",
                b = g.box_call,
                name = g.name,
                act = g.active,
                last = g.latest,
                listed = g.listed,
                own = g.own
            )
        } else {
            format!(
                "\nBBS {b} in Salzburg - 1 Benutzer \n\
                 {act} aktive Nachrichten - neue Nachrichten von #{listed} bis #{last} .\n\n\
                 Hallo {name} auf Kanal 2, P1:144.800 am 09.12.26 12:34 Uhr,\n\
                 zuletzt am 08.12.26 20:00 Uhr.\n\n",
                b = g.box_call,
                name = g.name,
                act = g.active,
                last = g.latest,
                listed = g.listed
            )
        }
    }

    fn first_contact(&self, g: &Greeting) -> String {
        if self.en() {
            format!(
                "{} BBS, QTH JN67NT.\nHello ???, you are now on channel 1.\n\n\
                 This is your first contact with this BBS.\n",
                g.box_call
            )
        } else {
            format!(
                "\nBBS {} in Salzburg - 1 Benutzer \n\n\
                 Das ist die 1. Verbindung mit diesem System.\n\
                 Bevor es weitergeht, bitte die Fragen beantworten. DANKE !\n\n",
                g.box_call
            )
        }
    }

    /// T_MBL+9, T_NOM+8, T_MBL+53, T_MBL+54 (ohne Zeilenende).
    fn questions(&self) -> &'static [&'static str] {
        if self.en() {
            &[
                "Please enter your first name :",
                "City (without ZIP code !)    :",
                "Please enter your HomeBBS    :",
                "Please enter your ZIP code   :",
            ]
        } else {
            &[
                "\nVorname            :",
                "QTH                :",
                "Heimat-BBS (Rufz.) :",
                "PLZ (z.B. D-22382) :",
            ]
        }
    }

    /// T_QST+2; der deutsche Wortlaut steht nicht in der Recherche
    /// (Beispieltext).
    fn after_questions(&self, _: &Greeting) -> String {
        if self.en() {
            "Thank you ...\n\n".into()
        } else {
            "Danke ...\n\n".into()
        }
    }

    /// T_MBL+2 mit Kanalzahl `($*)`.
    fn prompt(&self, channel: usize, g: &Greeting) -> String {
        if self.en() {
            format!("({channel}) {} BBS (H for help) >\n", g.box_call)
        } else {
            format!(
                "\n({channel}) Ok {} de {} BBS (?=Hilfe) >\n",
                g.name, g.box_call
            )
        }
    }

    /// T_MES+10.
    fn notice(&self, unread: usize, name: &str) -> String {
        match (unread, self.en()) {
            (0, _) => String::new(),
            (n, true) => format!("\nYou have {n} new (unread) message(s).\n\n"),
            (n, false) => {
                format!("\n{n} neue Nachricht(en) fuer Dich, {name}. (LN=Listen,RN=Lesen)\n")
            }
        }
    }

    /// T_MBL+36 und Zeilen; ohne Treffer T_MBL+3.
    fn list(&self, msgs: &[&Msg], lc: &str, _plain: bool) -> String {
        if msgs.is_empty() {
            return if self.en() {
                format!("There are no such messages (message choice: {lc}).\n")
            } else {
                format!("\nHier sind nicht solche Nachrichten (Anwahl: LC {lc}).\n")
            };
        }
        let head = if self.en() {
            format!(
                "\nMsg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: {lc}]\n"
            )
        } else {
            format!(
                "\nMsg#   TSLD  Byte An    @ BBS   Von    Dat./Zeit Titel  (Anwahl: LC {lc})\n\
                 =====  ====  ==== ===== ======= ====== ====/==== ======\n"
            )
        };
        let lines: String = msgs.iter().map(|m| Self::line(m)).collect();
        format!("{head}{lines}")
    }

    /// T_MBL+35, T_MBL+38, Text, T_MBL+33.
    fn read(&self, m: &Msg) -> String {
        let route = Self::read_route(m);
        let body = Self::body(m);
        if self.en() {
            format!(
                "From        : {from}\nTo          : {to}{route}\nType/Status : {k}{s}\n\
                 Date/Time   : 09-Dec-26 17:42\nBID (MID)   : {bid}\nMessage #   : {n}\n\
                 Subject     : {subj}\n\n(This message has been read 0 times so far in this BBS).\n\n\
                 {body}\n         --- End of message#: {n} from {from} to {to} ---\n\n",
                from = m.from,
                to = m.to,
                k = m.kind,
                s = m.status,
                bid = m.bid,
                n = m.number,
                subj = m.subject
            )
        } else {
            format!(
                "\nVon        : {from}\nAn         : {to}{route}\nTyp/Status : {k}{s}\n\
                 Datum/Zeit : 09-Dez 17:42\nBID        : {bid}\nNachricht #: {n}\n\
                 Titel      : {subj}\n{body}\n\
                 --- Ende der Nachricht #{n} an {to} @ {via} von {from} BID:{bid} ---\n\n",
                from = m.from,
                to = m.to,
                k = m.kind,
                s = m.status,
                bid = m.bid,
                n = m.number,
                subj = m.subject,
                via = m.via()
            )
        }
    }

    /// FBB unterscheidet „nicht erlaubt“ nicht von „fehlt“ (T_ERR+10).
    fn read_denied(&self, n: i64) -> String {
        self.read_missing(n)
    }

    fn read_missing(&self, n: i64) -> String {
        if self.en() {
            format!("*** Error : Message #{n} does not exist.\n")
        } else {
            format!("*** Fehler : Nachricht #{n} existiert nicht.\n")
        }
    }

    fn killed(&self, n: i64) -> String {
        if self.en() {
            format!("Message #{n} has been killed.\n")
        } else {
            format!("\nNachricht #{n} wurde geloescht.\n")
        }
    }

    fn kill_denied(&self, n: i64) -> String {
        if self.en() {
            format!("*** Error : You cannot kill message #{n}.\n")
        } else {
            format!("*** Fehler : Nachricht #{n} kann nicht geloescht werden.\n")
        }
    }

    fn kill_missing(&self, n: i64) -> String {
        self.read_missing(n)
    }

    fn to_missing(&self) -> String {
        if self.en() {
            "*** Error : The 'To' field is missing.\n".into()
        } else {
            "*** Fehler : Rufzeichen des Empfaengers fehlt.\n".into()
        }
    }

    fn title_prompt(&self, to: &str) -> String {
        if self.en() {
            format!("Enter the title for this message to {to} : \n")
        } else {
            format!("Titel der Nachricht an {to} : \n")
        }
    }

    fn text_prompt(&self) -> String {
        if self.en() {
            "Enter the text for this message, end with Ctrl-Z or /EX on a blank line) : \n".into()
        } else {
            "Text eingeben ... (Ende mit /EX oder Ctrl-Z) : \n".into()
        }
    }

    fn cancelled(&self, to: &str) -> String {
        if self.en() {
            format!("Message for {to} has been cancelled (message has no title).\n")
        } else {
            format!("\nNachricht fuer {to} anulliert.\n")
        }
    }

    /// Jede Zeile, die mit `/EX` beginnt, beendet; `/AB` bricht ab; Strg-Z
    /// am Anfang oder in der Zeile beendet.
    fn text_line(&self, line: &str) -> TextLine {
        let up = line.to_ascii_uppercase();
        if up.starts_with("/EX") || line.starts_with('\u{1a}') {
            TextLine::End(None)
        } else if up.starts_with("/AB") {
            TextLine::Abort
        } else if let Some(i) = line.find('\u{1a}') {
            TextLine::End(Some(line[..i].to_string()))
        } else {
            TextLine::Text
        }
    }

    /// T_MBL+40 (nur mit Route), `Mid:`/`Bid:`, T_MBL+48.
    fn confirm(&self, m: &Msg) -> String {
        let key = if m.kind == 'P' { "Mid" } else { "Bid" };
        let (n, bid, size, via) = (m.number, &m.bid, m.size(), m.via());
        match (self.en(), via.is_empty()) {
            (true, false) => {
                format!("Message # {n} is sent @ {via}  {key}: {bid}  Size: {size} bytes\n")
            }
            (true, true) => format!("{key}: {bid}  Size: {size} bytes\n"),
            (false, false) => format!(
                "\nOk. Nachricht an Adresse {} @{via} wird geforwardet\n\
                 ueber: {via}  {key}: {bid}  Bytes: {size}\n",
                m.to
            ),
            (false, true) => format!("{key}: {bid}  Bytes: {size}\n"),
        }
    }

    /// T_ERR+1.
    fn invalid(&self, word: &str) -> String {
        if self.en() {
            format!("*** Error : [{word}] is not a valid command.\n")
        } else {
            format!("*** Fehler : Befehl {word} unbekannt oder Argument fehlt.\n")
        }
    }

    fn list_option(&self, word: &str) -> String {
        self.invalid(word)
    }

    /// `MAX_ERR` = 20.
    fn max_errors(&self) -> usize {
        20
    }

    fn too_many(&self) -> &'static str {
        ""
    }

    /// FBB trennt ohne Abschiedstext.
    fn bye(&self, _: &str) -> String {
        String::new()
    }

    /// T_QST+6 (Liste) bzw. T_QST+0.
    fn pause(&self, list: bool) -> &'static str {
        match (self.en(), list) {
            (true, true) => "ENTER = continue, A = Abort, R/V # = Read message # ->",
            (true, false) => "ENTER = continue, A = Abort, N = Next, C = remove paging -->",
            (false, true) => "\n(A)=Abbruch, (R)=Lesen, (Return)=weiter -->",
            (false, false) => {
                "(A)bbruch, (N)aechste Nachricht, (C)=kein Seitenstop, (Return)=weiter -->"
            }
        }
    }

    /// T_QST+3 (englisch; der deutsche Wortlaut steht nicht in der
    /// Recherche).
    fn aborted(&self) -> &'static str {
        "\nOutput aborted !!\n\n"
    }

    fn pause_when_full(&self) -> bool {
        true
    }

    /// `<Nummer mod 65536>_<Box>`.
    fn bid(&self, n: i64, box_call: &str) -> String {
        format!("{}_{box_call}", n % 0x10000)
    }
}
