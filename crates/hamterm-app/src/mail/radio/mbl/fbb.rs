//! FBB (F6FBB/LinFBB): Ausgaben der Box zerlegen, englisch und deutsch. Texte
//! und Quellstellen: `docs/protokolle/fbb-benutzerdialog.md`
//! (Abschnitt 12 für Deutsch). Die Texte kommen aus der Sprachdatei der Box;
//! `$`/`%`-Platzhalter darin (Rufzeichen, Nummern, Kanalzahl) werden nicht
//! fest erwartet, nur die festen Textteile drumherum.
//!
//! Jeder Zerleger nimmt englische **und** deutsche Texte an: Im Expertenmodus
//! ist die Sprache an der Begrüßung oft nicht erkennbar. `Fbb::lang` legt nur
//! fest, welche Sprache zuerst probiert wird.

use super::{
    day_ms_without_year, text_lines, KillResult, ListEntry, MblKind, Profile, Question, ReadMsg,
    SendResult,
};

/// Sprache der FBB-Sprachdatei, die zuerst probiert wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FbbLang {
    En,
    De,
}

/// Profil für FBB; versteht Englisch und Deutsch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fbb {
    pub lang: FbbLang,
}

/// Ergebnis von [`guess_lang`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LangGuess {
    En,
    De,
    /// Kein sprachtypischer Text gesehen (z. B. nur der Expert-Prompt).
    Undecided,
    /// Eine andere, bekannte Sprache sicher erkannt (Französisch).
    Foreign,
}

/// Feste Texte einer Sprachdatei (Zeilennummern siehe Recherche).
struct Texts {
    /// T_QST+0 und T_QST+6 (ohne CR).
    pauses: [&'static str; 2],
    /// Zeilenanfänge, die eine Liste ohne Treffer melden (T_MBL+3, T_MBL+4).
    list_notices: [&'static str; 2],
    /// Hinweis vor jedem Prompt (T_MES+10), ohne die Anzahl davor bzw. danach.
    new_notice: &'static str,
    /// Endmarke (T_MBL+33) vor und nach der Nummer.
    end_marker: (&'static str, &'static str),
    /// Schlüssel im Lesekopf: Von, An, BID, Titel, Datum.
    key_from: &'static str,
    key_to: &'static str,
    key_bid: &'static str,
    key_subject: &'static str,
    key_date: &'static str,
    /// Zeile „schon n-mal gelesen“ nach dem Titel (nur Englisch).
    read_count: Option<&'static str>,
    /// Monatsnamen der Sprachdatei (Zeile 6) für `$j`.
    months: [&'static str; 12],
    /// T_MBL+7 (Anfang, Ende).
    killed: (&'static str, &'static str),
    /// T_ERR+12 (Wortlaut).
    kill_denied: &'static str,
    /// T_ERR+10/T_ERR+13 (Fehleranfang, Ende).
    kill_missing: (&'static str, &'static str),
    /// T_MBL+5, T_MBL+6 (Anfang).
    title_prompt: &'static str,
    text_prompt: &'static str,
    /// T_MBL+40 mit Nummer (Anfang, Text nach der Nummer); nur Englisch.
    sent_number: Option<(&'static str, &'static str)>,
    /// Weitere Zeilenanfänge der Bestätigung (T_MBL+40), die `Mid:`/`Bid:`
    /// tragen können.
    sent_lines: &'static [&'static str],
    /// T_MBL+59 (Anfang): angenommen, vom Sysop zurückgehalten.
    held: &'static str,
}

const EN: Texts = Texts {
    pauses: [
        "ENTER = continue, A = Abort, N = Next, C = remove paging -->",
        "ENTER = continue, A = Abort, R/V # = Read message # ->",
    ],
    list_notices: [
        "There are no such messages",
        "There are no new messages for you",
    ],
    new_notice: " new (unread) message(s).",
    end_marker: ("--- End of message#: ", " from "),
    key_from: "From",
    key_to: "To",
    key_bid: "BID (MID)",
    key_subject: "Subject",
    key_date: "Date/Time",
    read_count: Some("(This message has been read "),
    months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    killed: ("Message #", " has been killed."),
    kill_denied: "You cannot kill message #",
    kill_missing: ("*** Error", " does not exist."),
    title_prompt: "Enter the title for this message to ",
    text_prompt: "Enter the text for this message",
    sent_number: Some(("Message # ", " is sent")),
    sent_lines: &[],
    held: "Message accepted and held",
};

const DE: Texts = Texts {
    pauses: [
        "(A)bbruch, (N)aechste Nachricht, (C)=kein Seitenstop, (Return)=weiter -->",
        "(A)=Abbruch, (R)=Lesen, (Return)=weiter -->",
    ],
    list_notices: [
        "Hier sind nicht solche Nachrichten",
        "Es gibt keine neuen Nachrichten fuer Dich",
    ],
    new_notice: " neue Nachricht(en) fuer Dich",
    end_marker: ("--- Ende der Nachricht #", " an "),
    key_from: "Von",
    key_to: "An",
    key_bid: "BID",
    key_subject: "Titel",
    key_date: "Datum/Zeit",
    read_count: None,
    months: [
        "Jan", "Feb", "Mar", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez",
    ],
    killed: ("Nachricht #", " wurde geloescht."),
    kill_denied: " kann nicht geloescht werden.",
    kill_missing: ("*** Fehler", " existiert nicht."),
    title_prompt: "Titel der Nachricht an ",
    text_prompt: "Text eingeben ...",
    sent_number: None,
    sent_lines: &["ueber:"],
    held: "Nachricht ist akzeptiert und wird gehalten",
};

/// Anfänge von Fehlerzeilen (T_ERR, beide Sprachen; `*** Disk full !` ist
/// fest im Quelltext).
const ERRORS: [&str; 6] = [
    "*** Error",
    "*** Sorry",
    "*** Fehler",
    "*** Disk full",
    "*** Timeout",
    "*** Zeitueberschreitung",
];

/// Feste Textteile der Begrüßung/des Prompts, die nur in einer Sprache
/// vorkommen (T_MES+1, T_MES+2, T_MES+9, T_MES+10, T_MBL+2, T_MBL+9).
const EN_MARKS: [&str; 7] = [
    "(H for help) >",
    "you are now on channel",
    "active messages, last is",
    "Assigned channels:",
    "new (unread) message(s)",
    "first contact with this BBS",
    "Please enter your first name",
];
const DE_MARKS: [&str; 7] = [
    "(?=Hilfe) >",
    "auf Kanal",
    "aktive Nachrichten",
    "Neue Nachrichten von #",
    "neue Nachricht(en) fuer Dich",
    "1. Verbindung mit diesem System",
    "Vorname :",
];
/// Französisch (`conf/lang/francais.txt`, Debian 7.05f-2): T_MES+1, T_MES+2,
/// T_MES+9, T_MES+10, T_MBL+3, T_MBL+9.
const FR_MARKS: [&str; 7] = [
    "Bonjour ",
    "Bienvenue a ",
    "pour avoir de l'aide",
    "message(s) nouveau(x)",
    "premiere connexion sur cette messagerie",
    "Il n'y a pas de message",
    "Entrez votre prenom",
];

/// Leerzeichenfolgen zu einem Leerzeichen, Ränder weg.
fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Französischer Prompt `$*:$O>` bzw. `$*:$O (…) >` (Kanalzahl, Doppelpunkt,
/// Rufzeichen; Englisch/Deutsch setzen die Zahl in Klammern).
fn is_french_prompt(line: &str) -> bool {
    let t = line.trim();
    let Some((n, rest)) = t.split_once(':') else {
        return false;
    };
    !n.is_empty()
        && n.bytes().all(|b| b.is_ascii_digit())
        && rest.starts_with(|c: char| c.is_ascii_alphanumeric())
        && t.ends_with('>')
}

/// Sprache an Begrüßung und Prompt schätzen. `Foreign` nur, wenn Französisch
/// (mindestens zwei verschiedene Merkmale)
/// sicher erkannt ist; ohne sprachtypischen Text `Undecided`.
pub fn guess_lang(greeting: &str) -> LangGuess {
    let text = squash(greeting);
    let count = |marks: &[&str]| marks.iter().filter(|m| text.contains(*m)).count();
    let en = count(&EN_MARKS);
    let de = count(&DE_MARKS);
    let fr = count(&FR_MARKS) + usize::from(text_lines(greeting).any(is_french_prompt));
    // Ein einzelnes Merkmal (z. B. „Bonjour“ im Sysop-Text) reicht nicht.
    if fr >= 2 && fr > en.max(de) {
        LangGuess::Foreign
    } else if en > de.max(fr) {
        LangGuess::En
    } else if de > en.max(fr) {
        LangGuess::De
    } else {
        LangGuess::Undecided
    }
}

/// Prompt ohne die vorangestellte Kanalzahl `(n)` (ändert sich zwischen den
/// Prompts) und ohne Ränder: zum Vergleich mit dem Prompt der Anmeldung.
pub fn prompt_key(line: &str) -> String {
    let t = line.trim();
    if let Some(rest) = t.strip_prefix('(') {
        if let Some((digits, after)) = rest.split_once(')') {
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return after.trim().to_string();
            }
        }
    }
    t.to_string()
}

/// LC-Filter der Box aus Listenkopf oder Leer-Meldung: `[LC-choice: X]`,
/// deutsch `(Anwahl: LC X)`, `(message choice: X)`. `*` = kein Filter.
/// Nur Kopf- und Leer-Meldungszeilen vor der ersten Listenzeile zählen (ein
/// Titel kann solchen Text enthalten); der Wert muss wie ein Filter aussehen
/// (1–8 Zeichen: Buchstaben, Ziffern, `*`, `-`, `_`).
pub fn lc_filter(list_text: &str) -> Option<String> {
    const FORMS: [(&str, char); 3] = [
        ("[LC-choice:", ']'),
        ("(Anwahl: LC", ')'),
        ("(message choice:", ')'),
    ];
    for line in text_lines(list_text).map(str::trim) {
        if parse_list_line(line, 0).is_some() {
            return None;
        }
        let header = line.starts_with("Msg#")
            || [EN.list_notices[0], DE.list_notices[0]]
                .iter()
                .any(|n| line.starts_with(n));
        if !header {
            continue;
        }
        let value = FORMS.iter().find_map(|(open, close)| {
            let (_, rest) = line.split_once(open)?;
            let (value, _) = rest.split_once(*close)?;
            Some(value.trim())
        })?;
        let valid = (1..=8).contains(&value.len())
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '-' | '_'));
        return (valid && value != "*").then(|| value.to_string());
    }
    None
}

/// Erste-Besuch-Frage an Stichwörtern erkennen (Groß/Klein egal). Nur Zeilen,
/// die wie eine Frage enden (`:` oder `?`), damit Begrüßungstext mit „Name“
/// nicht als Frage gilt. Texte: T_MBL+9, T_NOM+8, T_MBL+53, T_MBL+54.
fn question_of(line: &str) -> Option<Question> {
    let l = squash(line).to_lowercase();
    if !(l.ends_with(':') || l.ends_with('?')) {
        return None;
    }
    let has = |w: &str| l.contains(w);
    // Fragen des Namensregisters (Server-Menü) gehören nicht zum ersten Besuch.
    if has("locator") || has("surname") || has("nachname") {
        return None;
    }
    let word = |w: &str| l.split(|c: char| !c.is_alphanumeric()).any(|x| x == w);
    if has("city") || has("standort") {
        Some(Question::Qth)
    } else if has("zip") || has("postcode") || has("postleitzahl") || word("plz") {
        Some(Question::Zip)
    } else if (has("home") && (has("bbs") || has("mailbox"))) || has("heimat") {
        Some(Question::HomeBbs)
    } else if word("qth") {
        Some(Question::Qth)
    } else if has("first name") || has("vorname") || word("name") {
        Some(Question::Name)
    } else {
        None
    }
}

/// Erstes Wort und Rest (ohne führende Leerzeichen).
fn next_word(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if s.is_empty() {
        return None;
    }
    let end = s.find(char::is_whitespace).unwrap_or(s.len());
    Some((&s[..end], s[end..].trim_start()))
}

/// Zwei Ziffern ab `i`.
fn two_digits(s: &str, i: usize) -> Option<i64> {
    let d = s.get(i..i + 2)?;
    d.bytes()
        .all(|b| b.is_ascii_digit())
        .then(|| d.parse().ok())?
}

/// Listenzeile (T_MBL+37, `aff_stat.c`):
/// `%-6ld TSLD %5ld %-6s[@%-6s| 7 Leer] %-6s MMDD/HHMM Titel`.
fn parse_list_line(line: &str, today_ms: i64) -> Option<ListEntry> {
    let (nr, r) = next_word(line)?;
    if !nr.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number: i64 = nr.parse().ok()?;
    // TSLD: Typ, Status, L/Leer, D/Leer, dann ein Leerzeichen.
    let flags: Vec<char> = r.chars().take(5).collect();
    if flags.len() < 5 || flags[4] != ' ' {
        return None;
    }
    let (kind, status) = (flags[0], flags[1]);
    if !kind.is_ascii_alphabetic() || status == ' ' {
        return None;
    }
    if !matches!(flags[2], 'L' | ' ') || !matches!(flags[3], 'D' | ' ') {
        return None;
    }
    let r = &r[flags.iter().map(|c| c.len_utf8()).sum::<usize>()..];
    let (size, r) = next_word(r)?;
    let size: i64 = size.parse().ok()?;
    let (to_word, mut r) = next_word(r)?;
    let (to, mut at) = match to_word.split_once('@') {
        Some((to, at)) if !to.is_empty() => (to.to_string(), at.to_string()),
        _ => (to_word.to_string(), String::new()),
    };
    if at.is_empty() {
        // Kurzes Ziel: `ALL   @WW    `.
        if let Some((w, rest)) = next_word(r) {
            if let Some(via) = w.strip_prefix('@') {
                at = via.to_string();
                r = rest;
            }
        }
    }
    let (from, r) = next_word(r)?;
    let (date, subject) = next_word(r)?;
    if date.len() != 9 || date.as_bytes()[4] != b'/' {
        return None;
    }
    let month = two_digits(date, 0)?;
    let day = two_digits(date, 2)?;
    two_digits(date, 5)?;
    two_digits(date, 7)?;
    Some(ListEntry {
        number,
        kind,
        status,
        size,
        to,
        at,
        from: from.to_string(),
        subject: subject.trim_end().to_string(),
        date_ms: day_ms_without_year(day, month, today_ms),
    })
}

/// Trennzeile unter dem deutschen Listenkopf (`=====  ====  …`).
fn is_rule_line(t: &str) -> bool {
    t.starts_with('=') && t.chars().all(|c| matches!(c, '=' | '/' | ' '))
}

/// Hinweis auf neue Nachrichten (T_MES+10) vor dem Prompt, beide Sprachen,
/// verankert: EN `You have <n> new (unread) message(s).`, DE `<n> neue
/// Nachricht(en) fuer Dich, <Vorname>. (LN=Listen,RN=Lesen)`.
fn is_new_notice(t: &str) -> bool {
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let en = t
        .strip_prefix("You have ")
        .and_then(|r| r.split_once(' '))
        .is_some_and(|(n, rest)| all_digits(n) && rest == EN.new_notice.trim_start());
    let de = t.split_once(' ').is_some_and(|(n, rest)| {
        all_digits(n)
            && rest.starts_with(DE.new_notice.trim_start())
            && rest.ends_with(DE_NEW_NOTICE_END)
    });
    en || de
}

/// Schluss des deutschen Hinweises auf neue Nachrichten (T_MES+10).
const DE_NEW_NOTICE_END: &str = ". (LN=Listen,RN=Lesen)";

/// Endmarke (T_MBL+33) der Nachricht `n` in voller Form, am Zeilenanfang
/// (führende Leerzeichen erlaubt): Anfang mit Nummer und ` ---` am Ende.
fn is_end_marker(tx: &Texts, line: &str, n: i64) -> bool {
    let (a, b) = tx.end_marker;
    let l = line.trim();
    l.strip_prefix(a)
        .and_then(|r| r.strip_prefix(n.to_string().as_str()))
        .and_then(|r| r.strip_prefix(b))
        .is_some_and(|r| r.ends_with(" ---") && r.len() > " ---".len())
}

fn month_of(tx: &Texts, name: &str) -> Option<i64> {
    tx.months
        .iter()
        .position(|m| m.eq_ignore_ascii_case(name))
        .map(|i| i as i64 + 1)
}

/// Datum im Lesekopf: `dd-Mon[-yy] hh:mm` (Jahr ist das aktuelle Jahr der
/// Box, nicht das der Nachricht, daher ignoriert).
fn read_date_ms(tx: &Texts, v: &str, today_ms: i64) -> Option<i64> {
    let (date, r) = next_word(v)?;
    let mut parts = date.split('-');
    let day: i64 = parts.next()?.parse().ok()?;
    let month = month_of(tx, parts.next()?)?;
    let day_ms = day_ms_without_year(day, month, today_ms)?;
    let (time, _) = next_word(r)?;
    let (hh, mm) = time.split_once(':')?;
    let hh: i64 = hh.parse().ok()?;
    let mm: i64 = mm.parse().ok()?;
    if !(0..24).contains(&hh) || !(0..60).contains(&mm) {
        return None;
    }
    Some(day_ms + hh * 3_600_000 + mm * 60_000)
}

/// Gelesene Nachricht mit den Texten einer Sprache zerlegen.
fn parse_read_with(tx: &Texts, text: &str, n: i64, today_ms: i64) -> Option<ReadMsg> {
    let lines: Vec<&str> = text_lines(text).collect();
    let key_of = |l: &str| l.split_once(':').map(|(k, _)| k.trim().to_string());
    let start = lines
        .iter()
        .position(|l| key_of(l).as_deref() == Some(tx.key_from))?;
    let end = lines.iter().rposition(|l| is_end_marker(tx, l, n))?;
    if end <= start {
        return None;
    }
    let subj = start
        + lines[start..end]
            .iter()
            .position(|l| key_of(l).as_deref() == Some(tx.key_subject))?;
    let header_lines: Vec<String> = lines[start..=subj].iter().map(|l| l.to_string()).collect();
    let field = |name: &str| {
        header_lines.iter().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            (k.trim() == name).then(|| v.trim().to_string())
        })
    };
    let mut i = subj + 1;
    if let Some(rc) = tx.read_count {
        if i < end && lines[i].trim().is_empty() {
            i += 1;
        }
        if i < end && lines[i].starts_with(rc) {
            i += 1;
            if i < end && lines[i].trim().is_empty() {
                i += 1;
            }
        }
    }
    let mut body: Vec<&str> = lines[i..end].to_vec();
    // Die Endmarke beginnt mit einer eigenen Leerzeile.
    if body.last().is_some_and(|l| l.trim().is_empty()) {
        body.pop();
    }
    let to = field(tx.key_to).unwrap_or_default();
    let to = to.split('@').next().unwrap_or("").trim().to_string();
    Some(ReadMsg {
        number: n,
        from: field(tx.key_from)?,
        to,
        bid: field(tx.key_bid).unwrap_or_default(),
        subject: field(tx.key_subject).unwrap_or_default(),
        date_ms: field(tx.key_date).and_then(|v| read_date_ms(tx, &v, today_ms)),
        header_lines,
        body: body.join("\n"),
    })
}

fn kill_with(tx: &Texts, l: &str) -> Option<KillResult> {
    if l.contains(tx.kill_denied) {
        Some(KillResult::Denied(l.to_string()))
    } else if l.starts_with(tx.killed.0) && l.ends_with(tx.killed.1) {
        Some(KillResult::Killed)
    } else if l.starts_with(tx.kill_missing.0) && l.ends_with(tx.kill_missing.1) {
        Some(KillResult::NotFound)
    } else {
        None
    }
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

impl Fbb {
    /// Texte beider Sprachen, die eingestellte zuerst.
    fn order(&self) -> [&'static Texts; 2] {
        match self.lang {
            FbbLang::En => [&EN, &DE],
            FbbLang::De => [&DE, &EN],
        }
    }

    /// Wie [`Profile::parse_read`], mit festem „heute“ für das Jahr des Datums.
    pub fn parse_read_at(&self, text: &str, n: i64, today_ms: i64) -> Option<ReadMsg> {
        self.order()
            .iter()
            .find_map(|tx| parse_read_with(tx, text, n, today_ms))
    }
}

impl Profile for Fbb {
    fn kind(&self) -> MblKind {
        MblKind::Fbb
    }

    fn is_prompt(&self, line: &str) -> bool {
        let t = line.trim();
        t.ends_with('>')
            && !self.order().iter().any(|tx| tx.pauses.contains(&t))
            && parse_list_line(t, 0).is_none()
    }

    fn paging(&self, buf: &str) -> Option<usize> {
        let t = buf.trim_end();
        self.order()
            .iter()
            .flat_map(|tx| tx.pauses.iter())
            .find(|p| t.ends_with(*p))
            .map(|p| buf.len() - (t.len() - p.len()))
    }

    fn question(&self, buf: &str) -> Option<Question> {
        question_of(last_line(buf))
    }

    fn parse_list(&self, text: &str, today_ms: i64) -> Result<Vec<ListEntry>, String> {
        let order = self.order();
        let mut out = Vec::new();
        for line in text_lines(text) {
            let t = line.trim();
            // Eine gültige Listenzeile ist immer ein Eintrag, auch wenn ihr
            // Titel wie ein Hinweis aussieht.
            if let Some(e) = parse_list_line(t, today_ms) {
                out.push(e);
                continue;
            }
            if t.is_empty()
                || t.starts_with("Msg#")
                || is_rule_line(t)
                || order
                    .iter()
                    .any(|tx| tx.list_notices.iter().any(|n| t.starts_with(n)))
                || is_new_notice(t)
            {
                continue;
            }
            return Err(t.to_string());
        }
        Ok(out)
    }

    fn read_done(&self, buf: &str, n: i64) -> bool {
        let order = self.order();
        text_lines(buf).any(|l| order.iter().any(|tx| is_end_marker(tx, l, n)))
    }

    fn parse_read(&self, text: &str, n: i64) -> Option<ReadMsg> {
        self.parse_read_at(text, n, now_ms())
    }

    fn parse_kill(&self, text: &str) -> Option<KillResult> {
        // Die Nummer im Text kann veraltet sein: nur der Wortlaut zählt.
        let order = self.order();
        text_lines(text)
            .map(str::trim)
            .find_map(|l| order.iter().find_map(|tx| kill_with(tx, l)))
    }

    fn title_prompt(&self, buf: &str) -> bool {
        let l = last_line(buf);
        l.ends_with(':') && self.order().iter().any(|tx| l.starts_with(tx.title_prompt))
    }

    fn text_prompt(&self, buf: &str) -> bool {
        let l = last_line(buf);
        l.ends_with(':') && self.order().iter().any(|tx| l.starts_with(tx.text_prompt))
    }

    fn parse_sent(&self, text: &str) -> SendResult {
        if let Some(err) = self.box_error(text) {
            return SendResult::Unknown(err);
        }
        let order = self.order();
        let mut number = None;
        let mut bid = None;
        let mut stored = false;
        for l in text_lines(text).map(str::trim) {
            // Nur verankerte Erfolgszeilen zählen; nur aus ihnen kommt die BID.
            let mut success = order
                .iter()
                .any(|tx| tx.sent_lines.iter().any(|s| l.starts_with(s)))
                || l.starts_with("Mid:")
                || l.starts_with("Bid:");
            for (pre, post) in order.iter().filter_map(|tx| tx.sent_number) {
                if let Some((w, rest)) = l.strip_prefix(pre).and_then(next_word) {
                    if rest.starts_with(post.trim()) {
                        number = w.parse().ok();
                        success = true;
                    }
                }
            }
            if order.iter().any(|tx| l.starts_with(tx.held)) {
                stored = true;
                continue;
            }
            if !success {
                continue;
            }
            stored = true;
            for key in ["Mid:", "Bid:"] {
                if let Some((_, r)) = l.split_once(key) {
                    if bid.is_none() {
                        bid = next_word(r)
                            .map(|(w, _)| w.to_string())
                            .filter(|w| !w.ends_with(':'));
                    }
                }
            }
        }
        if stored {
            return SendResult::Stored { number, bid };
        }
        let line = text_lines(text)
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        SendResult::Unknown(line.to_string())
    }

    fn box_error(&self, text: &str) -> Option<String> {
        text_lines(text)
            .map(str::trim)
            .find(|l| ERRORS.iter().any(|e| l.starts_with(e)))
            .map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{days_from_civil, parse_sid};
    use super::*;

    const DAY: i64 = 86_400_000;
    const EN_FBB: Fbb = Fbb { lang: FbbLang::En };
    const DE_FBB: Fbb = Fbb { lang: FbbLang::De };

    /// Begrüßung und Prompt der französischen Sprachdatei (`francais.txt`,
    /// T_MES+2 und T_MBL+2) mit Beispielwerten.
    const FRENCH_GREETING: &str = "[FBB-7.05f-AB1FHMR$]\n\nBonjour Mike, Bienvenue a Salzburg.\n\
        Tapez ? <CR> pour avoir de l'aide.\n\n1:OE0BOX (A,B,C,D,F,G,I,J,K,L,M,N,O,P,R,S,T,U,V,W,X,Y,Z,?) >\n";

    fn ymd(y: i64, m: i64, d: i64) -> i64 {
        days_from_civil(y, m, d) * DAY
    }

    /// 2026-12-10 12:00 UTC.
    fn today() -> i64 {
        ymd(2026, 12, 10) + 12 * 3_600_000
    }

    /// Fixtures einer Sprache (Git-Zeilenenden vereinheitlicht).
    struct Fx {
        fbb: Fbb,
        login: &'static str,
        login_new: &'static str,
        questions: &'static str,
        list: &'static str,
        list_lc: &'static str,
        list_none: &'static str,
        read: &'static str,
        kill: &'static str,
        send_title: &'static str,
        send_text: &'static str,
        send_ok: &'static str,
        send_local: &'static str,
        errors: &'static str,
        paging: &'static str,
        paging_list: &'static str,
        pause: &'static str,
        pause_list: &'static str,
        prompt: &'static str,
    }

    macro_rules! fx {
        ($lang:literal, $fbb:expr, $prompt:literal, $pause:literal, $pause_list:literal) => {
            Fx {
                fbb: $fbb,
                login: include_str!(concat!("fixtures/fbb/", $lang, "/login.txt")),
                login_new: include_str!(concat!("fixtures/fbb/", $lang, "/login_new.txt")),
                questions: include_str!(concat!("fixtures/fbb/", $lang, "/questions.txt")),
                list: include_str!(concat!("fixtures/fbb/", $lang, "/list.txt")),
                list_lc: include_str!(concat!("fixtures/fbb/", $lang, "/list_lc.txt")),
                list_none: include_str!(concat!("fixtures/fbb/", $lang, "/list_none.txt")),
                read: include_str!(concat!("fixtures/fbb/", $lang, "/read.txt")),
                kill: include_str!(concat!("fixtures/fbb/", $lang, "/kill.txt")),
                send_title: include_str!(concat!("fixtures/fbb/", $lang, "/send_title.txt")),
                send_text: include_str!(concat!("fixtures/fbb/", $lang, "/send_text.txt")),
                send_ok: include_str!(concat!("fixtures/fbb/", $lang, "/send_ok.txt")),
                send_local: include_str!(concat!("fixtures/fbb/", $lang, "/send_local.txt")),
                errors: include_str!(concat!("fixtures/fbb/", $lang, "/errors.txt")),
                paging: include_str!(concat!("fixtures/fbb/", $lang, "/paging.txt")),
                paging_list: include_str!(concat!("fixtures/fbb/", $lang, "/paging_list.txt")),
                pause: $pause,
                pause_list: $pause_list,
                prompt: $prompt,
            }
        };
    }

    fn both() -> [Fx; 2] {
        [
            fx!(
                "en",
                EN_FBB,
                "(1) OE0BOX BBS (H for help) >",
                "ENTER = continue, A = Abort, N = Next, C = remove paging -->",
                "ENTER = continue, A = Abort, R/V # = Read message # ->"
            ),
            fx!(
                "de",
                DE_FBB,
                "(1) Ok Mike de OE0BOX BBS (?=Hilfe) >",
                "(A)bbruch, (N)aechste Nachricht, (C)=kein Seitenstop, (Return)=weiter -->",
                "(A)=Abbruch, (R)=Lesen, (Return)=weiter -->"
            ),
        ]
    }

    fn norm(s: &str) -> String {
        s.replace("\r\n", "\n")
    }

    fn case(src: &str, label: &str) -> String {
        norm(src)
            .lines()
            .find_map(|l| l.strip_prefix(&format!("{label}|")))
            .unwrap_or_else(|| panic!("Fall {label} fehlt"))
            .to_string()
    }

    #[test]
    fn login_sid_prompt_and_language() {
        for f in both() {
            let text = norm(f.login);
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(parse_sid(lines[0]).unwrap().name, "FBB");
            assert_eq!(parse_sid(lines[0]).unwrap().version, "7.05f");
            let last = *lines.last().unwrap();
            assert_eq!(last, f.prompt);
            assert!(f.fbb.is_prompt(last));
            for l in &lines[..lines.len() - 1] {
                assert!(!f.fbb.is_prompt(l), "{l}");
            }
            assert_eq!(f.fbb.question(&text), None);
            assert_eq!(f.fbb.box_error(&text), None);
            assert_eq!(f.fbb.paging(&text), None);
            assert_eq!(f.fbb.kind(), MblKind::Fbb);
            let want = match f.fbb.lang {
                FbbLang::En => LangGuess::En,
                FbbLang::De => LangGuess::De,
            };
            assert_eq!(guess_lang(&text), want);
            assert_eq!(guess_lang(&norm(f.login_new)), want);
        }
    }

    #[test]
    fn prompt_with_channel_count() {
        assert!(Fbb { lang: FbbLang::En }.is_prompt("(3) OE0BOX BBS (H for help) >"));
        assert!(EN_FBB.is_prompt("(12) OE0BOX BBS>"));
        assert!(EN_FBB.is_prompt("(2) OE0BOX BBS (B,H,KM,LM,O,RM,S,T,?) >"));
        assert!(DE_FBB.is_prompt("(3) Ok Mike de OE0BOX BBS (?=Hilfe) > "));
        assert!(DE_FBB.is_prompt("Mein Prompt>"));
        assert!(!EN_FBB.is_prompt(""));
        assert!(!EN_FBB.is_prompt("Hello Mike"));
    }

    #[test]
    fn list_line_and_pause_are_no_prompt() {
        for f in both() {
            assert!(!f
                .fbb
                .is_prompt("4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 Pfeil ->"));
            assert!(!f.fbb.is_prompt(f.pause));
            assert!(!f.fbb.is_prompt(f.pause_list));
        }
        // Pausen der anderen Sprache auch nicht.
        assert!(!EN_FBB.is_prompt("(A)=Abbruch, (R)=Lesen, (Return)=weiter -->"));
        assert!(!DE_FBB.is_prompt("ENTER = continue, A = Abort, N = Next, C = remove paging -->"));
    }

    #[test]
    fn prompt_key_strips_channel_count() {
        assert_eq!(
            prompt_key("(3) OE0BOX BBS (H for help) >"),
            "OE0BOX BBS (H for help) >"
        );
        assert_eq!(
            prompt_key(" (12)  OE0BOX BBS (H for help) > "),
            prompt_key("(1) OE0BOX BBS (H for help) >")
        );
        assert_eq!(prompt_key("OE0BOX BBS>"), "OE0BOX BBS>");
        assert_eq!(prompt_key("(ab) X>"), "(ab) X>");
        assert_eq!(prompt_key("() X>"), "() X>");
        assert_eq!(prompt_key(""), "");
    }

    #[test]
    fn first_visit_questions() {
        for f in both() {
            for (label, q) in [
                ("name", Question::Name),
                ("qth", Question::Qth),
                ("homebbs", Question::HomeBbs),
                ("zip", Question::Zip),
            ] {
                let text = case(f.questions, label);
                assert_eq!(f.fbb.question(&text), Some(q), "{label}");
                // Nach Fehlertext und erneuter Frage (ohne CR) ebenso.
                let again = format!("*** Error : The callsign is missing.\n{text}");
                assert_eq!(f.fbb.question(&again), Some(q), "{label}");
                // Ist die Frage beantwortet und der Prompt da: keine Frage.
                assert_eq!(f.fbb.question(&format!("{text}\n{}\n", f.prompt)), None);
                assert!(!f.fbb.is_prompt(&text));
            }
            assert_eq!(f.fbb.question(&norm(f.login_new)), Some(Question::Name));
        }
        assert_eq!(DE_FBB.question("QTH-Locator        :"), None);
        assert_eq!(EN_FBB.question("Please enter your surname    :"), None);
        // Hinweise bei `askinfo` aus sind keine Fragen.
        assert_eq!(
            EN_FBB.question("Please enter your name, like this          : N (your first name).\n"),
            None
        );
    }

    #[test]
    fn list_entries() {
        for f in both() {
            let v = f.fbb.parse_list(&norm(f.list), today()).unwrap();
            assert_eq!(v.len(), 5);
            assert_eq!(
                v[0],
                ListEntry {
                    number: 4711,
                    kind: 'P',
                    status: 'N',
                    size: 345,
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
                    number: 4710,
                    kind: 'B',
                    status: 'N',
                    size: 1204,
                    to: "ALL".into(),
                    at: String::new(),
                    from: "F6ABC".into(),
                    subject: "Test bulletin".into(),
                    date_ms: Some(ymd(2026, 12, 8)),
                }
            );
            // Kurzes Ziel mit Route, Datum nach heute: Vorjahr.
            assert_eq!(v[2].status, '$');
            assert_eq!(v[2].to, "WX");
            assert_eq!(v[2].at, "WW");
            assert_eq!(v[2].subject, "Wetter  mit zwei Leerzeichen");
            assert_eq!(v[2].date_ms, Some(ymd(2025, 12, 20)));
            // L- und D-Spalte gesetzt.
            assert_eq!((v[3].kind, v[3].status), ('P', 'Y'));
            assert_eq!(v[3].from, "OE5XYZ");
            assert_eq!(v[3].date_ms, Some(ymd(2026, 1, 15)));
            // Siebenstellige Nummer, leerer Titel, morgen gilt noch als dieses Jahr.
            assert_eq!(v[4].number, 1_234_567);
            assert_eq!(v[4].kind, 'T');
            assert_eq!(v[4].at, "DB0ABC");
            assert_eq!(v[4].subject, "");
            assert_eq!(v[4].date_ms, Some(ymd(2026, 12, 11)));
        }
    }

    #[test]
    fn list_header_and_lc_choice() {
        for f in both() {
            let text = norm(f.list_lc);
            let v = f.fbb.parse_list(&text, today()).unwrap();
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].number, 4710);
            assert_eq!(lc_filter(&text), Some("DX".to_string()));
            assert_eq!(lc_filter(&norm(f.list)), None);
            assert_eq!(lc_filter(&norm(f.list_none)), None);
        }
        assert_eq!(
            lc_filter("There are no such messages (message choice: DX).\n"),
            Some("DX".to_string())
        );
        assert_eq!(
            lc_filter("Hier sind nicht solche Nachrichten (Anwahl: LC WX).\n"),
            Some("WX".to_string())
        );
        assert_eq!(lc_filter(""), None);
    }

    #[test]
    fn list_empty_and_errors() {
        for f in both() {
            assert!(f.fbb.parse_list("", today()).unwrap().is_empty());
            assert!(f
                .fbb
                .parse_list(&norm(f.list_none), today())
                .unwrap()
                .is_empty());
            assert!(f.fbb.parse_list("garbage line\n", today()).is_err());
            let err = case(f.errors, "invalid");
            assert_eq!(f.fbb.parse_list(&err, today()), Err(err.clone()));
            assert!(f.fbb.parse_list("4711   PN\n", today()).is_err());
            assert!(f
                .fbb
                .parse_list("4711   PN     345 OE2WAO DL1ABC 12/09 x\n", today())
                .is_err());
            assert!(f
                .fbb
                .parse_list("4711   P N    345 OE2WAO DL1ABC 1209/1742 x\n", today())
                .is_err());
        }
    }

    #[test]
    fn read_message() {
        for f in both() {
            let text = norm(f.read);
            assert!(f.fbb.read_done(&text, 4711));
            assert!(!f.fbb.read_done(&text, 471));
            assert!(!f.fbb.read_done(&text, 47110));
            let m = f.fbb.parse_read_at(&text, 4711, today()).unwrap();
            assert_eq!(m.number, 4711);
            assert_eq!(m.from, "DL1ABC");
            assert_eq!(m.to, "OE2WAO");
            assert_eq!(m.bid, "4711_OE0BOX");
            assert_eq!(m.subject, "Test mail");
            assert_eq!(
                m.date_ms,
                Some(ymd(2026, 12, 9) + 17 * 3_600_000 + 42 * 60_000)
            );
            assert_eq!(m.header_lines.len(), 7);
            assert_eq!(m.body, "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC");
            assert_eq!(f.fbb.parse_read(&text, 4711).unwrap().subject, "Test mail");
        }
        let en = EN_FBB
            .parse_read_at(&norm(both()[0].read), 4711, today())
            .unwrap();
        assert_eq!(en.header_lines[0], "From        : DL1ABC");
        assert_eq!(en.header_lines[6], "Subject     : Test mail");
        let de = DE_FBB
            .parse_read_at(&norm(both()[1].read), 4711, today())
            .unwrap();
        assert_eq!(de.header_lines[0], "Von        : DL1ABC");
        assert_eq!(de.header_lines[6], "Titel      : Test mail");
    }

    #[test]
    fn read_done_only_at_line_start() {
        assert!(EN_FBB.read_done("x\n         --- End of message#: 7 from A to B ---\n", 7));
        assert!(!EN_FBB.read_done("x\n> --- End of message#: 7 from A to B ---\n", 7));
        assert!(DE_FBB.read_done("--- Ende der Nachricht #7 an B @ X von A BID:1 ---\n", 7));
        assert!(!DE_FBB.read_done("Zitat: --- Ende der Nachricht #7 an B\n", 7));
        // Die Endmarke der anderen Sprache zählt auch (beide Sprachen gelten).
        assert!(DE_FBB.read_done("--- End of message#: 7 from A to B ---\n", 7));
        assert!(!DE_FBB.read_done("--- End of message#: 8 from A to B ---\n", 7));
    }

    #[test]
    fn read_wrong_or_missing() {
        for f in both() {
            let text = norm(f.read);
            assert!(f.fbb.parse_read_at(&text, 99, today()).is_none());
            let cut = text.split("---").next().unwrap();
            assert!(f.fbb.parse_read_at(cut, 4711, today()).is_none());
            let err = case(f.kill, "notfound");
            assert!(f.fbb.parse_read_at(&err, 4711, today()).is_none());
        }
    }

    #[test]
    fn read_body_may_look_like_header_or_marker() {
        let text = "From        : A\nTo          : B\nDate/Time   : 01-Xyz-26 10:00\n\
                    BID (MID)   : 1_X\nMessage #   : 1\nSubject     : t\n\n\
                    (This message has been read 2 times so far in this BBS).\n\n\
                    From        : falsch\n         --- End of message#: 1 from A to B ---\n\
                    \n         --- End of message#: 1 from A to B ---\n\n";
        let m = EN_FBB.parse_read_at(text, 1, today()).unwrap();
        assert_eq!(m.date_ms, None);
        assert_eq!(m.from, "A");
        assert_eq!(
            m.body,
            "From        : falsch\n         --- End of message#: 1 from A to B ---"
        );
        let de = "\nVon        : A\nAn         : B\nDatum/Zeit : 01-Okt 23:59\nBID        : 1_X\n\
                  Nachricht #: 1\nTitel      : t\nText\n\n--- Ende der Nachricht #1 an B @  von A BID:1_X ---\n";
        let m = DE_FBB.parse_read_at(de, 1, today()).unwrap();
        assert_eq!(m.body, "Text");
        assert_eq!(
            m.date_ms,
            Some(ymd(2026, 10, 1) + 23 * 3_600_000 + 59 * 60_000)
        );
    }

    #[test]
    fn kill_results() {
        for f in both() {
            assert_eq!(
                f.fbb.parse_kill(&case(f.kill, "killed")),
                Some(KillResult::Killed)
            );
            assert_eq!(
                f.fbb.parse_kill(&case(f.kill, "notfound")),
                Some(KillResult::NotFound)
            );
            assert_eq!(
                f.fbb.parse_kill(&case(f.kill, "denied")),
                Some(KillResult::Denied(case(f.kill, "denied")))
            );
            assert_eq!(f.fbb.parse_kill(&format!("{}\n", f.prompt)), None);
        }
        assert_eq!(
            EN_FBB.parse_kill(&case(both()[0].kill, "notfound2")),
            Some(KillResult::NotFound)
        );
    }

    #[test]
    fn kill_ignores_number_in_text() {
        assert_eq!(
            Fbb { lang: FbbLang::En }.parse_kill("Message #4711 has been killed.\n"),
            Some(KillResult::Killed)
        );
        assert_eq!(
            EN_FBB.parse_kill("Message #0 has been killed.\n"),
            Some(KillResult::Killed)
        );
        assert_eq!(
            DE_FBB.parse_kill("\nNachricht #12 wurde geloescht.\n"),
            Some(KillResult::Killed)
        );
    }

    #[test]
    fn send_dialog() {
        for f in both() {
            let title = norm(f.send_title);
            assert!(f.fbb.title_prompt(&title));
            assert!(!f.fbb.text_prompt(&title));
            let txt = norm(f.send_text);
            assert!(f.fbb.text_prompt(&txt));
            assert!(!f.fbb.title_prompt(&txt));
            assert!(!f.fbb.title_prompt(&format!("{}\n", f.prompt)));
            let local = f.fbb.parse_sent(&norm(f.send_local));
            assert_eq!(
                local,
                SendResult::Stored {
                    number: None,
                    bid: Some("4712_OE0BOX".into())
                }
            );
            for label in ["invalid", "noto", "cancelled"] {
                let e = case(f.errors, label);
                assert_eq!(
                    f.fbb.parse_sent(&format!("{e}\n{}\n", f.prompt)),
                    SendResult::Unknown(e)
                );
            }
        }
        assert_eq!(
            EN_FBB.parse_sent(&norm(both()[0].send_ok)),
            SendResult::Stored {
                number: Some(4712),
                bid: Some("4712_OE0BOX".into())
            }
        );
        // Deutsch: Bestätigung ohne Nummer.
        assert_eq!(
            DE_FBB.parse_sent(&norm(both()[1].send_ok)),
            SendResult::Stored {
                number: None,
                bid: Some("4712_OE0BOX".into())
            }
        );
        assert_eq!(
            EN_FBB.parse_sent("Message accepted and held for sysop revision prior to release.\n"),
            SendResult::Stored {
                number: None,
                bid: None
            }
        );
        assert_eq!(
            EN_FBB.parse_sent("N - BID\n(1) OE0BOX BBS>\n"),
            SendResult::Unknown("N - BID".into())
        );
    }

    #[test]
    fn box_errors() {
        for f in both() {
            for label in ["invalid", "space", "noto"] {
                let e = case(f.errors, label);
                assert_eq!(f.fbb.box_error(&e), Some(e.clone()), "{label}");
            }
            assert_eq!(f.fbb.box_error(&norm(f.read)), None);
            assert_eq!(f.fbb.box_error(&norm(f.list)), None);
        }
        let sorry = case(both()[0].errors, "sorry");
        assert_eq!(EN_FBB.box_error(&sorry), Some(sorry.clone()));
        let timeout = case(both()[1].errors, "timeout");
        assert_eq!(DE_FBB.box_error(&timeout), Some(timeout.clone()));
    }

    #[test]
    fn paging_prompts() {
        for f in both() {
            let p = norm(f.paging);
            let cut = f.fbb.paging(&p).unwrap();
            assert_eq!(&p[p.len() - cut..], f.pause);
            assert!(p[..p.len() - cut].ends_with("Test mail\n"));
            let p = norm(f.paging_list);
            let cut = f.fbb.paging(&p).unwrap();
            assert_eq!(&p[p.len() - cut..], f.pause_list);
            let with_ws = format!("x\n{} \n", f.pause);
            assert_eq!(f.fbb.paging(&with_ws), Some(with_ws.len() - 2));
            assert_eq!(f.fbb.paging(""), None);
            assert_eq!(f.fbb.paging(&norm(f.read)), None);
        }
    }

    #[test]
    fn unknown_language_detected() {
        assert_eq!(guess_lang(FRENCH_GREETING), LangGuess::Foreign);
        // Französischer Expert-Prompt nach kurzer Begrüßung (T_MES+1, T_MBL+0).
        assert_eq!(
            guess_lang("[FBB-7.05f-AB1FHMR$]\n\nBonjour Mike.\n\n1:OE0BOX>\n"),
            LangGuess::Foreign
        );
        assert_eq!(guess_lang(""), LangGuess::Undecided);
        // Ein einzelnes französisches Merkmal (z. B. im Sysop-Text) reicht
        // nicht.
        assert_eq!(
            guess_lang("[FBB-7.05f-AB1FHMR$]\nOE0BOX BBS. Bonjour a tous!\n(1) OE0BOX BBS>\n"),
            LangGuess::Undecided
        );
        // Nur der Expert-Prompt ist in beiden Sprachen gleich.
        assert_eq!(
            guess_lang("[FBB-7.05f-AB1FHMR$]\n(1) OE0BOX BBS>\n"),
            LangGuess::Undecided
        );
        assert_eq!(
            guess_lang("[FBB-7.05f-AB1FHMR$]\nOE0BOX Mailbox, QTH Salzburg.\n(1) OE0BOX BBS>\n"),
            LangGuess::Undecided
        );
    }

    #[test]
    fn language_from_expert_greeting() {
        let en = "[FBB-7.05f-AB1FHMR$]\nOE0BOX BBS, JN67NT.\nHello Mike. 1234 active messages, last is 4711, \
                  last listed is 4700. \n\nAssigned channels:\nCh. 2  (144.800) : OE2WAO-0  - Wed 09/12/26 12:34\n\n\
                  (1) OE0BOX BBS>\n";
        assert_eq!(guess_lang(en), LangGuess::En);
        let de = "[FBB-7.05f-AB1FHMR$]\n\nNeue Nachrichten von #4700 bis #4711.\n\n\
                  Hallo Mike auf Kanal 2, zuletzt am 08.12.26 20:00 Uhr.\n\n\n(1) OE0BOX BBS>\n";
        assert_eq!(guess_lang(de), LangGuess::De);
    }

    #[test]
    fn both_languages_parsed_whatever_lang() {
        for (fbb, other) in [(EN_FBB, 1), (DE_FBB, 0)] {
            let f = &both()[other];
            // Endmarke, Lesen, Löschen, Senden, Pause und Liste der anderen Sprache.
            let read = norm(f.read);
            assert!(fbb.read_done(&read, 4711));
            let m = fbb.parse_read_at(&read, 4711, today()).unwrap();
            assert_eq!(m.subject, "Test mail");
            assert_eq!(m.body, "Hallo Mike,\nzweite Zeile.\n\n73 de DL1ABC");
            assert_eq!(
                fbb.parse_kill(&case(f.kill, "killed")),
                Some(KillResult::Killed)
            );
            assert_eq!(
                fbb.parse_kill(&case(f.kill, "notfound")),
                Some(KillResult::NotFound)
            );
            assert!(matches!(
                fbb.parse_kill(&case(f.kill, "denied")),
                Some(KillResult::Denied(_))
            ));
            assert!(fbb.title_prompt(&norm(f.send_title)));
            assert!(fbb.text_prompt(&norm(f.send_text)));
            assert!(fbb.paging(&norm(f.paging)).is_some());
            assert!(fbb.paging(&norm(f.paging_list)).is_some());
            assert!(!fbb.is_prompt(f.pause));
            assert_eq!(fbb.parse_list(&norm(f.list), today()).unwrap().len(), 5);
            assert!(fbb
                .parse_list(&norm(f.list_none), today())
                .unwrap()
                .is_empty());
            assert!(matches!(
                fbb.parse_sent(&norm(f.send_ok)),
                SendResult::Stored { bid: Some(_), .. }
            ));
            for label in ["name", "qth", "homebbs", "zip"] {
                assert!(fbb.question(&case(f.questions, label)).is_some(), "{label}");
            }
        }
        assert_eq!(
            EN_FBB.parse_kill("Nachricht #4711 wurde geloescht.\n"),
            Some(KillResult::Killed)
        );
        assert!(EN_FBB.read_done(
            "--- Ende der Nachricht #4711 an OE2WAO @ OE0BOX von DL1ABC BID:4711_OE0BOX ---\n",
            4711
        ));
        assert!(DE_FBB.read_done(
            "         --- End of message#: 4711 from DL1ABC to OE2WAO ---\n",
            4711
        ));
    }

    #[test]
    fn questions_by_keywords() {
        for (line, want) in [
            ("Your first name ?", Question::Name),
            ("NAME:", Question::Name),
            ("Bitte Vorname eingeben :", Question::Name),
            ("Your QTH :", Question::Qth),
            ("Standort   :", Question::Qth),
            ("Home BBS (callsign) :", Question::HomeBbs),
            ("Your home mailbox ?", Question::HomeBbs),
            ("Heimatbox :", Question::HomeBbs),
            ("Postcode :", Question::Zip),
            ("Postleitzahl ?", Question::Zip),
        ] {
            assert_eq!(EN_FBB.question(line), Some(want), "{line}");
            assert_eq!(DE_FBB.question(line), Some(want), "{line}");
        }
        // Begrüßungstext mit „Name“/„QTH“ ist keine Frage.
        for line in [
            "Hello Mike, your name is stored.",
            "OE0BOX BBS, QTH JN67NT.",
            "Name of this BBS: OE0BOX",
            "Bitte gib Deinen Vornamen ein - z.B.: N Hans .     Hilfe hierzu mit ?N  .",
        ] {
            assert_eq!(EN_FBB.question(line), None, "{line}");
        }
        assert_eq!(EN_FBB.question(""), None);
    }

    #[test]
    fn list_entry_wins_over_notice() {
        let lines = "4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 There are no such messages\n\
                     4710   PN     345 OE2WAO        DL1ABC 1209/1742 You have 2 new (unread) message(s).\n\
                     4709   PN     345 OE2WAO        DL1ABC 1209/1742 Msg# 3 neue Nachricht(en) fuer Dich\n";
        for fbb in [EN_FBB, DE_FBB] {
            let v = fbb.parse_list(lines, today()).unwrap();
            assert_eq!(v.len(), 3);
            assert_eq!(v[0].subject, "There are no such messages");
            assert_eq!(v[1].subject, "You have 2 new (unread) message(s).");
        }
        // Hinweise nur in genauer Form: sonst ist die Zeile unbekannt.
        assert!(EN_FBB
            .parse_list("You have many new (unread) message(s).\n", today())
            .is_err());
        assert!(DE_FBB
            .parse_list("2 neue Nachricht(en) fuer Dich und mehr\n", today())
            .is_err());
        assert!(DE_FBB
            .parse_list(
                "12 neue Nachricht(en) fuer Dich, Mike. (LN=Listen,RN=Lesen)\n",
                today()
            )
            .unwrap()
            .is_empty());
    }

    #[test]
    fn forged_end_marker_does_not_end_read() {
        // Abgeschnittene oder gefälschte Endmarke im Text beendet das Lesen nicht.
        assert!(!EN_FBB.read_done("         --- End of message#: 7 from A to B\n", 7));
        assert!(!EN_FBB.read_done("--- End of message#: 7 from ---\n", 7));
        assert!(!DE_FBB.read_done("--- Ende der Nachricht #7 an B\n", 7));
        let text = "From        : A\nTo          : B\nSubject     : t\n\n\
                    (This message has been read 0 times so far in this BBS).\n\n\
                    --- End of message#: 1 from A to B\n\n\
                    --- End of message#: 1 from A to B ---\n";
        let m = EN_FBB.parse_read_at(text, 1, today()).unwrap();
        assert_eq!(m.body, "--- End of message#: 1 from A to B");
    }

    #[test]
    fn lc_filter_only_from_header() {
        let text = "Msg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: *]\n\
                    4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 [LC-choice: DX]\n";
        assert_eq!(lc_filter(text), None);
        let text = "4711   PN     345 OE2WAO@OE0BOX DL1ABC 1209/1742 x\n\
                    Msg#   TSLD  Size To    @Route  From   Date/Time Subject  [LC-choice: DX]\n";
        assert_eq!(lc_filter(text), None);
        assert_eq!(lc_filter("Hello [LC-choice: DX]\n"), None);
        // Wert muss wie ein Filter aussehen.
        assert_eq!(
            lc_filter("Msg#   TSLD  Size To  Subject  [LC-choice: ZU LANGER WERT]\n"),
            None
        );
        assert_eq!(
            lc_filter("Msg#   TSLD  Size To  Subject  [LC-choice: A_B-9]\n"),
            Some("A_B-9".to_string())
        );
    }

    #[test]
    fn sent_only_from_anchored_lines() {
        // Fehlerzeile plus verirrtes `Bid:`: nicht gespeichert.
        let text = "*** Error : The 'To' field is missing. Bid: 1_X\n(1) OE0BOX BBS>\n";
        assert_eq!(
            EN_FBB.parse_sent(text),
            SendResult::Unknown("*** Error : The 'To' field is missing. Bid: 1_X".into())
        );
        let text = "*** Error : The 'To' field is missing.\nMid: 4712_OE0BOX  Size: 45 bytes\n";
        assert!(matches!(EN_FBB.parse_sent(text), SendResult::Unknown(_)));
        // `Bid:` mitten in einer anderen Zeile zählt nicht.
        assert_eq!(
            EN_FBB.parse_sent("Irgendwas Bid: 1_X\n"),
            SendResult::Unknown("Irgendwas Bid: 1_X".into())
        );
        // Normale Bestätigung bleibt gespeichert.
        assert_eq!(
            EN_FBB
                .parse_sent("Message # 4712 is sent @ OE0BOX  Bid: 4712_OE0BOX  Size: 45 bytes\n"),
            SendResult::Stored {
                number: Some(4712),
                bid: Some("4712_OE0BOX".into())
            }
        );
    }
}
